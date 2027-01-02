// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast sockets a node opens, built with no runtime.
//!
//! A multicast socket is made of policy and not only of calls: which interface an `#iface=` names,
//! what a link with none joins and sends on, whether a refused membership ends the bind, which
//! loopback a group gets, what the hop limit is. That policy is the same whichever runtime reads
//! from the socket, so it is built here once. [`bind_joined`] makes the socket that receives a
//! group (and sends to it), and [`bind_sender`] the one that only sends; each is a bound,
//! non-blocking `socket2::Socket` that a runtime adopts (tokio's `UdpSocket::from_std`, a
//! cooperative host's poll loop) together with the group address the datagrams are written to.
//!
//! What stays with the runtime is what is not socket policy: the datagram I/O, and the traffic
//! class (`#dscp=`), which the tokio runtime sets through its own socket type after adoption.

use std::io;
use std::net::{IpAddr, SocketAddr};

use socket2::{Domain, Protocol, Socket, Type};

/// Whether a same-host member of a group observes what the socket sends, as the
/// `multicast-loopback` policy states it. `OsDefault` sets nothing, which is what upstream does
/// (it sets `IP_MULTICAST_LOOP` nowhere); `On` and `Off` set it on every multicast socket opened.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Loopback {
    /// Leave the operating system's setting alone.
    #[default]
    OsDefault,
    /// Set `IP_MULTICAST_LOOP` on.
    On,
    /// Set `IP_MULTICAST_LOOP` off.
    Off,
}

/// The multicast knobs a UDP locator's `#`-config span can carry, as one value rather than
/// several parameters.
///
/// zenoh names them together in one module (`config::UDP_MULTICAST_IFACE` / `_JOIN` / `_TTL`,
/// `zenoh-link-udp/src/lib.rs:108-112`) and consumes them in one function, so they travel together
/// here too. `Default` is the behaviour before there were keys to read: no interface pin, no extra
/// groups, the OS hop limit and the OS loopback.
///
/// The traffic class (`#dscp=`) is not here: it is set on the socket a runtime adopts, through
/// that runtime's own socket type.
#[derive(Debug, Default, Clone, Copy)]
pub struct SocketConfig<'a> {
    /// `#iface=<name-or-ip>` (R311y454): which interface's membership is installed and which one
    /// egress leaves by.
    pub iface: Option<&'a str>,
    /// `#ttl=<n>`: the multicast hop limit. `None` leaves the OS default, which is 1 — one subnet.
    pub ttl: Option<u32>,
    /// `#join=<group>` groups, joined in addition to the locator's own group, each of its family.
    pub extra_joins: &'a [IpAddr],
    /// R2791 — `#bind=<host:port>` (zenoh `BIND_SOCKET`): the LOCAL address the SENDING socket
    /// binds. Read by [`bind_sender`] only; the joined socket binds its family's wildcard or it
    /// cannot receive the group at all, which is the split upstream makes between the `ucast_sock`
    /// it binds here and the `mcast_sock` it does not.
    pub bind: Option<SocketAddr>,
    /// The `multicast-loopback` policy.
    pub loopback: Loopback,
    /// The `multicast-link-requires-iface` policy: a multicast LINK (the joined socket of
    /// [`RxBind::Wildcard`] and the send half of `bind_sender(.., link = true)`) is refused when
    /// the locator did not resolve to an interface. Scouting sockets are not links and ignore it.
    /// `false` is upstream's behaviour, an unpinned link on its chosen interface.
    pub link_requires_iface: bool,
}

impl SocketConfig<'_> {
    /// Every `#join=` group as an address of the locator group's own family (`of_family`),
    /// `family` naming it for the refusal.
    ///
    /// Refused rather than skipped, and refused BEFORE any membership is installed: a
    /// partially-joined receiver is subscribed to some of what it was told and silent about the
    /// rest, which is the shape that looks configured and is not. A group of the OTHER family is
    /// refused as upstream refuses it: it parses each `join` as the group's own address type
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
    /// `let g: Ipv6Addr = g.parse().map_err(|e| zerror!("{}: {}", mcast_addr, e))?;`).
    fn joins_of<A>(&self, family: &str, of_family: fn(IpAddr) -> Option<A>) -> io::Result<Vec<A>> {
        self.extra_joins
            .iter()
            .map(|g| {
                of_family(*g).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "#join={g} is not an {family} multicast group, and the \
                             locator's own group is {family}"
                        ),
                    )
                })
            })
            .collect()
    }
}

/// `address` when it is an IPv4 one.
fn v4_of(address: IpAddr) -> Option<std::net::Ipv4Addr> {
    match address {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(_) => None,
    }
}

/// `address` when it is an IPv6 one.
fn v6_of(address: IpAddr) -> Option<std::net::Ipv6Addr> {
    match address {
        IpAddr::V6(v6) => Some(v6),
        IpAddr::V4(_) => None,
    }
}

/// Whether [`Plan::resolve`] reads `#join=`. A sender installs no membership, so it must neither
/// use nor refuse the list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JoinsRead {
    Yes,
    No,
}

/// R3126 -- what a joined multicast socket binds locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RxBind {
    /// The family wildcard: what a multicast LINK reads on (upstream's `mcast_sock`).
    Wildcard,
    /// The group address itself: what a SCOUTING socket reads on, on unix.
    Group,
}

