// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast groups a session joins over the host's own sockets.
//!
//! A group on a host is the two sockets upstream's multicast link is
//! (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.unicast_socket`): one joined to the
//! group, bound on the family's wildcard address and the group's port, that every member's
//! datagrams are read on, and one on a port of its own that this member sends from, so the source
//! a peer keys this member by names it and no other member of the host. Both are made by
//! `wz_runtime_posix::multicast` over the host's sockets, without `std`, by the rules the tokio
//! runtime's group link is made by, so the interface an `#iface=` names, the one a link that names
//! none takes, the memberships of `#join=`, the hop limit of `#ttl=`, the local address of
//! `#bind=`, the traffic class of `#dscp=`, the loopback and the refusal of an unpinned link are
//! one decision for both engines.
//!
//! What this module adds is what the session joins a group under: the group as the transport read
//! it (`wz_session_core::group_locator`), the two link policies it runs under, the port a group
//! named on port 0 keeps across a join again, and the refusal of a group on the port of another
//! the session joined, where the build's sockets do not tell the two apart. The transport the session's group face runs on is the runtime's
//! (`HostGroupTransport`), which the shared group drive loop steps.

use core::marker::PhantomData;

#[cfg(feature = "group-port-kept")]
use wz_runtime_coop::group_transport::GroupsApart;
use wz_runtime_coop::group_transport::{
    GroupBuffer, GroupHalves, GroupJoiner, GroupOptions, GroupRx, JoinedGroup, RxBytes,
};
use wz_runtime_coop::udp_link::UDP_RX_CAPACITY;
use wz_runtime_posix::group::MulticastSocket;
#[cfg(feature = "group-interface-auto")]
use wz_runtime_posix::interfaces;
#[cfg(feature = "multicast-beside-unicast")]
use wz_runtime_posix::multicast::links_read_their_own;
use wz_runtime_posix::multicast::{
    bind_link, HostGroupTransport, Loopback, MulticastError, SocketConfig,
};
#[cfg(feature = "group-interface-auto")]
use wz_session_core::group_locator::IFACE_AUTO;
use wz_session_core::group_locator::{GroupLocator, UdpGroup};
#[cfg(feature = "multicast-loopback")]
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::policy::{MulticastLinkRequiresIface, SessionPolicy};
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::text_out::AddrText;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::prelude::*;

/// The host's joiner of the groups a session's links are asked for
/// ([`IpLinks::with_groups`](wz_runtime_coop::ip_stack::IpLinks::with_groups)), over the host's
/// sockets `S`: each UDP multicast group is joined, under the two link policies of the session
/// that joins it.
pub struct HostGroups<S> {
    /// The session's `multicast-loopback`, which a group that states none of its own takes.
    #[cfg(feature = "multicast-loopback")]
    loopback: Loopback,
    link_requires_iface: bool,
    sockets: PhantomData<fn() -> S>,
}

impl<S> HostGroups<S> {
    /// The joiner of a session that runs under `policy`: its sockets take the
    /// `multicast-loopback` and `multicast-link-requires-iface` policies as `policy` holds them,
    /// as the tokio runtime's group sockets do.
    pub fn of_policy(policy: &SessionPolicy) -> Self {
        Self {
            #[cfg(feature = "multicast-loopback")]
            loopback: host_loopback(policy.multicast_loopback()),
            link_requires_iface: policy.multicast_link_requires_iface(),
            sockets: PhantomData,
        }
    }

    /// The loopback a group's sockets take: the one `options` states of the group, else the
    /// session's.
    #[cfg(feature = "multicast-loopback")]
    fn loopback_for(&self, options: GroupOptions) -> Loopback {
        options.loopback.map_or(self.loopback, host_loopback)
    }

    /// The system's: a build without `multicast-loopback` holds the policy at os-default alone,
    /// and no group states one of its own (`session-groups` brings the feature).
    #[cfg(not(feature = "multicast-loopback"))]
    fn loopback_for(&self, options: GroupOptions) -> Loopback {
        let _ = options;
        Loopback::OsDefault
    }
}

