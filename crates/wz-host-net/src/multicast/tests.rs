use super::*;

use std::net::{Ipv4Addr, Ipv6Addr};

/// The group the plans are for.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 91, 32);

fn plan(iface: Option<Ipv4Addr>) -> Plan {
    Plan::V4 {
        group: GROUP,
        iface,
        joins: Vec::new(),
    }
}

fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(a, b, c, d))
}

/// R3335 -- the choice, proved over a several-interface list on a host that has one: the
/// loopback address and an IPv6 address that precede it are skipped, the FIRST non-loopback IPv4
/// address wins (not the last, not the lowest), and a host with no such address stays on the
/// wildcard.
#[test]
fn an_unpinned_link_takes_the_first_non_loopback_ipv4_interface() {
    let list = vec![
        v4(127, 0, 0, 1),
        IpAddr::V6("fe80::1".parse().unwrap()),
        v4(198, 51, 100, 7),
        v4(192, 0, 2, 5),
    ];
    match plan(None).with_link_default_iface(Some(list)) {
        Plan::V4 { iface, .. } => {
            assert_eq!(iface, Some(Ipv4Addr::new(198, 51, 100, 7)))
        }
        Plan::V6 { .. } => panic!("a v4 plan stays v4"),
    }
    for none in [None, Some(Vec::new()), Some(vec![v4(127, 0, 0, 1)])] {
        match plan(None).with_link_default_iface(none) {
            Plan::V4 { iface, .. } => {
                assert_eq!(iface, None, "nothing to choose: the wildcard, as upstream")
            }
            Plan::V6 { .. } => panic!("a v4 plan stays v4"),
        }
    }
}

/// An `#iface=` the plan already resolved is never overridden, and an IPv6 plan is not touched
/// (upstream joins a v6 group on index 0 whatever the address is).
#[test]
fn a_pinned_or_ipv6_plan_keeps_what_it_resolved() {
    let pinned = Ipv4Addr::new(203, 0, 113, 9);
    match plan(Some(pinned)).with_link_default_iface(Some(vec![v4(192, 0, 2, 5)])) {
        Plan::V4 { iface, .. } => assert_eq!(iface, Some(pinned)),
        Plan::V6 { .. } => panic!("a v4 plan stays v4"),
    }
    let six = Plan::V6 {
        group: "ff02::1".parse::<Ipv6Addr>().unwrap(),
        iface: None,
        joins: Vec::new(),
    };
    match six.with_link_default_iface(Some(vec![v4(192, 0, 2, 5)])) {
        Plan::V6 { iface, .. } => assert_eq!(iface, None),
        Plan::V4 { .. } => panic!("a v6 plan stays v6"),
    }
}

/// Where a joined socket binds, by family: a scouting socket binds its group where the host lets
/// a socket be bound to one (unix), and its own family's wildcard where it does not (Windows), so
/// an IPv6 group's socket is bound to the IPv6 wildcard there; a link binds its family's wildcard
/// on every host. Turned red by a scouting bind that names the IPv4 wildcard for an IPv6 group.
#[test]
fn a_scouting_socket_binds_its_group_or_its_familys_wildcard() {
    let v6_group = Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0x7a, 0x9132);
    let six = Plan::V6 {
        group: v6_group,
        iface: None,
        joins: Vec::new(),
    };
    let (v4_scout, v6_scout) = if cfg!(unix) {
        (
            SocketAddr::from((GROUP, 7446)),
            SocketAddr::from((v6_group, 7446)),
        )
    } else {
        (
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 7446)),
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, 7446)),
        )
    };
    assert_eq!(plan(None).rx_bind_addr(7446, RxBind::Group), v4_scout);
    assert_eq!(six.rx_bind_addr(7446, RxBind::Group), v6_scout);
    assert_eq!(
        plan(None).rx_bind_addr(7446, RxBind::Wildcard),
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, 7446))
    );
    assert_eq!(
        six.rx_bind_addr(7446, RxBind::Wildcard),
        SocketAddr::from((Ipv6Addr::UNSPECIFIED, 7446))
    );
}