impl RxBind {
    /// Whether an IPv4 membership the kernel refuses is skipped (and logged) rather than failing
    /// the bind.
    ///
    /// A scouting socket skips it, as upstream's does: `bind_mcast_port` joins the group on each
    /// interface address in turn and, when one join fails, warns and goes on
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `Unable to join multicast group {} on interface {}: {}`); only a failure to create or bind
    /// the socket (and, for an IPv6 group, its one join on interface 0) ends the open. The join
    /// made here is on the interface the kernel chooses, which is the one a host with no default
    /// route cannot name, and a scout or a responder on such a host must still work over the
    /// interfaces it joins one by one. A multicast LINK keeps the strict reading: its membership is
    /// the link.
    fn skips_a_refused_v4_join(self) -> bool {
        match self {
            Self::Wildcard => false,
            Self::Group => true,
        }
    }
}

/// R2584 — a multicast group and its locator config, resolved for the group's address FAMILY
/// before any socket exists.
///
/// The families differ in every primitive a multicast socket needs. An IPv4 interface is selected
/// by one of its ADDRESSES and an IPv6 one by its INDEX. The hop limit is `IP_MULTICAST_TTL` for
/// v4 and `IPV6_MULTICAST_HOPS` for v6. And a `#join=` group must be the locator group's own
/// family. Both constructors take their family-specific steps from here, so the steps they share
/// are written once.
///
/// # Where the v6 arm differs from upstream, and why
///
/// - **The hop limit is honoured.** Upstream only logs a warning for a v6 `ttl`
///   (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
///   `"UDP multicast hop limit not supported for v6 socket: {}. See https://github.com/rust-lang/rust/pull/138744.",`).
///   That warning is about a missing std setter, not a protocol decision, and `socket2` has the
///   setter. So a v6 `#ttl=N` sends with a hop limit of N, where upstream sends with the OS
///   default of 1.
/// - **Membership is installed on the pinned interface.** Upstream joins a v6 group on interface
///   0, the kernel's choice, even when `iface` names one
///   (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.join_multicast_v6(&dst_ip6, 0)`), but
///   its v4 arm joins on the named interface. wz follows the v4 arm for both, so `#iface=` means
///   the same thing whichever family the group is.
enum Plan {
    V4 {
        group: std::net::Ipv4Addr,
        iface: Option<std::net::Ipv4Addr>,
        joins: Vec<std::net::Ipv4Addr>,
    },
    V6 {
        group: std::net::Ipv6Addr,
        iface: Option<u32>,
        joins: Vec<std::net::Ipv6Addr>,
    },
}

impl Plan {
    /// Resolve `#iface=` and, for a receiver, `#join=` against the group's family. The interface
    /// is resolved first, as before R2584.
    fn resolve(group: IpAddr, cfg: &SocketConfig<'_>, joins: JoinsRead) -> io::Result<Self> {
        use crate::link_interfaces::{multicast_iface_selector_v4, multicast_iface_selector_v6};

        Ok(match group {
            IpAddr::V4(group) => Self::V4 {
                group,
                iface: cfg
                    .iface
                    .map(multicast_iface_selector_v4)
                    .transpose()?
                    .flatten(),
                joins: match joins {
                    JoinsRead::Yes => cfg.joins_of("IPv4", v4_of)?,
                    JoinsRead::No => Vec::new(),
                },
            },
            IpAddr::V6(group) => Self::V6 {
                group,
                iface: cfg
                    .iface
                    .map(multicast_iface_selector_v6)
                    .transpose()?
                    .flatten(),
                joins: match joins {
                    JoinsRead::Yes => cfg.joins_of("IPv6", v6_of)?,
                    JoinsRead::No => Vec::new(),
                },
            },
        })
    }

    /// R3335 -- the interface an UNPINNED IPv4 multicast LINK joins and sends on: the first
    /// non-loopback IPv4 address `candidates` offers, which is what upstream's UDP multicast link
    /// does when no `#iface=` is given (it fills its local address from
    /// `get_unicast_addresses_of_multicast_interfaces()`, then `join_multicast_v4(&group,
    /// &src_ip4)` and `set_multicast_if_v4(src_ip4)` on that address:
    /// `io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.join_multicast_v4(&dst_ip4, &src_ip4)`).
    /// Until R3335 wz filled the BIND address from the same list (R2859) but joined on
    /// `INADDR_ANY` and pinned nothing, so on a host with several interfaces the kernel chose the
    /// membership and the egress, and the link's reported address and its membership could name
    /// different interfaces.
    ///
    /// `candidates` is an INPUT so a one-NIC host can prove the choice over a several-NIC list;
    /// the caller passes the live `unicast_addresses_of_multicast_interfaces()`. A `#iface=` the
    /// plan already resolved is kept as it is, an IPv6 plan is unchanged (upstream joins a v6
    /// group on index 0 whatever the address), and a host with no such address stays on
    /// `INADDR_ANY`, which is the address upstream falls through to.
    fn with_link_default_iface(self, candidates: Option<Vec<IpAddr>>) -> Self {
        match self {
            Self::V4 {
                group,
                iface: None,
                joins,
            } => Self::V4 {
                group,
                iface: candidates.and_then(|ips| {
                    ips.into_iter().find_map(|ip| match ip {
                        IpAddr::V4(v4) if !v4.is_loopback() => Some(v4),
                        _ => None,
                    })
                }),
                joins,
            },
            other => other,
        }
    }

    /// Whether the locator resolved to an interface. An `#iface=` this build cannot honour, or one
    /// it could not settle, resolves to none and leaves the plan unpinned like a locator that has
    /// no key, which is why this reads the plan and not the key.
    fn interface_is_chosen(&self) -> bool {
        match self {
            Self::V4 { iface, .. } => iface.is_some(),
            Self::V6 { iface, .. } => iface.is_some(),
        }
    }