impl<S: MulticastSocket + 'static, L: RxBytes> GroupJoiner<L> for HostGroups<S> {
    // The host's transport, held by the group's session as its own type, its lent buffer the one
    // the session's links' kind lends.
    type Transport = HostGroupTransport<S, L>;

    // The host's group transport sleeps the time it is asked (`HostGroupTransport::hold_for`).
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = true;

    /// A group on the port of another the session joined, where the sockets tell no groups apart,
    /// is refused, and a buffer of the group's own the heap refuses is exhausted, before any
    /// socket is made; a group's own buffer reads the largest UDP payload whole where the session
    /// sized none. A buffer the session lent or sized holds a burst of the group's batches
    /// (`arena::GROUP_RX_SLOTS`), which the half cuts into as many slots. The port each group was
    /// joined on at its first join is kept in the session's rows (`joined`): a join again after
    /// the link was lost binds the same one, so a group named on port 0 is addressed by one port
    /// for as long as the session holds it, as the tokio runtime's group face keeps it.
    fn join(
        &self,
        group: &GroupLocator,
        options: GroupOptions,
        rx: GroupBuffer<L>,
        joined: &JoinedGroup<'_>,
    ) -> Result<GroupHalves<Self::Transport>, LinkOpenError> {
        let group = group.udp().ok_or(LinkOpenError::Unsupported)?;
        // Only a session that holds more than one group can join two on one port.
        #[cfg(feature = "group-port-kept")]
        let given = joined.port_of(if cfg!(feature = "multicast-beside-unicast") {
            GroupJoiner::<L>::groups_apart(self)
        } else {
            GroupsApart::Never
        })?;
        let slots = slots_of(&rx);
        let rx = GroupRx::of_heap(rx, UDP_RX_CAPACITY).ok_or(LinkOpenError::NoMemory)?;
        #[cfg(feature = "group-port-kept")]
        let port = given.unwrap_or(group.group().port());
        // Each join binds the port the group's endpoint names, as zenoh-pico's open binds its
        // locator's (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
        // `address.sin_port = ((struct sockaddr_in *)rep._iptcp->ai_addr)->sin_port;`).
        #[cfg(not(feature = "group-port-kept"))]
        let port = group.group().port();
        let loopback = self.loopback_for(options);
        // The host keeps the ports it chooses past the process, so one it chooses anew was no session's
        // before but by chance.
        if group.sends().bind.is_none_or(|bind| bind.port() == 0) {
            joined.sends_from_new_port();
        }
        join::<S, L>(
            group,
            port,
            self,
            loopback,
            (rx, slots),
            #[cfg(feature = "group-port-kept")]
            given.is_none().then_some(joined),
        )
    }

    /// The first interface of the host, as it lists them, that carries multicast, is no loopback and
    /// takes a join of the group by its name (`interfaces::name_group_interface`): the interface an
    /// `#iface=` that writes that name joins it on.
    #[cfg(feature = "group-interface-auto")]
    fn choose_interface(&self, group: &mut UdpGroup) -> bool {
        let mut named = false;
        let v6 = group.group().is_ipv6();
        interfaces::name_group_interface(IFACE_AUTO, v6, &mut |name| {
            named = group.name_iface(name);
            if !named && wz_session_core::diag::Doublings::TELLS {
                crate::host_refusal::tell(
                    format_args!("group {}", group.endpoint()),
                    "its interface cannot be named",
                    format_args!("the endpoint has no room for {name} in place of {IFACE_AUTO}"),
                );
            }
        });
        named
    }

    // Each group's reader is handed the datagrams of its group on its interface alone, by the
    // host or by the arrival the host tells of each.
    #[cfg(feature = "multicast-beside-unicast")]
    fn groups_apart(&self) -> GroupsApart {
        if links_read_their_own::<S>() {
            GroupsApart::ByInterface
        } else {
            GroupsApart::ByNothing
        }
    }
}

/// Whether this build lets a group's link stand on an interface its locator did not choose: a
/// domain of `multicast-link-requires-iface` that holds `on` alone, as the zenoh-pico preset's
/// does, refuses every such link, so the host's choice of an interface is never read for one and
/// none of it is linked. The policy's value says the same, held where the build cannot know it.
const UNPINNED_LINKS: bool = <MulticastLinkRequiresIface as PolicyValue>::DOMAIN
    .contains_index(MulticastLinkRequiresIface::Off as usize);

