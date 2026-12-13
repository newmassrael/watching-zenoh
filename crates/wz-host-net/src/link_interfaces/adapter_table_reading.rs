use super::{
    adapter_first_ipv4_named, adapter_index_of_name, adapter_indices_of, adapter_local_addresses,
    adapter_names_for, adapter_unicast_of_name, AdapterRow, IfaceResolveError,
};
use std::net::IpAddr;

fn ip(text: &str) -> IpAddr {
    text.parse().expect("an address")
}

fn row(guid: &str, friendly: &str, description: &str, index: u32, addrs: &[&str]) -> AdapterRow {
    AdapterRow {
        adapter_name: guid.to_owned(),
        friendly_name: friendly.to_owned(),
        description: description.to_owned(),
        ipv6_if_index: index,
        up: true,
        unicast: addrs.iter().map(|a| ip(a)).collect(),
    }
}

/// A loopback adapter, an Ethernet one with an IPv6 address ahead of two IPv4 ones, and one
/// with no address at all.
fn table() -> Vec<AdapterRow> {
    vec![
        row(
            "{LO}",
            "Loopback Pseudo-Interface 1",
            "Software Loopback Interface 1",
            1,
            &["::1", "127.0.0.1"],
        ),
        row(
            "{ETH}",
            "Ethernet",
            "Intel(R) Ethernet",
            12,
            &["fe80::5", "10.0.0.5", "10.0.0.6"],
        ),
        row("{DOWN}", "Wi-Fi", "Intel(R) Wi-Fi", 14, &[]),
    ]
}

/// Every adapter's every address, whether or not the adapter is up: the Windows reading never
/// asks, and the adapter with no address contributes none. A name restricts it to the one
/// adapter whose `AdapterName` is that text, and only that field is compared.
#[test]
fn the_local_addresses_are_every_adapters_unfiltered() {
    assert_eq!(
        adapter_local_addresses(&table(), None),
        vec![
            ip("::1"),
            ip("127.0.0.1"),
            ip("fe80::5"),
            ip("10.0.0.5"),
            ip("10.0.0.6")
        ]
    );
    assert_eq!(
        adapter_local_addresses(&table(), Some("{ETH}")),
        vec![ip("fe80::5"), ip("10.0.0.5"), ip("10.0.0.6")]
    );
    assert!(adapter_local_addresses(&table(), Some("Ethernet")).is_empty());
}

/// A name finds an adapter by any of its three names, and the adapter answers with its FIRST
/// IPv4 address, past an IPv6 one ahead of it and short of the IPv4 one after it.
#[test]
fn a_name_finds_the_first_ipv4_of_the_adapter_by_any_of_its_three_names() {
    for name in ["{ETH}", "Ethernet", "Intel(R) Ethernet"] {
        assert_eq!(
            adapter_first_ipv4_named(&table(), name),
            Some(ip("10.0.0.5")),
            "`{name}` names the Ethernet adapter"
        );
    }
    assert_eq!(
        adapter_first_ipv4_named(&table(), "{LO}"),
        Some(ip("127.0.0.1"))
    );
}

/// An adapter that holds no IPv4 address, and a name nothing holds, find nothing; and an
/// address spelled as a name is that address, which is the second rule of upstream's loop.
#[test]
fn a_name_with_nothing_to_answer_finds_nothing_and_an_address_text_is_itself() {
    assert_eq!(adapter_first_ipv4_named(&table(), "Wi-Fi"), None);
    assert_eq!(adapter_first_ipv4_named(&table(), "nope"), None);
    assert_eq!(
        adapter_first_ipv4_named(&table(), "10.0.0.6"),
        Some(ip("10.0.0.6"))
    );
}