    /// The `multicast-link-requires-iface` rule for a link: with `cfg` stating it, a plan with no
    /// interface is refused. It is called on the plan [`Self::resolve`] made and before
    /// [`Self::with_link_default_iface`] fills one in, since the default is the choice nobody
    /// made, and before any socket exists, so a refusal leaves no membership behind.
    fn require_chosen_interface(&self, cfg: &SocketConfig<'_>) -> io::Result<()> {
        if cfg.link_requires_iface && !self.interface_is_chosen() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a multicast link needs an interface its locator chose (`#iface=`), and \
                 this one has none, so the multicast-link-requires-iface policy refuses it",
            ));
        }
        Ok(())
    }

    /// The datagrams a link of this plan keeps: those sent to its group or a `#join=` group, on
    /// its interface where it names one the host's table resolves to exactly one index.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))]
    fn destinations(&self) -> wz_dgram_dest::Destinations {
        let only = |indices: Option<Vec<u32>>| match indices.as_deref() {
            Some([index]) if *index != 0 => Some(*index),
            _ => None,
        };
        match self {
            Self::V4 {
                group,
                iface,
                joins,
            } => wz_dgram_dest::Destinations::of_groups(
                std::iter::once(group).chain(joins).map(|g| IpAddr::V4(*g)),
                iface.and_then(|address| {
                    only(
                        crate::link_interfaces::interface_indices_of_address(IpAddr::V4(address))
                            .ok(),
                    )
                }),
            ),
            Self::V6 {
                group,
                iface,
                joins,
            } => wz_dgram_dest::Destinations::of_groups(
                std::iter::once(group).chain(joins).map(|g| IpAddr::V6(*g)),
                iface.filter(|index| *index != 0),
            ),
        }
    }

    fn domain(&self) -> Domain {
        match self {
            Self::V4 { .. } => Domain::IPV4,
            Self::V6 { .. } => Domain::IPV6,
        }
    }

    /// The wildcard address of the group's family, on `port`. A socket bound to a unicast address
    /// cannot receive datagrams addressed to the group.
    fn wildcard(&self, port: u16) -> SocketAddr {
        match self {
            Self::V4 { .. } => SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, port)),
            Self::V6 { .. } => SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port)),
        }
    }

    /// R3126 -- the local address a joined socket binds: the wildcard, or the group itself where
    /// the caller reads on it and the platform lets a socket be bound to one. Windows binds no
    /// multicast address, so a scouting socket there binds its family's wildcard and keeps its
    /// group's datagrams by each one's destination instead ([`bind_joined`]).
    ///
    /// Upstream binds the IPv4 wildcard on Windows whatever the family
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `std::net::Ipv4Addr::UNSPECIFIED.into()`), on a
    /// socket made for the group's family, which an IPv6 group's socket cannot bind; the family's
    /// own wildcard is the bind that receives the group in either.
    fn rx_bind_addr(&self, port: u16, rx_bind: RxBind) -> SocketAddr {
        match rx_bind {
            RxBind::Wildcard => self.wildcard(port),
            RxBind::Group => {
                if cfg!(unix) {
                    self.peer(port)
                } else {
                    self.wildcard(port)
                }
            }
        }
    }

    /// R2791 — the local address the SENDING socket binds: `#bind=` when given, else the family
    /// wildcard on an EPHEMERAL port, which is both what this constructor bound before there was a
    /// key to read and what upstream falls back to. `group_port` names the group for the family
    /// check and the refusal only; it is never the local port.
    ///
    /// Upstream's counterpart is the `local_addr` its multicast manager derives for the
    /// `ucast_sock`
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `let bind_addr = SocketAddr::from_str(bind_socket)?;`),
    /// and two of its properties are deliberate rather than incidental:
    ///
    /// - The value is a LITERAL `host:port`, never resolved: the endpoint's reader parses it with
    ///   `SocketAddr::from_str` as upstream does here, while the unicast dial path resolves the
    ///   same key through a name lookup that would accept hostnames zenoh refuses on this one.
    /// - A `bind` of the other family is REFUSED rather than ignored, in upstream's own words.
    ///   Binding IPv4 and joining IPv6 cannot work, and silently falling back to the wildcard
    ///   would egress from an address the operator did not ask for -- the same posture as the
    ///   group parse.
    ///
    /// R2859 — and upstream then fills an UNSPECIFIED `local_addr` from an interface address,
    /// which this does too ([`Self::fill_unspecified`]): the socket still bound the wildcard, and
    /// the bound address is what names the link. Upstream reports it as the multicast link's
    /// `src`, in the adminspace `sessions[]` row and in the stats registry's labels, so reporting
    /// `udp/0.0.0.0:<port>` would differ from upstream's interface address.
    fn egress_local_addr(
        &self,
        bind: Option<SocketAddr>,
        iface: Option<&str>,
        group_port: u16,
    ) -> io::Result<SocketAddr> {
        let Some(bind_addr) = bind else {
            return Ok(self.fill_unspecified(self.wildcard(0), iface));
        };
        let group = self.peer(group_port);
        match (bind_addr, group) {
            (SocketAddr::V6(local), SocketAddr::V4(dest)) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Protocols must match: Cannot bind to IPv6 {local} and join IPv4 {dest}"),
            )),
            (SocketAddr::V4(local), SocketAddr::V6(dest)) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Protocols must match: Cannot bind to IPv4 {local} and join IPv6 {dest}"),
            )),
            // Upstream fills after EITHER branch, so a `#bind=` naming the wildcard is filled
            // like no `#bind=` at all.
            _ => Ok(self.fill_unspecified(bind_addr, iface)),
        }
    }

    /// R2859 — upstream's fill of an unspecified multicast send address
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `// Get default iface address to bind the socket on if provided`):
    /// the `#iface=` value's address in the group's family when one is given, else the first
    /// non-loopback address of the group's family on an interface that can carry multicast, else
    /// the wildcard unchanged. A specified address is returned as it is.
    ///
    /// One divergence, for bindability: an IPv6 LINK-LOCAL address is bound with the interface's
    /// scope id, where upstream sets the address alone. The kernel refuses to bind a link-local
    /// address without a scope, so the unscoped form would turn upstream's fill into a failed bind
    /// on exactly the hosts whose first v6 address is link-local.
    fn fill_unspecified(&self, addr: SocketAddr, iface: Option<&str>) -> SocketAddr {
        use crate::link_interfaces::{
            interface_indices_of_address, unicast_addresses_of_interface,
            unicast_addresses_of_multicast_interfaces,
        };

        if !addr.ip().is_unspecified() {
            return addr;
        }
        let v6 = matches!(self, Self::V6 { .. });
        let family = |ip: &IpAddr| ip.is_ipv6() == v6;
        let chosen = match (self, iface) {
            // The v4 plan already resolved `#iface=` to the address the membership and the
            // egress pin use; it is the one upstream picks.
            (
                Self::V4 {
                    iface: Some(ip), ..
                },
                _,
            ) => Some(IpAddr::V4(*ip)),
            // Only an `#iface=` the plan HONOURED (it resolved an index): a build without
            // `locator-iface` ignores the key, and the fill must not honour what the membership
            // and the egress pin did not.
            (Self::V6 { iface: Some(_), .. }, Some(name)) => match name.parse::<IpAddr>() {
                Ok(ip) => Some(ip).filter(family),
                Err(_) => unicast_addresses_of_interface(name)
                    .ok()
                    .and_then(|ips| ips.into_iter().find(family)),
            },
            _ => unicast_addresses_of_multicast_interfaces()
                .and_then(|ips| ips.into_iter().find(|ip| !ip.is_loopback() && family(ip))),
        };
        let Some(ip) = chosen else {
            return addr;
        };
        let mut filled = SocketAddr::new(ip, addr.port());
        if let (SocketAddr::V6(v6addr), IpAddr::V6(ip6)) = (&mut filled, ip) {
            // `fe80::/10`, spelled out: `is_unicast_link_local` postdates the MSRV.
            if ip6.segments()[0] & 0xffc0 == 0xfe80 {
                let scope = match self {
                    Self::V6 {
                        iface: Some(index), ..
                    } => Some(*index),
                    _ => interface_indices_of_address(ip)
                        .ok()
                        .and_then(|ix| ix.into_iter().next()),
                };
                match scope {
                    Some(scope) => v6addr.set_scope_id(scope),
                    // A link-local address with no known interface cannot be bound; the wildcard
                    // can.
                    None => return addr,
                }
            }
        }
        filled
    }

    /// The address a link's datagrams to the group leave from when nothing named one
    /// ([`Self::fill_unspecified`] found no interface), learned by connecting a probe of the
    /// group's family, pinned as the sender is, to the group: the kernel picks the source it would
    /// pick for each send. A link-local source is read back without its zone and is given the
    /// interface that holds it. `None` when the kernel picks none, which leaves the sender on the
    /// wildcard. A sender bound to its source is one a receiver can tell its own datagrams by.
    fn learned_source(&self, wildcard: SocketAddr, port: u16) -> Option<SocketAddr> {
        let probe = Socket::new(self.domain(), Type::DGRAM, Some(Protocol::UDP)).ok()?;
        self.pin_link_egress(&probe, wildcard).ok()?;
        probe.connect(&self.peer(port).into()).ok()?;
        let mut source = probe.local_addr().ok()?.as_socket()?;
        if source.ip().is_unspecified() {
            return None;
        }
        source.set_port(wildcard.port());
        if let SocketAddr::V6(v6) = &mut source {
            // `fe80::/10`, spelled out as `fill_unspecified` spells it.
            if v6.scope_id() == 0 && v6.ip().segments()[0] & 0xffc0 == 0xfe80 {
                let zone =
                    crate::link_interfaces::interface_indices_of_address(IpAddr::V6(*v6.ip()))
                        .ok()?
                        .into_iter()
                        .next()?;
                v6.set_scope_id(zone);
            }
        }
        Some(source)
    }

    /// Where a datagram is written: the group itself.
    fn peer(&self, port: u16) -> SocketAddr {
        match self {
            Self::V4 { group, .. } => SocketAddr::from((*group, port)),
            Self::V6 { group, .. } => SocketAddr::from((*group, port)),
        }
    }

    /// The egress interface of a multicast LINK's sending socket: the interface of the address it
    /// binds, `local` ([`Self::egress_local_addr`]), which is upstream's rule for its `ucast_sock`
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.set_multicast_if_v4(addr)` on the
    /// local IPv4 address, and @ `match zenoh_util::net::get_index_of_interface(local_addr.ip())`
    /// for IPv6). So a `#bind=` address chooses the egress as well as the source, and an IPv6 link
    /// leaves by the interface its address is on rather than by the kernel's choice.
    ///
    /// An IPv6 address no interface carries refuses the link, as upstream's `bail!` does. A
    /// link-local address carries its interface as its scope. Two cases keep the egress
    /// [`Self::pin_egress`] sets, because there is no address to derive one from: a host whose
    /// interface table cannot be read, and the IPv6 wildcard a host with no IPv6 address to fill
    /// it with is left on.
    ///
    /// The second is a deliberate divergence. Upstream refuses that link: no interface carries
    /// `::` (`commons/zenoh-util/src/net/mod.rs` @
    /// `.ok_or_else(|| zerror!("No interface found with address {addr}").into())`), and its link
    /// bails on the lookup (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
    /// `Err(e) => bail!("{}: {}", mcast_addr, e),`). wz opens it on the kernel's interface, as it
    /// does for the IPv4 wildcard: a link upstream cannot open at all is one no upstream peer
    /// depends on being refused, and `multicast-link-requires-iface` is the policy that refuses an
    /// unchosen interface where a deployment wants that.
    fn pin_link_egress(&self, raw: &Socket, local: SocketAddr) -> io::Result<()> {
        match local {
            SocketAddr::V4(local) => raw.set_multicast_if_v4(local.ip()),
            SocketAddr::V6(local) => match link_egress_index_v6(
                local,
                crate::link_interfaces::interface_indices_of_address,
            )? {
                Some(index) => raw.set_multicast_if_v6(index),
                None => self.pin_egress(raw),
            },
        }
    }

    /// The egress interface: the one `#iface=` pinned, or the one the system's routing picks. A
    /// Windows IPv4 socket that states no interface sends its group's datagrams out of the
    /// loopback, which no other host hears, so there the routing's choice is stated, by the
    /// unspecified address; every other host's sockets start on it.
    fn pin_egress(&self, raw: &Socket) -> io::Result<()> {
        match self {
            Self::V4 { iface: None, .. } if cfg!(windows) => {
                raw.set_multicast_if_v4(&std::net::Ipv4Addr::UNSPECIFIED)
            }
            Self::V4 {
                iface: Some(addr), ..
            } => raw.set_multicast_if_v4(addr),
            Self::V6 {
                iface: Some(index), ..
            } => raw.set_multicast_if_v6(*index),
            _ => Ok(()),
        }
    }

    /// Join the locator's group and every `#join=` group, all on the SAME socket and the SAME
    /// membership interface. R311y832 — one bound port serving several groups is the point of
    /// `join` (zenoh `multicast.rs:316-347`), and zenoh passes one source interface to every join
    /// in that loop. Unpinned, the interface is the kernel's choice: `INADDR_ANY` for v4 and index
    /// 0 for v6 -- except a multicast LINK's v4 plan, which [`Self::with_link_default_iface`] has
    /// already pointed at upstream's chosen interface (R3335), so `iface` is `Some` by the time it
    /// gets here.
    ///
    /// `skip_refused_v4` turns a refused IPv4 membership into a warning and a move on to the next
    /// group, which is what a scouting socket does (see [`RxBind::skips_a_refused_v4_join`]); an
    /// IPv6 join is always strict.
    fn join_groups(&self, raw: &Socket, skip_refused_v4: bool) -> io::Result<()> {
        match self {
            Self::V4 {
                group,
                iface,
                joins,
            } => {
                let on = iface.unwrap_or(std::net::Ipv4Addr::UNSPECIFIED);
                for g in core::iter::once(group).chain(joins) {
                    match raw.join_multicast_v4(g, &on) {
                        Ok(()) => {}
                        Err(e) if skip_refused_v4 => {
                            log::warn!("unable to join multicast group {g} on interface {on}: {e}");
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
            Self::V6 {
                group,
                iface,
                joins,
            } => {
                let on = iface.unwrap_or(0);
                for g in core::iter::once(group).chain(joins) {
                    // QNX: `libc` has no `ipv6_mreq` there, so socket2 has no IPv6 group join (it
                    // compiles the method out for `nto`). The request is refused, never skipped: a
                    // peer that asked for an IPv6 group must be told it is not in it. IPv4 joins
                    // are unaffected. The struct is POSIX's and could be written by hand, but its
                    // QNX header has not been read, so no layout is guessed here.
                    #[cfg(not(target_os = "nto"))]
                    raw.join_multicast_v6(g, on)?;
                    #[cfg(target_os = "nto")]
                    {
                        let _ = (g, on);
                        return Err(io::Error::new(
                            io::ErrorKind::Unsupported,
                            "an IPv6 multicast group cannot be joined on QNX: libc has no ipv6_mreq",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// The `multicast-loopback` policy on this socket: whether a same-host member of the group
    /// observes what it sends. `OsDefault` sets nothing, which is what upstream does (it sets
    /// `IP_MULTICAST_LOOP` nowhere).
    fn loop_back(&self, raw: &Socket, policy: Loopback) -> io::Result<()> {
        let on = match policy {
            Loopback::OsDefault => return Ok(()),
            Loopback::On => true,
            // Winsock's option is the receiver's: set here it would stop this node hearing its host,
            // and keep nothing of what it sends from the members on it.
            Loopback::Off if cfg!(windows) => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "multicast-loopback is off, which a Windows host cannot carry out",
                ))
            }
            Loopback::Off => false,
        };
        match self {
            Self::V4 { .. } => raw.set_multicast_loop_v4(on),
            Self::V6 { .. } => raw.set_multicast_loop_v6(on),
        }
    }

    /// `#ttl=`: the v4 TTL or the v6 hop limit, which is the same knob under each family's name.
    fn set_hop_limit(&self, raw: &Socket, ttl: u32) -> io::Result<()> {
        match self {
            Self::V4 { .. } => raw.set_multicast_ttl_v4(ttl),
            Self::V6 { .. } => raw.set_multicast_hops_v6(ttl),
        }
    }
}

/// The interface index an IPv6 multicast link's sending socket bound to `local` leaves by
/// (`Plan::pin_link_egress`), with `carriers` answering which interfaces carry an address: the
/// scope of a link-local address, else the first carrier of the address. `None` where there is no
/// address to derive one from (the wildcard) or the carriers cannot be named, and the caller keeps
/// the egress it would otherwise have. Kept apart from the interface table so that each case can
/// be tested without a host of that shape.
fn link_egress_index_v6(
    local: std::net::SocketAddrV6,
    carriers: impl FnOnce(IpAddr) -> Result<Vec<u32>, crate::link_interfaces::IfaceResolveError>,
) -> io::Result<Option<u32>> {
    use crate::link_interfaces::IfaceResolveError;

    if local.scope_id() != 0 {
        return Ok(Some(local.scope_id()));
    }
    if local.ip().is_unspecified() {
        return Ok(None);
    }
    match carriers(IpAddr::V6(*local.ip())) {
        Ok(found) => match found.first() {
            Some(index) => Ok(Some(*index)),
            None => Err(io::Error::new(
                io::ErrorKind::AddrNotAvailable,
                format!(
                    "No interface found with address {}: a multicast link sends from an \
                     address of the interface it leaves by",
                    local.ip()
                ),
            )),
        },
        Err(IfaceResolveError::Undetermined) => Ok(None),
        Err(e) => Err(io::Error::other(format!(
            "the interface of {} could not be resolved: {e}",
            local.ip()
        ))),
    }
}

/// A multicast socket built here: bound, non-blocking, with the memberships and options set, and
/// the group address its datagrams are written to.
#[derive(Debug)]
pub struct Bound {
    /// The socket, ready for a runtime to adopt.
    pub socket: Socket,
    /// The group and port a datagram is sent to (`LinkDriver::send` writes here in the tokio
    /// runtime): the group itself.
    pub peer: SocketAddr,
    /// For a joined socket bound to the wildcard (a link's on every host, a scouting socket's on
    /// Windows) on a host that tells each datagram's destination: what reads them, and which
    /// datagrams the socket keeps by them (its group and `#join=` groups, on its interface), so a
    /// datagram the wildcard bind is handed for another group or address of the host is not read as
    /// the socket's own. `None` for a socket bound to its group, which the bind already keeps to its
    /// group, for a sender, and on a host that tells none.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))]
    pub told: Option<(wz_dgram_dest::Receiver, wz_dgram_dest::Destinations)>,
}

/// Make the socket that receives `group` on `port` (and sends to it): `SO_REUSEADDR` and, where it
/// exists, `SO_REUSEPORT` set before the bind, the egress interface pinned when `#iface=` names
/// one, the group and every `#join=` group joined, the loopback policy and the hop limit applied.
///
/// `rx_bind` says what it binds locally ([`RxBind`]) and with it how a refused membership is read.
/// A [`RxBind::Wildcard`] socket is a multicast LINK, and an unpinned one joins and sends on
/// upstream's chosen interface (R3335); a [`RxBind::Group`] socket is a scouting socket, which
/// does not.
///
/// This matches zenoh-pico, which sets `SO_REUSEADDR` and `SO_REUSEPORT` unconditionally on its
/// multicast listener before binding `0.0.0.0:port`
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @ `setsockopt`): the
/// `pico -> wz` multicast interop is exactly the multi-listener case.
pub fn bind_joined(
    group: IpAddr,
    port: u16,
    cfg: &SocketConfig<'_>,
    rx_bind: RxBind,
) -> io::Result<Bound> {
    // Resolve BEFORE touching the socket, so a bad `#iface=` fails without leaving a
    // half-configured group membership behind. R311y832 — the extra `#join=` groups resolve here
    // too, for the same reason: a typo in the third of four groups must not leave two memberships
    // installed and the caller believing it has four.
    let plan = Plan::resolve(group, cfg, JoinsRead::Yes)?;
    // R3335 -- a multicast LINK (the wildcard-bound socket) with no `#iface=` joins and sends on
    // upstream's chosen interface rather than leaving it to the kernel. A scouting socket does
    // not: upstream joins those per interface (see `RxBind::skips_a_refused_v4_join`). A build
    // whose `multicast-link-requires-iface` policy is on refuses that link here instead, ahead of
    // the default, which is a choice nobody made.
    let plan = match rx_bind {
        RxBind::Wildcard => {
            plan.require_chosen_interface(cfg)?;
            plan.with_link_default_iface(
                crate::link_interfaces::unicast_addresses_of_multicast_interfaces(),
            )
        }
        RxBind::Group => plan,
    };

    // `SO_REUSEADDR` and `SO_REUSEPORT` must be set before the bind.
    let raw = Socket::new(plan.domain(), Type::DGRAM, Some(Protocol::UDP))?;
    raw.set_reuse_address(true)?;
    // `SO_REUSEPORT` is a unix socket option and socket2 has no setter for it elsewhere: the
    // first hosted Windows build of `transport-multicast` failed to compile on exactly this call.
    // Upstream sets it under `target_family = "unix"` only
    // (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.set_reuse_port(true)`); on Windows
    // `SO_REUSEADDR` alone is what lets several sockets bind the group port.
    #[cfg(unix)]
    raw.set_reuse_port(true)?;
    // A runtime that polls the socket needs it non-blocking.
    raw.set_nonblocking(true)?;
    // Egress interface: `IP_MULTICAST_IF` is independent of the bind address (the wildcard
    // below), because the multicast interface chooses the egress path, not the local name.
    plan.pin_egress(&raw)?;
    let at = plan.rx_bind_addr(port, rx_bind);
    raw.bind(&at.into())?;
    // A socket bound to the wildcard is handed every datagram of the port the host takes for it,
    // so it keeps its own groups' by their destinations, asked before it joins, so none of its
    // group's datagrams is read without one. One bound to its group is kept to it by the bind.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))]
    let told = if at.ip().is_unspecified() {
        Some((
            wz_dgram_dest::ask_destination(raw_socket(&raw), plan.domain() == Domain::IPV6)
                .map_err(io::Error::from_raw_os_error)?,
            plan.destinations(),
        ))
    } else {
        None
    };

    // Every family-specific step stays on the `socket2` handle, so the two families share one
    // code path (tokio wraps neither the v6 hop limit nor the v6 egress interface).
    plan.join_groups(&raw, rx_bind.skips_a_refused_v4_join())?;
    plan.loop_back(&raw, cfg.loopback)?;
    // R311y832 — the hop limit. Set on THIS socket because this constructor's socket is the one
    // that sends as well as receives; zenoh splits the roles and sets it on its `ucast_sock`
    // (`multicast.rs:363`), which is the sending half there.
    if let Some(ttl) = cfg.ttl {
        plan.set_hop_limit(&raw, ttl)?;
    }
    Ok(Bound {
        socket: raw,
        peer: plan.peer(port),
        #[cfg(any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            windows
        ))]
        told,
    })
}

/// The socket as the host names it, for the reading of each datagram's destination, on the unix
/// systems that reading exists for (`told` of `Bound`).
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
fn raw_socket(socket: &Socket) -> wz_dgram_dest::RawSocket {
    use std::os::fd::AsRawFd;
    socket.as_raw_fd()
}

/// The socket as the host names it, for the reading of each datagram's destination.
#[cfg(windows)]
fn raw_socket(socket: &Socket) -> wz_dgram_dest::RawSocket {
    use std::os::windows::io::AsRawSocket;
    // A `SOCKET` is the handle's own value.
    socket.as_raw_socket() as wz_dgram_dest::RawSocket
}

/// Make a socket that only sends to `group` on `port`: an ephemeral local port (or `#bind=`), the
/// egress interface pinned when `#iface=` names one, and the hop limit and the loopback policy
/// applied. No membership: a sender needs no group, so a `#join=` it would never use does not
/// refuse it either.
///
/// `link` says the socket is the send half of a multicast LINK. Only a link leaves by the
/// interface of the address it binds, as the `ucast_sock` of upstream's link does, in both
/// families and whether that address was filled or named by `#bind=` (`Plan::pin_link_egress`);
/// the scouting senders that share this constructor are not links and keep `#iface=` or the
/// kernel's choice.
///
/// On a Unix host `IP_MULTICAST_LOOP` is a property of the SENDING socket, and Winsock's is the
/// receiving socket's, so the policy is set here and on the joined socket; `OsDefault` sets nothing
/// on either. A Windows host cannot keep what this node sends from the members on its host, so it
/// refuses `Off` (`Plan::loop_back`).
pub fn bind_sender(
    group: IpAddr,
    port: u16,
    cfg: &SocketConfig<'_>,
    link: bool,
) -> io::Result<Bound> {
    let plan = Plan::resolve(group, cfg, JoinsRead::No)?;
    if link {
        plan.require_chosen_interface(cfg)?;
    }
    let plan = if link {
        plan.with_link_default_iface(
            crate::link_interfaces::unicast_addresses_of_multicast_interfaces(),
        )
    } else {
        plan
    };
    // R2791 — `#bind=`. This is the socket upstream binds to it, and the fallback is the wildcard
    // this line used to pass unconditionally. Resolved before the socket exists, so a bad value
    // leaves nothing behind.
    let local = plan.egress_local_addr(cfg.bind, cfg.iface, port)?;
    // A link's sender is one member's one source: bound to the address its datagrams leave from,
    // never the wildcard while the kernel names one, so its own datagrams are told apart on the
    // receive.
    let local = if link && local.ip().is_unspecified() {
        plan.learned_source(local, port).unwrap_or(local)
    } else {
        local
    };
    let raw = Socket::new(plan.domain(), Type::DGRAM, Some(Protocol::UDP))?;
    raw.set_nonblocking(true)?;
    if link {
        plan.pin_link_egress(&raw, local)?;
    } else {
        plan.pin_egress(&raw)?;
    }
    raw.bind(&local.into())?;
    plan.loop_back(&raw, cfg.loopback)?;
    // R311y832 — this is the SEND-only half, so the hop limit belongs here most directly; it is
    // zenoh's `ucast_sock`, the socket `multicast.rs:363` sets the TTL on.
    if let Some(ttl) = cfg.ttl {
        plan.set_hop_limit(&raw, ttl)?;
    }
    Ok(Bound {
        socket: raw,
        peer: plan.peer(port),
        #[cfg(any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            windows
        ))]
        told: None,
    })
}