/// Join the group `group` names on `port` (its own port, or the one a first join of a port 0 was
/// given), as `groups` joins one with its sockets' loopback `loopback`, receiving into `rx`, the
/// session's or its own, cut into the slots it names, the transport's two halves made apart. What
/// the host refuses is told and answered as refused, each refusal where it is met, so the halves are made in the result the
/// joiner answers and not moved from another. Port 0 is given its port by the bind of the joined
/// socket, which the send socket addresses the group by, as upstream's multicast link reads the
/// port of its bound socket
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
/// `We may have bind to port 0, so we need to retrieve the actual port`). Where a first join is
/// kept (`keeps`), the group's port is kept in the session's rows once the join cannot be refused
/// any more.
fn join<S: MulticastSocket + 'static, L: RxBytes>(
    group: &UdpGroup,
    port: u16,
    groups: &HostGroups<S>,
    loopback: Loopback,
    (rx, slots): (GroupRx<Vec<u8>, L>, usize),
    #[cfg(feature = "group-port-kept")] keeps: Option<&JoinedGroup<'_>>,
) -> Result<GroupHalves<HostGroupTransport<S, L>>, LinkOpenError> {
    let config = config_of(group, groups.link_requires_iface, loopback);
    let link =
        bind_link::<S>(group.group().ip(), port, &config).map_err(|e| refused::<S>(group, e))?;
    #[cfg(feature = "group-port-kept")]
    let bound = link.group.port();
    let halves = HostGroupTransport::laid(link, rx, slots)?;
    // Nothing refuses the join from here.
    #[cfg(feature = "group-port-kept")]
    if let Some(joined) = keeps {
        joined.keep(bound);
    }
    Ok(halves)
}

/// What the two sockets of `group`'s link are made by: every key its endpoint states, the loopback
/// `loopback`, and whether a link whose endpoint chose no interface is refused.
fn config_of(group: &UdpGroup, link_requires_iface: bool, loopback: Loopback) -> SocketConfig<'_> {
    SocketConfig::of_group(group, link_requires_iface || !UNPINNED_LINKS, loopback)
}

/// The refusal of a join of `group` the host answered with `e`, told: one no join of it again
/// meets otherwise where its keys make no socket on any host.
// Out of line: each call that makes a group's sockets is refused by it.
#[cold]
#[inline(never)]
fn refused<S: MulticastSocket>(group: &UdpGroup, e: MulticastError<S::Error>) -> LinkOpenError {
    if wz_session_core::diag::Doublings::TELLS {
        crate::host_refusal::tell(
            format_args!("group {}", AddrText(group.group())),
            "the host did not join it",
            format_args!("{e}"),
        );
    }
    match e {
        MulticastError::Plan(why) if why.lasts() => LinkOpenError::Unsupported,
        MulticastError::NoMemory => LinkOpenError::NoMemory,
        _ => LinkOpenError::Refused,
    }
}

/// The slots of a group's batch the buffer `rx` holds: a burst (`arena::GROUP_RX_SLOTS`) in one
/// the session lent, which lays out that many batches for each group, and one in a buffer of the
/// largest UDP payload, which no session lent.
fn slots_of<L>(rx: &GroupBuffer<L>) -> usize {
    match rx {
        GroupBuffer::Unsized => 1,
        GroupBuffer::Lent(_) => crate::arena::GROUP_RX_SLOTS,
    }
}

/// The host's value of a `multicast-loopback` value.
#[cfg(feature = "multicast-loopback")]
const fn host_loopback(value: MulticastLoopback) -> Loopback {
    match value {
        MulticastLoopback::OsDefault => Loopback::OsDefault,
        MulticastLoopback::On => Loopback::On,
        MulticastLoopback::Off => Loopback::Off,
    }
}

#[cfg(all(test, feature = "std", unix))]
mod tests {
    use super::*;
    use wz_runtime_coop::group_transport::{GroupReceive, GroupTransport};
    use wz_runtime_posix::host;
    use wz_session_core::policy::MulticastLoopback;

    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

    /// What a group of a session that lent no buffer is handed.
    const UNSIZED: GroupBuffer = GroupBuffer::Unsized;
    /// The joiner of a session under the build's policies, over the host's sockets.
    fn groups() -> HostGroups<host::UdpSocket> {
        HostGroups::of_policy(&SessionPolicy::defaults())
    }