/// A `#join=` of the wrong family is refused before any membership is installed.
#[test]
fn a_join_of_the_wrong_family_is_refused() {
    let joins = [IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 7))];
    let err = bind_joined(
        IpAddr::V4(GROUP),
        0,
        &SocketConfig {
            extra_joins: &joins,
            ..Default::default()
        },
        RxBind::Wildcard,
    )
    .expect_err("an IPv6 group in an IPv4 locator is a config error");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
}

/// A plan names an interface only when the locator resolved to one, in either family. This is
/// what the `multicast-link-requires-iface` rule reads, so a key the build cannot honour (which
/// resolves to none) is an unchosen interface like a missing key.
#[test]
fn a_plan_has_a_chosen_interface_only_when_one_was_resolved() {
    assert!(!plan(None).interface_is_chosen());
    assert!(plan(Some(Ipv4Addr::new(203, 0, 113, 9))).interface_is_chosen());
    let six = |iface| Plan::V6 {
        group: "ff02::1".parse::<Ipv6Addr>().unwrap(),
        iface,
        joins: Vec::new(),
    };
    assert!(!six(None).interface_is_chosen());
    assert!(six(Some(2)).interface_is_chosen());
}

/// The rule, at both values of the policy and both ways a plan can be: it refuses only an
/// unchosen interface with the policy on, and what it refuses is invalid input.
#[test]
fn the_rule_refuses_an_unchosen_interface_only_when_the_policy_is_on() {
    let on = SocketConfig {
        link_requires_iface: true,
        ..Default::default()
    };
    let off = SocketConfig::default();
    assert!(
        !off.link_requires_iface,
        "upstream's behaviour is the default"
    );
    let err = plan(None)
        .require_chosen_interface(&on)
        .expect_err("a link with no interface is refused when the policy asks");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
    plan(Some(Ipv4Addr::new(203, 0, 113, 9)))
        .require_chosen_interface(&on)
        .expect("a chosen interface is never refused");
    plan(None)
        .require_chosen_interface(&off)
        .expect("with the policy off an unpinned link is upstream's");
}

/// A link's IPv6 egress is the interface of the address its sending socket binds, as upstream's
/// `ucast_sock` takes it (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
/// `match zenoh_util::net::get_index_of_interface(local_addr.ip())`), told case by case over a
/// lookup that stands in for the host's interface table.
#[test]
fn a_link_leaves_by_the_interface_its_ipv6_address_is_on() {
    use crate::link_interfaces::IfaceResolveError;
    use std::net::SocketAddrV6;

    let global: Ipv6Addr = "2001:db8::7".parse().unwrap();
    let at = |ip: Ipv6Addr, scope: u32| SocketAddrV6::new(ip, 0, 0, scope);
    let unasked = |_: IpAddr| -> Result<Vec<u32>, IfaceResolveError> {
        panic!("the address names its egress without a lookup")
    };

    // A link-local address carries its interface as its scope.
    assert_eq!(
        link_egress_index_v6(at("fe80::1".parse().unwrap(), 3), unasked).unwrap(),
        Some(3)
    );
    // The wildcard names no interface, so the egress stays as it was.
    assert_eq!(
        link_egress_index_v6(at(Ipv6Addr::UNSPECIFIED, 0), unasked).unwrap(),
        None
    );
    // The first carrier, as upstream answers with the first interface of its table.
    assert_eq!(
        link_egress_index_v6(at(global, 0), |ip| {
            assert_eq!(ip, IpAddr::V6(global));
            Ok(vec![5, 7])
        })
        .unwrap(),
        Some(5)
    );
    // An address no interface carries refuses the link, as upstream's lookup does.
    let err = link_egress_index_v6(at(global, 0), |_| Ok(Vec::new()))
        .expect_err("an address no interface carries");
    assert_eq!(err.kind(), io::ErrorKind::AddrNotAvailable);
    // A table that cannot be read keeps the egress as it was rather than refusing the link.
    assert_eq!(
        link_egress_index_v6(at(global, 0), |_| Err(IfaceResolveError::Undetermined)).unwrap(),
        None
    );
    // Any other failure of the lookup refuses it.
    assert!(link_egress_index_v6(at(global, 0), |_| Err(IfaceResolveError::NotFound)).is_err());
}