/// Mark what `socket` sends with the traffic class `dscp` (`#dscp=`), in the option of `group`'s
/// family: `IP_TOS` or `IPV6_TCLASS`, given the value as written and not shifted into the DSCP
/// bits, as upstream writes it. For a runtime whose socket is the one built here: the tokio
/// runtime marks its own socket type after adoption, a cooperative host marks this one. A
/// platform that has no such option warns and sends unmarked, as upstream does there.
pub fn mark_traffic_class(socket: &Socket, group: &SocketAddr, dscp: u32) -> io::Result<()> {
    match group {
        SocketAddr::V4(_) => mark_v4(socket, dscp),
        SocketAddr::V6(_) => mark_v6(socket, dscp),
    }
}

/// `IP_TOS`, on the platforms whose sockets have it.
#[cfg(not(any(
    target_os = "fuchsia",
    target_os = "redox",
    target_os = "solaris",
    target_os = "illumos",
    target_os = "haiku",
    target_os = "wasi",
)))]
fn mark_v4(socket: &Socket, dscp: u32) -> io::Result<()> {
    socket.set_tos_v4(dscp)
}

/// The warning upstream gives where a socket has no `IP_TOS`.
#[cfg(any(
    target_os = "fuchsia",
    target_os = "redox",
    target_os = "solaris",
    target_os = "illumos",
    target_os = "haiku",
    target_os = "wasi",
))]
fn mark_v4(_socket: &Socket, _dscp: u32) -> io::Result<()> {
    log::warn!(
        "IPv4 DSCP is unsupported on platform {}",
        std::env::consts::OS
    );
    Ok(())
}