/// The index an address selects is its adapter's `Ipv6IfIndex`, for an IPv4 address as for an
/// IPv6 one, and an address no adapter holds selects none.
#[test]
fn an_address_selects_the_ipv6_index_of_its_adapter() {
    assert_eq!(adapter_indices_of(&table(), ip("10.0.0.5")), vec![12]);
    assert_eq!(adapter_indices_of(&table(), ip("::1")), vec![1]);
    assert!(adapter_indices_of(&table(), ip("192.0.2.1")).is_empty());
}

/// An address names the adapters that carry it, by `AdapterName`; the unspecified address names
/// every adapter, one with no address included.
#[test]
fn an_address_names_the_adapters_that_carry_it() {
    assert_eq!(
        adapter_names_for(&table(), ip("10.0.0.6")),
        vec!["{ETH}".to_owned()]
    );
    assert_eq!(
        adapter_names_for(&table(), ip("::1")),
        vec!["{LO}".to_owned()]
    );
    assert!(adapter_names_for(&table(), ip("192.0.2.1")).is_empty());
    assert_eq!(
        adapter_names_for(&table(), ip("0.0.0.0")),
        vec!["{LO}".to_owned(), "{ETH}".to_owned(), "{DOWN}".to_owned()]
    );
}

/// An `#iface=` name is the adapters that answer to it by any of their three names and are up:
/// every address of theirs in the table's order, and the index of the first that holds an IPv6 one.
/// Turned red by a reading that takes the address or the index of an adapter that is down, or of
/// one of the names alone.
#[test]
fn an_iface_name_takes_the_addresses_and_the_index_of_the_adapters_that_are_up() {
    let mut rows = table();
    rows.insert(
        0,
        AdapterRow {
            up: false,
            ..row("{OLD}", "Ethernet", "Old", 9, &["fe80::9", "10.0.0.9"])
        },
    );
    rows.insert(
        1,
        row("{V4}", "Ethernet", "V4", 0, &["10.0.0.4", "224.0.0.251"]),
    );
    for name in ["{ETH}", "Intel(R) Ethernet"] {
        assert_eq!(
            adapter_unicast_of_name(&rows, name),
            Ok(vec![ip("fe80::5"), ip("10.0.0.5"), ip("10.0.0.6")]),
            "{name}"
        );
        assert_eq!(adapter_index_of_name(&rows, name), Ok(12), "{name}");
    }
    assert_eq!(
        adapter_unicast_of_name(&rows, "Ethernet"),
        Ok(vec![
            ip("10.0.0.4"),
            ip("fe80::5"),
            ip("10.0.0.5"),
            ip("10.0.0.6")
        ]),
        "the adapters that are up, a group's address left out"
    );
    assert_eq!(adapter_index_of_name(&rows, "Ethernet"), Ok(12));
}

/// A name no adapter has is not found, one whose adapters are all down is not up, and an adapter
/// that is up with no address answers with none and has no index. Turned red by a name the table
/// does not hold answered as one it could not read, which only warns.
#[test]
fn an_iface_name_with_nothing_to_join_on_says_why() {
    let down = vec![AdapterRow {
        up: false,
        ..row("{OLD}", "Ethernet", "Old", 9, &["fe80::9", "10.0.0.9"])
    }];
    assert_eq!(
        adapter_unicast_of_name(&down, "Ethernet"),
        Err(IfaceResolveError::NotUp)
    );
    assert_eq!(
        adapter_index_of_name(&down, "Ethernet"),
        Err(IfaceResolveError::NotUp)
    );
    assert_eq!(
        adapter_unicast_of_name(&table(), "eth0"),
        Err(IfaceResolveError::NotFound)
    );
    assert_eq!(
        adapter_index_of_name(&table(), "eth0"),
        Err(IfaceResolveError::NotFound)
    );
    assert_eq!(adapter_unicast_of_name(&table(), "Wi-Fi"), Ok(Vec::new()));
    assert_eq!(
        adapter_index_of_name(&table(), "Wi-Fi"),
        Err(IfaceResolveError::NotFound)
    );
}