    /// A joiner whose sockets loop back, so two members on this host hear each other: by the
    /// policy where the build sets it.
    #[cfg(feature = "multicast-loopback")]
    fn looped() -> HostGroups<host::UdpSocket> {
        HostGroups {
            loopback: Loopback::On,
            ..groups()
        }
    }

    /// See the form with `multicast-loopback`: the system's loopback, which a POSIX host leaves on.
    #[cfg(not(feature = "multicast-loopback"))]
    fn looped() -> HostGroups<host::UdpSocket> {
        groups()
    }

    /// The group `endpoint` names, read as the transport reads it before it asks the joiner.
    fn read(endpoint: &str) -> GroupLocator {
        wz_session_core::group_locator::parse_group_locator(
            endpoint,
            wz_session_core::group_locator::PairRule::OF_THE_BUILD,
        )
        .expect("a group endpoint")
    }

    /// A group that leaves its interface to the host is named the host's one fit interface, ahead of
    /// which its loopback lies, and one whose endpoint has no room for the name is left as it was.
    /// Turned red by a joiner that names none, or that reads the family of another group's.
    #[cfg(feature = "group-interface-auto")]
    #[test]
    #[ignore = "builds a network of its own (Layer M runs it)"]
    fn a_group_left_to_the_host_is_named_its_fit_interface() {
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_group_left_to_the_host_is_named_its_fit_interface),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let choose = |endpoint: &str| {
            let mut group = read(endpoint);
            let group = group.udp_mut().expect("a UDP group");
            let named =
                <HostGroups<host::UdpSocket> as GroupJoiner>::choose_interface(&groups(), group);
            (named, std::string::String::from(group.endpoint()))
        };
        for head in ["udp/239.1.2.3:7447#iface=", "udp/[ff05::7]:7447#iface="] {
            let left = std::format!("{head}auto");
            assert_eq!(choose(&left), (true, std::format!("{head}wzhost0")));
            let longest = wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN;
            let full = std::format!("{left};x={}", "e".repeat(longest - left.len() - 3));
            assert_eq!(choose(&full), (false, full));
        }
    }

    /// A buffer the session lent holds a burst of the group's batch, as the arena lays one out, and
    /// one of the largest UDP payload, which no session lent, holds one datagram. Red when the
    /// joiner cuts a buffer no session lent into slots (each shorter than a datagram it must read
    /// whole) or reads a lent one a datagram a slot of the whole buffer.
    #[test]
    fn a_lent_buffer_holds_a_burst_and_an_unsized_one_a_datagram() {
        assert_eq!(slots_of(&UNSIZED), 1);
        assert_eq!(
            slots_of(&GroupBuffer::Lent(std::vec![0_u8; 2_048])),
            crate::arena::GROUP_RX_SLOTS
        );
        assert_eq!(
            crate::arena::GROUP_RX_SLOTS,
            wz_runtime_posix::group::GROUP_RX_SLOTS,
            "the arena lays out what the host's receive half reads"
        );
    }

    /// A group on the port of a group the session joined, which nothing tells apart from it, is
    /// refused before the host is asked; the same group joined again is not refused by its port,
    /// and reaches the host, whose sockets its keys make on none ([`no_socket`]). Turned red by a joiner that asks the host to join a group it cannot
    /// tell from a joined one, refuses a group's join again, or answers keys that make no socket
    /// as a refusal that may pass.
    #[cfg(feature = "multicast-beside-unicast")]
    #[test]
    fn a_group_on_a_joined_groups_port_is_refused_before_the_host_is_asked() {
        let joiner = groups();
        let (joined, beside) = (
            read("udp/239.255.77.13:7447#iface=::1"),
            read("udp/239.255.77.13:7447#iface=::1;tout=2"),
        );
        let kept = [(joined.udp().expect("a UDP group"), 7447)];
        let port = core::cell::Cell::new(Some(7447));
        assert!(matches!(
            joiner.join(
                &beside,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(beside.udp(), &core::cell::Cell::new(None), kept)
            ),
            Err(LinkOpenError::GroupPortShared)
        ));
        assert!(matches!(
            joiner.join(
                &joined,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(joined.udp(), &port, kept)
            ),
            Err(why) if why == no_socket()
        ));
    }

    /// Why no host makes a socket by an `#iface=` that is an address of the other family: for good
    /// where an interface may be named by an address, and as a name no interface has yet otherwise.
    fn no_socket() -> LinkOpenError {
        // Each brings the runtime's `interface-by-address`.
        if cfg!(any(
            feature = "multicast-locator-keys",
            feature = "scout-survey"
        )) {
            LinkOpenError::Unsupported
        } else {
            LinkOpenError::Refused
        }
    }

    /// A group whose keys make no socket is refused, and the refusal is the open's: an `#iface=`
    /// that is an address of the other family is found before any membership is installed.
    #[test]
    fn a_group_whose_keys_make_no_socket_is_refused() {
        assert!(matches!(
            groups().join(
                &read("udp/239.255.77.12:0#iface=::1"),
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(why) if why == no_socket()
        ));
    }

    /// A group on the loopback's all-hosts group on port 0, pinned to the loopback by its name, as
    /// the session tests of the host name one, is joined, open, and given a port of its own.
    /// Turned red by a joiner that refuses a group the host's sockets join.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_group_pinned_to_the_loopback_by_name_is_joined_and_open() {
        let mut joined = groups()
            .join(
                &read("udp/224.0.0.1:0#iface=lo"),
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("the group is joined on the loopback")
            .transport;
        assert!(joined.open(), "both halves of the group stand");
        assert_ne!(joined.group().port(), 0, "the port the host gave");
        joined.send_to_group(b"join");
        assert!(joined.carrier_up(), "a send to the group fails nothing");
    }

    /// A group named on port 0 joined again binds the port its first join was given, so it is
    /// addressed by one port for as long as the session holds it. Turned red by a join again that
    /// asks the host for a port anew (`JoinedGroup::port_of` not read), or a first join whose
    /// port is not kept (`JoinedGroup::keep`).
    #[cfg(all(feature = "group-port-kept", target_os = "linux"))]
    #[test]
    fn a_group_of_port_0_joined_again_binds_the_port_it_was_given() {
        let joiner = groups();
        let group = read("udp/224.0.0.1:0#iface=lo");
        let port = core::cell::Cell::new(None);
        let first = joiner
            .join(
                &group,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(group.udp(), &port, []),
            )
            .expect("the group is joined on the loopback")
            .transport;
        let kept = port.get().map(|at| (group.udp().expect("a UDP group"), at));
        let again = joiner
            .join(
                &group,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(group.udp(), &port, kept),
            )
            .expect("the group is joined again")
            .transport;
        assert_ne!(first.group().port(), 0, "the port the host gave");
        assert_eq!(again.group().port(), first.group().port());
    }

    /// A join sends from a port the host chose unless its endpoint names one, which it says before the
    /// host is asked, so what the host answers of a port the test holds is no part of this. Turned red
    /// by a joiner that says so of a named port, whose session would begin with no Close where one
    /// before it sent from it, or of none.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_join_says_whether_the_host_chose_the_port_it_sends_from() {
        let port = core::cell::Cell::new(None);
        let held = std::net::UdpSocket::bind("127.0.0.1:0").expect("a port of the loopback");
        let held_at = held.local_addr().expect("the port the host gave").port();
        for (keys, new) in [
            (std::string::String::new(), true),
            (std::string::String::from("#bind=127.0.0.1:0"), true),
            (std::format!("#bind=127.0.0.1:{held_at}"), false),
        ] {
            let iface = if keys.is_empty() {
                "#iface=lo"
            } else {
                ";iface=lo"
            };
            let group = read(&std::format!("udp/224.0.0.1:0{keys}{iface}"));
            let joined = JoinedGroup::read(None, &port, []);
            let answer = groups().join(&group, GroupOptions::default(), UNSIZED, &joined);
            assert!(answer.is_ok() || !new, "{keys}: joined on the loopback");
            // A build that reads no key leaves every port to the host.
            let new = new || !cfg!(feature = "multicast-locator-keys");
            assert_eq!(joined.is_sent_from_new_port(), new, "{keys}");
        }
    }

    /// The joiner holds no table of its groups' ports in any build: it is its two link policies
    /// and nothing else, the ports a build keeps (`group-port-kept`) being kept in the session's
    /// rows of groups, and a build without them binds the port the group's endpoint names, as
    /// zenoh-pico's open binds its locator's. Turned red by a table or a field the joiner holds
    /// beside its policies.
    #[test]
    fn the_joiner_holds_no_table_of_its_groups_ports() {
        assert!(
            core::mem::size_of::<HostGroups<host::UdpSocket>>()
                <= core::mem::size_of::<(Loopback, bool)>()
        );
    }

    /// The host's groups with the `reth/` groups of its raw packet sockets beside them, as an ABI
    /// whose build joins `reth/` groups composes the two.
    #[cfg(all(feature = "raweth", target_os = "linux"))]
    fn with_raweth() -> impl GroupJoiner {
        crate::raweth_group::RawethJoiner::new(groups(), wz_runtime_posix::raweth::PosixRawEthOpen)
    }

    /// A `reth/` group reaches the raw packet sockets and a `udp/` group the host's UDP sockets.
    /// Each names an interface the request holds and no host has, which either's sockets refuse as one
    /// that may come: the kernel the `reth/` open, with `CAP_NET_RAW` or without, where the UDP
    /// joiner would answer `Unsupported`, and the host's lookup the `udp/` group, where a composition
    /// that wraps no host groups would answer `Unsupported`.
    #[cfg(all(feature = "raweth", target_os = "linux"))]
    #[test]
    fn a_reth_group_reaches_the_raw_sockets_and_a_udp_group_the_hosts() {
        let joiner = with_raweth();
        assert!(matches!(
            joiner.join(
                &read("reth/02:00:00:00:00:01#iface=wzabsentif0"),
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Refused)
        ));
        assert!(matches!(
            joiner.join(
                &read("udp/239.255.77.12:0#iface=wzabsentif0"),
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Refused)
        ));
    }

    /// Every key a group's endpoint states is one its two sockets are made by, and an endpoint
    /// that states none asks for none of them. A link that chose no interface is refused where the
    /// session says so. Turned red by a key read off the endpoint that no socket is given.
    #[cfg(feature = "multicast-locator-keys")]
    #[test]
    fn a_group_endpoints_keys_are_what_its_sockets_are_made_by() {
        let keyed =
            read("udp/239.1.2.3:0#iface=eth0;ttl=4;join=239.1.2.4;bind=10.0.0.1:0;dscp=0x28");
        let config = config_of(keyed.udp().expect("a UDP group"), true, Loopback::OsDefault);
        assert_eq!(config.iface, Some("eth0"));
        assert_eq!(config.sends.ttl, Some(4));
        assert_eq!(
            config.extra_joins,
            [core::net::IpAddr::from([239, 1, 2, 4])]
        );
        assert_eq!(
            config.sends.bind,
            Some(core::net::SocketAddr::from(([10, 0, 0, 1], 0)))
        );
        assert_eq!(config.sends.dscp, Some(0x28));
        assert!(config.link_requires_iface);

        let bare = read("udp/239.1.2.3:0");
        let config = config_of(bare.udp().expect("a UDP group"), false, Loopback::OsDefault);
        assert_eq!(
            (
                config.iface,
                config.sends.ttl,
                config.sends.bind,
                config.sends.dscp
            ),
            (None, None, None, None)
        );
        assert!(config.extra_joins.is_empty());
        assert_eq!(config.link_requires_iface, !UNPINNED_LINKS);
    }

    /// The buffers a group's endpoint states are the ones its sockets are made by, and an endpoint
    /// that states none asks for none. Turned red by a joiner that leaves them in the text.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn the_buffers_a_group_states_are_its_sockets() {
        let sized = |endpoint: &str| {
            let group = read(endpoint);
            let group = group.udp().expect("a UDP group");
            let buffers = config_of(group, false, Loopback::OsDefault).buffers;
            (buffers.send, buffers.receive)
        };
        assert_eq!(
            sized("udp/239.1.2.3:0#iface=lo;so_rcvbuf=4000000;so_sndbuf=8192"),
            (Some(8_192), Some(4_000_000))
        );
        assert_eq!(sized("udp/239.1.2.3:0#iface=lo"), (None, None));
    }

    /// The session's `multicast-loopback` reaches the sockets it joins with, each value the
    /// build lets a session select as the host's same value, and its
    /// `multicast-link-requires-iface` as it holds it. A build without `multicast-loopback`
    /// refuses on and off, and its sockets keep the system's. Red when the joiner sets a loopback
    /// the session did not select, or such a build lets a session select one.
    #[test]
    fn the_sockets_take_the_sessions_link_policies() {
        #[cfg(feature = "multicast-loopback")]
        let values = [
            (MulticastLoopback::OsDefault, Loopback::OsDefault),
            (MulticastLoopback::On, Loopback::On),
            (MulticastLoopback::Off, Loopback::Off),
        ];
        #[cfg(not(feature = "multicast-loopback"))]
        let values = [
            (MulticastLoopback::OsDefault, Loopback::OsDefault),
            (MulticastLoopback::On, Loopback::OsDefault),
            (MulticastLoopback::Off, Loopback::OsDefault),
        ];
        for (selected, on_the_socket) in values {
            let mut policy = SessionPolicy::defaults();
            let selectable = policy.select_multicast_loopback(selected).is_ok();
            #[cfg(not(feature = "multicast-loopback"))]
            assert_eq!(
                selectable,
                selected == MulticastLoopback::OsDefault,
                "{selected:?}"
            );
            if !selectable {
                // A build that holds the policy at another value has no session that selects it.
                continue;
            }
            let joiner = HostGroups::<host::UdpSocket>::of_policy(&policy);
            assert_eq!(
                joiner.loopback_for(GroupOptions::default()),
                on_the_socket,
                "{selected:?}"
            );
            assert_eq!(
                joiner.link_requires_iface,
                policy.multicast_link_requires_iface()
            );
        }
    }

    /// A group that states its own loopback joins with it whatever the session's is, and one that
    /// states none takes the session's. Red when `join` binds every group with the session's.
    #[cfg(feature = "multicast-loopback")]
    #[test]
    fn a_groups_own_loopback_is_taken_over_the_sessions() {
        let joiner = groups();
        for (stated, on_the_socket) in [
            (MulticastLoopback::OsDefault, Loopback::OsDefault),
            (MulticastLoopback::On, Loopback::On),
            (MulticastLoopback::Off, Loopback::Off),
        ] {
            let options = GroupOptions {
                loopback: Some(stated),
            };
            assert_eq!(joiner.loopback_for(options), on_the_socket, "{stated:?}");
        }
        assert_eq!(
            joiner.loopback_for(GroupOptions::default()),
            joiner.loopback,
            "a group that states none takes the session's"
        );
    }

    /// Two members of one group on this host: what one sends reaches the other, from the port of
    /// the sender's own send socket, and a member that left the group reads nothing and is not a
    /// failed link.
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn a_datagram_one_member_sends_reaches_another_from_its_send_socket() {
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_datagram_one_member_sends_reaches_another_from_its_send_socket),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let port = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|probe| probe.local_addr())
            .expect("a free port")
            .port();
        let endpoint = format!("udp/239.255.77.11:{port}#iface=lo");
        let joiner = looped();
        let group = read(&endpoint);
        let GroupHalves {
            transport: mut a,
            receive: _a_reads,
        } = joiner
            .join(
                &group,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("member a joins");
        let GroupHalves {
            transport: mut b,
            receive: mut b_reads,
        } = joiner
            .join(
                &group,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("member b joins");
        assert!(a.open() && b.open());
        a.send_to_group(b"hello group");
        let mut seen = None;
        for _ in 0..200 {
            if b_reads.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (bytes, from) = seen.expect("the datagram reached the other member");
        assert_eq!(bytes, b"hello group");
        assert_ne!(
            from.port(),
            port,
            "the source is the sender's own send socket"
        );
        b.close();
        b_reads.close();
        assert!(!b_reads.recv_with(&mut |_, _| panic!("a datagram for a member that left")));
        assert!(
            b.carrier_up() && b_reads.carrier_up(),
            "a released link is not a failed one"
        );
    }

    /// The host's sockets tell the groups on one port apart, by address and by interface, where the
    /// host hands each its own: the open then lets two groups share a port.
    /// Red when the joiner claims a reading the build did not link, or none where the host hands
    /// each link its own group alone.
    #[cfg(all(
        feature = "multicast-beside-unicast",
        not(feature = "group-shared-port")
    ))]
    #[test]
    fn the_hosts_sockets_tell_groups_apart_where_the_host_does() {
        groups_are_told_apart(cfg!(any(
            target_os = "linux",
            target_os = "android",
            target_os = "windows"
        )));
    }

    /// A build that reads each datagram's arrival (`group-shared-port`) tells them apart on each
    /// host that tells it, the one that hands a socket every group of its port among them.
    /// Red when that build's joiner says of such a host what the host alone does.
    #[cfg(feature = "group-shared-port")]
    #[test]
    fn a_build_that_reads_arrivals_tells_groups_apart_on_each_host_that_tells_them() {
        groups_are_told_apart(cfg!(any(
            target_os = "linux",
            target_os = "android",
            target_os = "windows",
            target_os = "macos"
        )));
    }

    /// The joiner of the host's sockets tells two groups of one port apart, or not, as `told`.
    #[cfg(feature = "multicast-beside-unicast")]
    fn groups_are_told_apart(told: bool) {
        assert_eq!(
            <HostGroups<host::UdpSocket> as GroupJoiner>::groups_apart(&groups()),
            if told {
                GroupsApart::ByInterface
            } else {
                GroupsApart::ByNothing
            }
        );
    }

    /// Each group takes its own loopback over the session's, at the socket: two groups, each of a
    /// joiner whose session loops back, the first stating loopback off and the second on, each with
    /// a second member on this host that states none. What the first group's member sends does not
    /// come back to this host; what the second's sends does. Red when `join` binds every group
    /// with the session's loopback, or the option reaches no socket.
    ///
    /// Needs an interface that carries multicast and is not a loopback one: on a loopback
    /// interface what is sent is what is received, so a member that loops nothing back is still
    /// heard there, and the test refuses to read such a host's answer as a verdict.
    #[cfg(feature = "multicast-loopback")]
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn each_group_loops_back_as_its_own_option_says() {
        if enter_network(
            "multicast-loopback",
            &libtest_name!(each_group_loops_back_as_its_own_option_says),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let free = || {
            std::net::UdpSocket::bind("0.0.0.0:0")
                .and_then(|probe| probe.local_addr())
                .expect("a free port")
                .port()
        };
        let named = std::env::var("WZ_TEST_GROUP_IFACE").ok();
        let loopback_iface = named.as_deref().is_some_and(|iface| {
            iface
                .parse::<std::net::IpAddr>()
                .map_or(iface == "lo", |address| address.is_loopback())
        });
        assert!(
            !loopback_iface,
            "WZ_TEST_GROUP_IFACE names a loopback interface, where a group that loops nothing \
             back is heard all the same: name one that is not"
        );
        // The device of the network the test entered, which is no loopback.
        let iface = named.as_deref().unwrap_or("wzhost0");
        for (address, stated, comes_back) in [
            ("239.255.77.41", MulticastLoopback::Off, false),
            ("239.255.77.42", MulticastLoopback::On, true),
        ] {
            // A joiner of each group's own: a joiner keeps the port of every group it joined, and
            // a build of one group face holds one.
            let joiner = HostGroups {
                loopback: Loopback::On,
                ..groups()
            };
            let group = read(&format!("udp/{address}:{}#iface={iface}", free()));
            let own = GroupOptions {
                loopback: Some(stated),
            };
            let GroupHalves {
                transport: mut sender,
                receive: mut sender_reads,
            } = joiner
                .join(
                    &group,
                    own,
                    UNSIZED,
                    &JoinedGroup::read(None, &core::cell::Cell::new(None), []),
                )
                .expect("the stating member joins");
            let GroupHalves {
                transport: mut other,
                receive: mut other_reads,
            } = joiner
                .join(
                    &group,
                    GroupOptions::default(),
                    UNSIZED,
                    &JoinedGroup::read(None, &core::cell::Cell::new(None), []),
                )
                .expect("the other member joins");
            assert!(sender.open() && other.open());
            sender.send_to_group(b"looped?");
            let mut seen = false;
            for _ in 0..100 {
                if other_reads.recv_with(&mut |bytes, _| seen |= bytes == b"looped?") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(seen, comes_back, "{address}, loopback {stated:?}");
            sender.close();
            sender_reads.close();
            other.close();
            other_reads.close();
        }
    }
}