/// `IPV6_TCLASS`, on the platforms whose sockets have it.
#[cfg(any(
    target_os = "android",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "fuchsia",
    target_os = "linux",
    target_os = "macos",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "cygwin",
))]
fn mark_v6(socket: &Socket, dscp: u32) -> io::Result<()> {
    socket.set_tclass_v6(dscp)
}

/// The warning upstream gives where a socket has no `IPV6_TCLASS`.
#[cfg(not(any(
    target_os = "android",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "fuchsia",
    target_os = "linux",
    target_os = "macos",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "cygwin",
)))]
fn mark_v6(_socket: &Socket, _dscp: u32) -> io::Result<()> {
    log::warn!(
        "IPv6 DSCP is unsupported on platform {}",
        std::env::consts::OS
    );
    Ok(())
}

/// Wait up to `timeout_us` microseconds for `socket` to take another datagram: `true` once the
/// platform says it is writable, or reports an error on it, which the send that follows meets;
/// `false` when the time is up first, or when the wait itself failed. The sockets built here do
/// not block, so a send that found one full asks this when to offer the datagram again; the
/// tokio runtime's sockets wait in their own send.
#[cfg(unix)]
pub fn wait_writable(socket: &std::net::UdpSocket, timeout_us: u64) -> bool {
    use std::os::fd::AsRawFd;
    let timeout_ms = libc::c_int::try_from(timeout_us.div_ceil(1_000)).unwrap_or(libc::c_int::MAX);
    let mut pfd = libc::pollfd {
        fd: socket.as_raw_fd(),
        events: libc::POLLOUT,
        revents: 0,
    };
    loop {
        // SAFETY: one live `pollfd`, for a descriptor `socket` keeps open for the call; the
        // timeout bounds the wait.
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return ready > 0 && pfd.revents != 0;
    }
}

/// See the unix form of this function: `WSAPoll` for `POLLWRNORM`.
#[cfg(windows)]
pub fn wait_writable(socket: &std::net::UdpSocket, timeout_us: u64) -> bool {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock as ws;
    let timeout_ms = i32::try_from(timeout_us.div_ceil(1_000)).unwrap_or(i32::MAX);
    let mut fd = ws::WSAPOLLFD {
        fd: socket.as_raw_socket() as ws::SOCKET,
        events: ws::POLLWRNORM,
        revents: 0,
    };
    // SAFETY: one live `WSAPOLLFD`, for a socket `socket` keeps open for the call; the timeout
    // bounds the wait.
    let ready = unsafe { ws::WSAPoll(&mut fd, 1, timeout_ms) };
    ready > 0 && fd.revents != 0
}

/// See the unix form of this function: a platform with no wait to ask has room at once, and the
/// send that follows says whether it had.
#[cfg(not(any(unix, windows)))]
pub fn wait_writable(socket: &std::net::UdpSocket, timeout_us: u64) -> bool {
    let _ = (socket, timeout_us);
    true
}

/// The platform's handle for `socket` as a wait over several sockets names it ([`wait_readable`]):
/// its descriptor. `None` where the platform has no wait to name it to.
#[cfg(unix)]
pub fn raw_handle(socket: &std::net::UdpSocket) -> Option<usize> {
    use std::os::fd::AsRawFd;
    usize::try_from(socket.as_raw_fd()).ok()
}

/// See the unix form of this function: the `SOCKET`.
#[cfg(windows)]
pub fn raw_handle(socket: &std::net::UdpSocket) -> Option<usize> {
    use std::os::windows::io::AsRawSocket;
    usize::try_from(socket.as_raw_socket()).ok()
}

/// See the unix form of this function: a platform with no wait has no handle to give.
#[cfg(not(any(unix, windows)))]
pub fn raw_handle(socket: &std::net::UdpSocket) -> Option<usize> {
    let _ = socket;
    None
}

/// Wait up to `timeout_ms` milliseconds for any of the sockets `handles` names ([`raw_handle`]) to
/// have a datagram to read, returning at once when one has. A wait that fails, or that a signal
/// cuts short, returns early: the read that follows finds what there is. The caller keeps each
/// socket open for the call.
#[cfg(unix)]
pub fn wait_readable(handles: &[usize], timeout_ms: u32) {
    let mut fds: Vec<libc::pollfd> = handles
        .iter()
        .filter_map(|handle| libc::c_int::try_from(*handle).ok())
        .map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let timeout = libc::c_int::try_from(timeout_ms).unwrap_or(libc::c_int::MAX);
    // SAFETY: `fds` is live for the call and its length is the count passed; every descriptor is
    // one the caller holds open for the call, and the timeout bounds the wait.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
}

/// See the unix form of this function: `WSAPoll` for `POLLRDNORM`.
#[cfg(windows)]
pub fn wait_readable(handles: &[usize], timeout_ms: u32) {
    use windows_sys::Win32::Networking::WinSock as ws;
    let mut fds: Vec<ws::WSAPOLLFD> = handles
        .iter()
        .map(|handle| ws::WSAPOLLFD {
            fd: *handle,
            events: ws::POLLRDNORM,
            revents: 0,
        })
        .collect();
    let timeout = i32::try_from(timeout_ms).unwrap_or(i32::MAX);
    // SAFETY: `fds` is live for the call and its length is the count passed; every socket is one
    // the caller holds open for the call, and the timeout bounds the wait.
    unsafe { ws::WSAPoll(fds.as_mut_ptr(), fds.len() as u32, timeout) };
}

/// See the unix form of this function: a platform with no wait returns at once, and the read that
/// follows finds what there is.
#[cfg(not(any(unix, windows)))]
pub fn wait_readable(handles: &[usize], timeout_ms: u32) {
    let _ = (handles, timeout_ms);
}

#[cfg(test)]
mod tests;
