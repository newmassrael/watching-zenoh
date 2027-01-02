// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group's sockets as a node on a host opens them, without `std`: the joined socket
//! that reads the group, the socket a member sends from, and the policy both are made by.
//!
//! A multicast socket is made of policy as well as of calls: which interface an `#iface=` names,
//! what a link that names none joins and sends on, whether a refused membership ends the open,
//! which loopback a group gets, what the hop limit is, which address the sender binds. The rules
//! are the tokio runtime's (its host crate, `wz-host-net`, makes the same two sockets over
//! `socket2` for the AP engine), written here over the host's own sockets ([`MulticastSocket`]), so
//! that a host library without `std` opens a group as the one with it does. A link's two sockets,
//! the joined one that receives the group and the one its member sends from, are laid from one plan
//! that reads the host's interfaces once ([`lay_link`]), in every build of a POSIX host: the plan
//! holds no heap, so the fixed-memory node opens its group by it as the heap profile does, and
//! the plan's `#join=` groups are the locator's own row, read where it lies. The heap profile's
//! `bind_link` lays them and makes them non-blocking; a scouting window's are
//! `bind_scout_asker`'s and `bind_scout_group`'s. Each is bound and handed over with the group
//! address its datagrams are written to.
//!
//! `HostGroupTransport` is the two as the transport of a session's group face in the heap
//! profile, which the shared group drive loop runs on: a datagram is taken when one is queued and
//! never waited for, since the wait is the engine's, which steps its groups at their tick.

#[cfg(feature = "host-multicast")]
use alloc::vec::Vec;
#[cfg(feature = "host-multicast")]
use core::ffi::c_int;
use core::fmt;
#[cfg(feature = "host-multicast")]
use core::marker::PhantomData;
#[cfg(feature = "host-multicast")]
use core::mem::ManuallyDrop;
use core::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};
#[cfg(feature = "host-multicast")]
use core::sync::atomic::{AtomicBool, Ordering};

use wz_runtime_coop::group_transport::GroupInterface;
#[cfg(feature = "host-multicast")]
use wz_runtime_coop::group_transport::{GroupRx, GroupSend, GroupTransport, ReadyRead, RxBytes};
use wz_runtime_coop::udp_link::unspecified_like;
#[cfg(feature = "host-multicast")]
use wz_runtime_coop::udp_link::{Destination, Received};
#[cfg(feature = "interface-by-address")]
use wz_session_core::address_text::read_ip_addr;
#[cfg(feature = "host-multicast")]
use wz_session_core::byte_cells::ByteBuf;
#[cfg(feature = "multicast-locator-keys")]
use wz_session_core::group_locator::SendKeys;
#[cfg(all(feature = "host-multicast", feature = "stream-socket-buffers"))]
use wz_session_core::group_locator::LEAST_STATED_RECEIVE_BYTES;
#[cfg(feature = "host-multicast")]
use wz_session_core::group_locator::{sent_by_own, UdpGroup};
#[cfg(feature = "stream-socket-buffers")]
use wz_session_core::locator_grammar::StreamBuffers;
use wz_session_core::text_out::AddrText;

#[cfg(feature = "host-multicast")]
use crate::group::Arrival;
#[cfg(feature = "group-rx-burst")]
use crate::group::GROUP_RX_SLOTS;
use crate::group::{CallFailure, CallText, Hears, MulticastSocket};
#[cfg(feature = "host-multicast")]
use crate::interfaces::notices::Notices;
use crate::interfaces::{self, IfaceResolveError, Kept, MulticastInterface};
wz_runtime_coop::with_heap_link_seams! {
#[cfg(feature = "host-multicast")]
use crate::interfaces::{LaidOn, Standing};
#[cfg(feature = "host-multicast")]
use wz_runtime_coop::group_transport::{InterfaceLook, LookedAt};
#[cfg(all(feature = "host-multicast", any(target_os = "linux", target_os = "android")))]
use wz_runtime_coop::kept::{self, Block};
#[cfg(all(feature = "host-multicast", any(target_os = "linux", target_os = "android")))]
use wz_session_core::group_locator::GROUP_JOIN_CAPACITY;
}

/// Whether a same-host member of a group observes what a socket sends, as the
/// `multicast-loopback` policy states it. `OsDefault` sets nothing, which is what upstream does,
/// and is the one value of a build without `multicast-loopback`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Loopback {
    /// Leave the system's setting alone.
    #[default]
    OsDefault,
    /// Set the loopback on.
    #[cfg(feature = "multicast-loopback")]
    On,
    /// Set the loopback off.
    #[cfg(feature = "multicast-loopback")]
    Off,
}

/// The multicast keys a UDP locator's `#` span carries, and the two link policies, as one value.
/// `Default` is a locator that states none: no interface pin, no extra groups, the system's hop
/// limit and loopback, an unpinned link allowed, what it sends unmarked.
#[derive(Debug, Default, Clone, Copy)]
pub struct SocketConfig<'a> {
    /// `#iface=<name>`, or an address with `interface-by-address`: the interface the membership
    /// is installed on and egress leaves by.
    pub iface: Option<&'a str>,
    /// What the locator states of the SENDING socket. Read in a build with
    /// `multicast-locator-keys` alone, as zenoh-pico's link reads no such key.
    #[cfg(feature = "multicast-locator-keys")]
    pub sends: SendKeys,
    /// `#join=<group>` groups, joined beside the locator's own group, each of its family.
    pub extra_joins: &'a [IpAddr],
    /// `#so_rcvbuf=` and `#so_sndbuf=`: the receive buffer of the joined socket and the send buffer of
    /// the one the member sends from, in a build that sizes a link's sockets.
    #[cfg(feature = "stream-socket-buffers")]
    pub buffers: StreamBuffers,
    /// The `multicast-loopback` policy.
    pub loopback: Loopback,
    /// The `multicast-link-requires-iface` policy: a multicast LINK whose locator resolved to no
    /// interface is refused. A scouting socket is not a link and does not read it.
    pub link_requires_iface: bool,
    /// The word of `#iface=` that names a rule rather than an interface, and the rule; none in a
    /// build without `interface-rule`, where every word is a name.
    pub iface_rule: IfaceRule<'a>,
}

#[cfg(feature = "host-multicast")]
impl<'a> SocketConfig<'a> {
    /// What a group's endpoint states of its sockets, under `loopback` and the policy that a link
    /// names its interface.
    pub fn of_group(group: &'a UdpGroup, link_requires_iface: bool, loopback: Loopback) -> Self {
        Self {
            iface: group.iface(),
            #[cfg(feature = "multicast-locator-keys")]
            sends: group.sends(),
            extra_joins: group.joins(),
            #[cfg(feature = "stream-socket-buffers")]
            buffers: group.buffers(),
            loopback,
            link_requires_iface,
            // No door hands a host group a rule yet, so every word of `#iface=` is a name.
            iface_rule: IfaceRule::NONE,
        }
    }
}

/// One step of an interface rule (`IfaceRule`): the first step that finds an interface on the
/// host is the rule's answer, and a step that finds none hands over to the next.
#[cfg(feature = "interface-rule")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleStep {
    /// The interface an unpinned link takes (`interfaces::link_interface`): the first that can
    /// carry multicast, by an address of the group's family that is not a loopback's.
    Routable,
    /// The interface that holds the loopback address of the group's family.
    Loopback,
    /// The system's choice, by the family's wildcard, which every host has: the link joins and
    /// sends as one that pins nothing, and the host is not asked for an interface in its place.
    System,
}

/// A word `#iface=` may hold that names a rule of `RuleStep`s instead of an interface, as a
/// [`SocketConfig`] carries it. The word and the steps are the deployment's, handed in from
/// outside; with none, every word is the name of an interface, which is zenoh-pico's reading of
/// `iface` (`iface_selector`). A build without `interface-rule` holds no rule and no byte.
#[derive(Debug, Default, Clone, Copy)]
pub struct IfaceRule<'a> {
    #[cfg(feature = "interface-rule")]
    rule: Option<(&'a str, &'a [RuleStep])>,
    #[cfg(not(feature = "interface-rule"))]
    none: core::marker::PhantomData<&'a ()>,
}

impl IfaceRule<'_> {
    /// No rule: every word of `#iface=` is the name of an interface.
    pub const NONE: Self = Self {
        #[cfg(feature = "interface-rule")]
        rule: None,
        #[cfg(not(feature = "interface-rule"))]
        none: core::marker::PhantomData,
    };
}

#[cfg(feature = "interface-rule")]
impl<'a> IfaceRule<'a> {
    /// The rule `steps`, named by `#iface=<word>`. A rule of no step finds no interface.
    pub const fn new(word: &'a str, steps: &'a [RuleStep]) -> Self {
        Self {
            rule: Some((word, steps)),
        }
    }

    /// The steps `iface` names, where it is this rule's word.
    fn steps_named(&self, iface: &str) -> Option<&'a [RuleStep]> {
        self.rule
            .filter(|(word, _)| *word == iface)
            .map(|(_, steps)| steps)
    }
}

/// The interface `steps` find for a group of the family `v6` names, asked in order of `routable`
/// (a [`RuleStep::Routable`]) and `holders` (the interfaces that hold an address, for a
/// [`RuleStep::Loopback`]), each only when its step is reached: a step whose question cannot be
/// answered on this host finds nothing, and the next is asked. The system's choice is the family's
/// wildcard, of no index, which the plan joins and sends by as by no interface.
#[cfg(feature = "interface-rule")]
fn chosen_by_rule(
    steps: &[RuleStep],
    v6: bool,
    routable: impl Fn(bool) -> Result<Option<MulticastInterface>, IfaceResolveError>,
    holders: impl Fn(IpAddr, &mut [u32]) -> Result<Kept, IfaceResolveError>,
) -> Result<MulticastInterface, PlanError> {
    for step in steps {
        let found = match step {
            RuleStep::Routable => routable(v6).ok().flatten(),
            RuleStep::Loopback => {
                let address = if v6 {
                    IpAddr::V6(Ipv6Addr::LOCALHOST)
                } else {
                    IpAddr::V4(core::net::Ipv4Addr::LOCALHOST)
                };
                let mut first = [0u32];
                holders(address, &mut first)
                    .ok()
                    .and_then(|kept| first_kept(&first, kept))
                    .map(|index| MulticastInterface { index, address })
            }
            RuleStep::System => Some(MulticastInterface {
                index: 0,
                address: if v6 {
                    IpAddr::V6(Ipv6Addr::UNSPECIFIED)
                } else {
                    IpAddr::V4(core::net::Ipv4Addr::UNSPECIFIED)
                },
            }),
        };
        if let Some(found) = found {
            return Ok(found);
        }
    }
    Err(PlanError::RuleFoundNone)
}

/// Why a locator's keys make no socket, found before any socket exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    /// `#iface=` is an address of the other family than the group's.
    IfaceFamily,
    /// `#iface=` names an interface that is absent, down or without a carrier.
    Iface(IfaceResolveError),
    /// `#iface=` names an interface that holds no address of the group's family. Upstream falls
    /// back on another interface there; a config that named one interface is not given another.
    IfaceHoldsNoAddress,
    /// `#iface=` is an IPv6 address that this many interfaces hold, where exactly one names an
    /// interface.
    IfaceHolders(usize),
    /// A `#join=` group is of the other family than the locator group's.
    Join,
    /// A `#join=` names a group the link hears already, which no host joins twice.
    JoinedTwice,
    /// The `#join=` groups are more than the link's holder reads a socket of each
    /// ([`lay_link`] reads none), on a host that hears each group on a socket of its own.
    JoinsUnread,
    /// `#bind=` is an address of the other family than the group's.
    Bind,
    /// `#ttl=` is above the largest hop limit a datagram can carry.
    Ttl(u32),
    /// The `multicast-link-requires-iface` policy refuses a link whose locator chose no interface.
    NoInterfaceChosen,
    /// `#so_rcvbuf=` or `#so_sndbuf=` is stated, and the stack sizes no socket.
    #[cfg(feature = "stream-socket-buffers")]
    UnsizedStack,
    /// `#so_rcvbuf=` states fewer bytes than [`LEAST_STATED_RECEIVE_BYTES`].
    #[cfg(all(feature = "host-multicast", feature = "stream-socket-buffers"))]
    ReceiveBufferSmall(u32),
    /// No step of the rule `#iface=` names found an interface on this host.
    #[cfg(feature = "interface-rule")]
    RuleFoundNone,
    /// No interface holds the IPv6 address a link sends from, so it has no interface to leave by.
    NoHolder(Ipv6Addr),
    /// The interface of the IPv6 address a link sends from could not be resolved.
    Holder(Ipv6Addr, IfaceResolveError),
}

impl PlanError {
    /// Whether the locator is refused so whatever the host becomes: by what its keys state alone,
    /// where the other refusals are of an interface or an address, which may come.
    pub const fn lasts(&self) -> bool {
        #[cfg(feature = "stream-socket-buffers")]
        if matches!(self, Self::UnsizedStack) {
            return true;
        }
        #[cfg(all(feature = "host-multicast", feature = "stream-socket-buffers"))]
        if matches!(self, Self::ReceiveBufferSmall(_)) {
            return true;
        }
        matches!(
            self,
            Self::IfaceFamily
                | Self::Join
                | Self::JoinedTwice
                | Self::JoinsUnread
                | Self::Bind
                | Self::Ttl(_)
                | Self::NoInterfaceChosen
        )
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IfaceFamily => f.write_str(
                "#iface= is an address of the other family than the group's (the protocols must \
                 match)",
            ),
            Self::Iface(e) => write!(f, "the interface #iface= names is {e}"),
            Self::IfaceHoldsNoAddress => f.write_str(
                "the interface #iface= names holds no address of the group's family, and no other \
                 interface is pinned in its place",
            ),
            Self::IfaceHolders(0) => {
                f.write_str("#iface= is an address no local interface holds")
            }
            Self::IfaceHolders(n) => write!(
                f,
                "#iface= is an address {n} interfaces hold, so it names none; give the interface's \
                 name instead"
            ),
            Self::Join => f.write_str("a #join= value is not a group of the locator's family"),
            Self::JoinedTwice => f.write_str("a #join= group is one the link hears already"),
            Self::JoinsUnread => {
                f.write_str("the link's holder reads no socket for each of its #join= groups")
            }
            Self::Bind => f.write_str("#bind= is not a literal address of the group's family"),
            Self::Ttl(ttl) => write!(f, "#ttl={ttl} is above the largest hop limit, 255"),
            Self::NoInterfaceChosen => f.write_str(
                "a multicast link needs an interface its locator chose (#iface=), and this one has \
                 none, so the multicast-link-requires-iface policy refuses it",
            ),
            #[cfg(feature = "stream-socket-buffers")]
            Self::UnsizedStack => {
                f.write_str("#so_rcvbuf= or #so_sndbuf= is stated and the stack sizes no socket")
            }
            #[cfg(all(feature = "host-multicast", feature = "stream-socket-buffers"))]
            Self::ReceiveBufferSmall(bytes) => write!(
                f,
                "#so_rcvbuf={bytes} is under {LEAST_STATED_RECEIVE_BYTES}, the least that holds \
                 what a group's members send while a reader comes late"
            ),
            #[cfg(feature = "interface-rule")]
            Self::RuleFoundNone => f.write_str(
                "#iface= names an interface rule, and no step of it found an interface on this \
                 host",
            ),
            Self::NoHolder(address) => write!(
                f,
                "no interface holds {}: a multicast link sends from an address of the \
                 interface it leaves by",
                AddrText(IpAddr::V6(*address))
            ),
            Self::Holder(address, e) => write!(
                f,
                "the interface of {} could not be resolved: {e}",
                AddrText(IpAddr::V6(*address))
            ),
        }
    }
}

/// Why a group's socket was not made: its locator's keys, or a call of the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticastError<E> {
    /// The locator's keys make no socket.
    Plan(PlanError),
    /// A call of the socket failed.
    Socket(E),
    /// The heap had no room for the sockets of the `#join=` groups.
    NoMemory,
}

impl<E> From<PlanError> for MulticastError<E> {
    fn from(refused: PlanError) -> Self {
        Self::Plan(refused)
    }
}

impl<E: CallFailure> fmt::Display for MulticastError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(refused) => fmt::Display::fmt(refused, f),
            Self::Socket(e) => write!(f, "a call of its socket failed: {}", CallText(*e)),
            Self::NoMemory => f.write_str("no memory for the sockets of its #join= groups"),
        }
    }
}

/// A group and its locator's keys, resolved for the group's family before any socket exists: an
/// IPv4 interface is named by one of its addresses and an IPv6 one by its index, and a `#join=`
/// group is of the locator group's family.
///
/// Where the IPv6 arm differs from upstream, as the tokio runtime's does: a stated hop limit is
/// applied (upstream warns that it cannot), and the membership is installed on the pinned
/// interface (upstream joins an IPv6 group on interface 0 whatever `iface` names), so `#iface=`
/// means the same thing for either family. A link's is laid once before either of its sockets exists
/// (`Plan::link_into`), so the host's interfaces are read for it once and every refusal a key can
/// give comes before a membership; a scouting window's sockets are made by a plan of no key or of
/// one address. Each socket's one body reads the part it needs: the joined socket the interface and
/// the groups ([`joined_on`]), the send socket the address and the egress ([`sent_from`]).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan<'a> {
    group: IpAddr,
    /// The interface the keys or the host chose, named by an address of the group's family; none
    /// leaves the system's.
    iface: Option<MulticastInterface>,
    /// The `#join=` groups, of the group's family. They stay in the row the locator holds them in,
    /// so the plan copies none of them.
    joins: &'a [IpAddr],
    /// The address the send socket binds.
    local: SocketAddr,
    /// The interface the send socket leaves by; none leaves it to the system's routing.
    egress: Option<GroupInterface>,
}

/// How a socket's call names `interface`: an IPv4 one by its address, an IPv6 one by its index.
fn called(interface: MulticastInterface) -> GroupInterface {
    match interface.address {
        IpAddr::V4(address) => GroupInterface::V4(address),
        IpAddr::V6(_) => GroupInterface::Index(interface.index),
    }
}

/// The first answer a question kept in `held`, the buffer it was handed.
fn first_kept<T: Copy>(held: &[T], kept: Kept) -> Option<T> {
    held.get(..kept.len)?.first().copied()
}

/// How many holders of an `#iface=` address are read before the refusal says how many there are:
/// one names the interface, and past that the count is told up to this many.
#[cfg(feature = "interface-by-address")]
const HOLDERS_TOLD: usize = 8;

/// The interface that holds `address`, for a group of the family `v6` names: an IPv4 one is named
/// by the address itself, an IPv6 one by the index of the one interface that holds it, refused
/// when none or several do. An address of the other family is refused before anything is looked up.
#[cfg(feature = "interface-by-address")]
fn held_by_one(address: IpAddr, v6: bool) -> Result<MulticastInterface, PlanError> {
    if address.is_ipv6() != v6 {
        return Err(PlanError::IfaceFamily);
    }
    let mut holders = [0u32; HOLDERS_TOLD];
    if v6 {
        let kept = interfaces::interface_indices_of_address(address, &mut holders)
            .map_err(PlanError::Iface)?;
        if kept.len != 1 || kept.more {
            return Err(PlanError::IfaceHolders(kept.len));
        }
    }
    let [index, ..] = holders;
    Ok(MulticastInterface { index, address })
}

/// The interface an `#iface=` names for a group of the family `v6` names: its first address of
/// the family, once the interface is shown to be there, up and running, with its index for an IPv6
/// group, whose join and egress take it. With `interface-by-address` an address of the group's
/// family is the interface that holds it ([`held_by_one`]), as zenoh reads one; without, it is a
/// name no interface has, as zenoh-pico compares `iface` with the interfaces' names alone
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `if (_z_str_eq(tmp->ifa_name, iface) == true) {`).
fn iface_selector(iface: &str, v6: bool) -> Result<MulticastInterface, PlanError> {
    #[cfg(feature = "interface-by-address")]
    if let Some(address) = read_ip_addr(iface.as_bytes()) {
        return held_by_one(address, v6);
    }
    match interfaces::interface_named(iface, v6).map_err(PlanError::Iface)? {
        Some(interface) if interface.pins(v6) => Ok(interface),
        Some(_) => Err(PlanError::Iface(IfaceResolveError::NotFound)),
        None => Err(PlanError::IfaceHoldsNoAddress),
    }
}

/// The interface `iface` names a scouting window asks a group of the family `v6` names by, as an
/// `#iface=` names a link's; with `interface-by-address` the unspecified address is the system's
/// choice, as zenoh asks by one its config states. Why not, where it names no interface of the host
/// that holds an address of the family.
#[cfg(feature = "host-multicast")]
pub fn named_interface(iface: &str, v6: bool) -> Result<MulticastInterface, PlanError> {
    #[cfg(feature = "interface-by-address")]
    if let Some(address) = read_ip_addr(iface.as_bytes()) {
        if address.is_unspecified() && address.is_ipv6() == v6 {
            return Ok(MulticastInterface { index: 0, address });
        }
    }
    iface_selector(iface, v6)
}

/// The hop limit `#ttl=` states, refused above what a datagram's header can carry.
#[cfg(feature = "multicast-locator-keys")]
fn hop_limit(cfg: &SocketConfig<'_>) -> Result<Option<u8>, PlanError> {
    cfg.sends
        .ttl
        .map(|ttl| u8::try_from(ttl).map_err(|_| PlanError::Ttl(ttl)))
        .transpose()
}

/// Whether an IPv6 group is of a scope no wider than a link's own (RFC 4291, section 2.7), which
/// is of one interface.
fn of_one_link(group: Ipv6Addr) -> bool {
    group.octets()[1] & 0xf <= 2
}

impl<'a> Plan<'a> {
    /// Resolve `#iface=` and `#join=` against the group's family, the interface first. An
    /// `#iface=` this host cannot resolve leaves the socket on the system's interface, as a
    /// locator with no key is, with a warning. Every `#join=` group is shown to be of the family
    /// before any membership is installed: a receiver joined to some of what it was told looks
    /// configured and is not.
    ///
    /// Read into the plan where its caller holds it, an unpinned plan of the group
    /// ([`Self::unpinned`]): a plan returned by value was a copy at each step of the open.
    fn resolve_into(&mut self, cfg: &SocketConfig<'a>) -> Result<(), PlanError> {
        let v6 = self.group.is_ipv6();
        #[cfg(feature = "interface-rule")]
        if let Some(steps) = cfg
            .iface
            .and_then(|iface| cfg.iface_rule.steps_named(iface))
        {
            let chosen = chosen_by_rule(
                steps,
                v6,
                interfaces::link_interface,
                interfaces::interface_indices_of_address,
            )?;
            if cfg.extra_joins.iter().any(|join| join.is_ipv6() != v6) {
                return Err(PlanError::Join);
            }
            self.iface = Some(chosen);
            self.joins = cfg.extra_joins;
            return Ok(());
        }
        let iface = match cfg.iface.map(|iface| (iface, iface_selector(iface, v6))) {
            None => None,
            Some((iface, Err(PlanError::Iface(IfaceResolveError::Undetermined)))) => {
                wz_session_core::diag_warn!(
                    "locator #iface={iface} ignored for multicast \
                     (interface resolution unavailable on this platform)"
                );
                None
            }
            Some((_, selected)) => Some(selected?),
        };
        if cfg.extra_joins.iter().any(|join| join.is_ipv6() != v6) {
            return Err(PlanError::Join);
        }
        self.iface = iface;
        self.joins = cfg.extra_joins;
        Ok(())
    }

    /// [`Self::resolve_into`] of an unpinned plan of `group`, as a value.
    #[cfg(all(test, unix, feature = "host-multicast"))]
    fn resolve(group: IpAddr, cfg: &SocketConfig<'a>) -> Result<Self, PlanError> {
        let mut plan = Self::unpinned(group);
        plan.resolve_into(cfg)?;
        Ok(plan)
    }

    /// A plan of `group` that pins no interface, joins no other group and sends from the family's
    /// wildcard by the system's routing: what a scouting window reads the group by, and a node that
    /// answers Scouts, which no locator's keys shape, and what a link's keys are read onto.
    fn unpinned(group: IpAddr) -> Self {
        Self {
            group,
            iface: None,
            joins: &[],
            local: SocketAddr::new(unspecified_like(group), 0),
            egress: None,
        }
    }

    /// The plan of a socket that hears the Scouts of `group` on `named`, or on the system's choice.
    /// A socket bound to an IPv6 group of a link's own scope needs the zone of an interface, so
    /// with none named it takes the one an unpinned link sends on.
    #[cfg(feature = "host-multicast")]
    fn scouting(group: IpAddr, named: Option<MulticastInterface>) -> Self {
        let iface = match group {
            IpAddr::V6(own)
                if cfg!(unix) && of_one_link(own) && named.is_none_or(|on| on.index == 0) =>
            {
                interfaces::link_interface(true).ok().flatten()
            }
            _ => named,
        };
        Self {
            iface,
            ..Self::unpinned(group)
        }
    }

    /// The `multicast-link-requires-iface` rule for a link, read on the plan [`Self::resolve`]
    /// made and before the link takes the host's interface, since the default is the choice
    /// nobody made; before any socket, so a refusal leaves no membership behind.
    fn require_chosen_interface(&self, cfg: &SocketConfig<'_>) -> Result<(), PlanError> {
        if cfg.link_requires_iface && self.iface.is_none() {
            return Err(PlanError::NoInterfaceChosen);
        }
        Ok(())
    }

    /// The wildcard address of the group's family on `port`.
    fn wildcard(&self, port: u16) -> SocketAddr {
        SocketAddr::new(unspecified_like(self.group), port)
    }

    /// What a joined socket of a link binds: on Linux and Android its group, so a datagram sent to an
    /// address of this host reaches the socket that listens there and never the link, each group of a
    /// link of several having a socket of its own ([`Self::joins_apart`]); and the family's wildcard
    /// elsewhere, where one socket hears them all, as zenoh's link binds to read from each
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `from multiple multicast groups.`). So is a
    /// link heard on the wildcard where the plan knows no zone for a group that needs one.
    fn link_bind_addr(&self, port: u16) -> SocketAddr {
        if self.binds_each_group() {
            self.group_in_its_zone(port)
        } else {
            self.wildcard(port)
        }
    }

    /// Whether a socket can be bound to each group of the link, on a host that then hands it that
    /// group's datagrams alone. An address that is no group is left to the join, which says so.
    fn binds_each_group(&self) -> bool {
        let is_zoned = self.iface.is_some_and(|on| on.index != 0);
        cfg!(any(target_os = "linux", target_os = "android"))
            && core::iter::once(&self.group)
                .chain(self.joins)
                .all(|group| match group {
                    IpAddr::V6(own) if of_one_link(*own) => is_zoned,
                    group => group.is_multicast(),
                })
    }

    /// Take the `#join=` groups from the plan, each to be heard on a socket of its own, the plan
    /// being of the link's group alone from here on; none, the plan left as it is, where one socket
    /// hears them all. Refused are more than `most`, which no one would read, and a group the link
    /// hears already: one socket is refused its second membership, and two would each be handed
    /// every datagram of it.
    fn joins_apart(&mut self, most: usize) -> Result<&'a [IpAddr], PlanError> {
        if self.joins.is_empty() || !self.binds_each_group() {
            return Ok(&[]);
        }
        let apart = core::mem::take(&mut self.joins);
        if apart.len() > most {
            return Err(PlanError::JoinsUnread);
        }
        for (at, group) in apart.iter().enumerate() {
            if *group == self.group || apart.iter().take(at).any(|before| before == group) {
                return Err(PlanError::JoinedTwice);
            }
        }
        Ok(apart)
    }

    /// The group as a socket binds it: an IPv6 one of a link's own scope in the zone of the plan's
    /// interface, by which alone such a group names one, and in none where the plan has no
    /// interface, which the host refuses to bind.
    fn group_in_its_zone(&self, port: u16) -> SocketAddr {
        let mut at = self.peer(port);
        if let SocketAddr::V6(group) = &mut at {
            if of_one_link(*group.ip()) {
                group.set_scope_id(self.iface.map_or(0, |on| on.index));
            }
        }
        at
    }

    /// Where a datagram is written: the group itself.
    fn peer(&self, port: u16) -> SocketAddr {
        SocketAddr::new(self.group, port)
    }

    /// What a scouting socket binds: its group ([`Self::group_in_its_zone`]) where the platform
    /// lets a socket be bound to one, and the family's wildcard on Windows, which binds no
    /// multicast address; a socket so bound keeps its group's datagrams by their destinations
    /// ([`ScoutGroupSocket`]).
    ///
    /// Upstream's scouting socket binds the IPv4 wildcard on Windows whatever the family
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `std::net::Ipv4Addr::UNSPECIFIED.into()`), which
    /// an IPv6 group cannot be joined on; the family's own wildcard receives the group in either.
    #[cfg(feature = "host-multicast")]
    fn scout_bind_addr(&self, port: u16) -> SocketAddr {
        if cfg!(unix) {
            self.group_in_its_zone(port)
        } else {
            self.wildcard(port)
        }
    }

    /// The egress interface: the plan's, or the one the system's routing picks when it has none.
    #[cfg(feature = "host-multicast")]
    fn pin_egress<S: MulticastSocket>(&self, socket: &S) -> Result<(), S::Error> {
        match self.iface {
            Some(interface) => socket.set_multicast_interface(called(interface)),
            None => socket.send_by_routing(),
        }
    }

    /// Join the group and every `#join=` group on the one socket and the one interface: the
    /// plan's, or the system's choice when it has none. `skip_refused_v4` logs a refused IPv4
    /// membership and goes on to the next group, which is a scouting socket's rule; an IPv6 join is
    /// always strict.
    fn join_groups<S: MulticastSocket>(
        &self,
        socket: &S,
        skip_refused_v4: bool,
    ) -> Result<(), S::Error> {
        // The system's choice is the family's wildcard, of no index.
        let on = self.iface.unwrap_or(MulticastInterface {
            index: 0,
            address: unspecified_like(self.group),
        });
        for group in core::iter::once(self.group).chain(self.joins.iter().copied()) {
            match socket.join_group(group, called(on)) {
                Ok(()) => {}
                Err(e) if skip_refused_v4 && group.is_ipv4() => {
                    wz_session_core::diag_warn!(
                        "unable to join multicast group {} on interface {}: {}",
                        AddrText(group),
                        AddrText(on.address),
                        CallText(e)
                    );
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// What a link of the plan hears, its send socket's `own` address where it is made.
    fn hears(&self, own: Option<SocketAddr>) -> Hears {
        Hears {
            group: self.group,
            on: (self.iface).and_then(|on| match on.address {
                IpAddr::V4(address) if !address.is_unspecified() => Some(address),
                _ => None,
            }),
            own,
        }
    }

    /// The `multicast-loopback` policy on `socket`; `OsDefault` sets nothing.
    fn loop_back<S: MulticastSocket>(socket: &S, policy: Loopback) -> Result<(), S::Error> {
        match policy {
            Loopback::OsDefault => {
                let _ = socket;
                Ok(())
            }
            #[cfg(feature = "multicast-loopback")]
            Loopback::On => socket.set_multicast_loopback(true),
            #[cfg(feature = "multicast-loopback")]
            Loopback::Off => socket.set_multicast_loopback(false),
        }
    }
}

/// The interface index an IPv6 link's send socket bound to `local` leaves by, with `holders`
/// answering which interfaces hold an address: the scope of a link-local address, else the first
/// holder. `None` where there is no address to read one from (the wildcard) or the holders cannot
/// be named, and the caller keeps the egress it has. Apart from the table, so that each case is
/// told without a host of that shape.
fn link_egress_index_v6(
    local: SocketAddrV6,
    holders: impl FnOnce(IpAddr, &mut [u32]) -> Result<Kept, IfaceResolveError>,
) -> Result<Option<u32>, PlanError> {
    if local.scope_id() != 0 {
        return Ok(Some(local.scope_id()));
    }
    if local.ip().is_unspecified() {
        return Ok(None);
    }
    let mut first = [0u32];
    match holders(IpAddr::V6(*local.ip()), &mut first) {
        Ok(kept) => match first_kept(&first, kept) {
            Some(index) => Ok(Some(index)),
            None => Err(PlanError::NoHolder(*local.ip())),
        },
        Err(IfaceResolveError::Undetermined) => Ok(None),
        Err(e) => Err(PlanError::Holder(*local.ip(), e)),
    }
}

/// The interfaces that hold the IPv6 address a `#bind=` states. Without `interface-by-address` no
/// interface is found by an address, and the sender keeps the egress its `#iface=` gave it.
#[cfg(feature = "interface-by-address")]
use interfaces::interface_indices_of_address as holders_of;
#[cfg(not(feature = "interface-by-address"))]
fn holders_of(_: IpAddr, _: &mut [u32]) -> Result<Kept, IfaceResolveError> {
    Err(IfaceResolveError::Undetermined)
}

/// A multicast socket made here: bound, non-blocking, with its memberships and options set, and
/// the group and port its datagrams are written to.
pub struct Bound<S> {
    /// The socket.
    pub socket: S,
    /// The group and port a datagram is sent to: the group itself.
    pub peer: SocketAddr,
}

impl<'a> Plan<'a> {
    /// The plan of a link of `group` as `cfg` states it, laid on the host's interfaces now.
    #[cfg(all(test, unix, feature = "host-multicast"))]
    fn of_link(group: IpAddr, cfg: &SocketConfig<'a>) -> Result<Self, PlanError> {
        let mut plan = Self::unpinned(group);
        plan.link_into(cfg)?;
        Ok(plan)
    }

    /// Read `cfg` into this unpinned plan as a link's ([`Self::of_link`]), where its caller holds it:
    /// the hop limit of what the link sends, none for the system's.
    // Out of line, as the joining and the reading of what the link stands on are: what each asks the
    // host with lies under no socket the link is made of.
    #[inline(never)]
    fn link_into(&mut self, cfg: &SocketConfig<'a>) -> Result<Option<u8>, PlanError> {
        self.resolve_into(cfg)?;
        // A build without `multicast-locator-keys` states no hop limit and no send address, so the
        // plan is laid on the interface alone, as zenoh-pico's open binds the interface's address.
        #[cfg(feature = "multicast-locator-keys")]
        let (hops, bind) = (hop_limit(cfg)?, cfg.sends.bind);
        #[cfg(not(feature = "multicast-locator-keys"))]
        let (hops, bind) = (None, None);
        // Read on the plan the keys made, before the host's interface is taken: the default is
        // the choice nobody made.
        self.require_chosen_interface(cfg)?;
        self.lay(bind, interfaces::link_interface, holders_of)?;
        Ok(hops)
    }

    /// [`Self::lay`] of `self`, as a value.
    #[cfg(all(test, unix, feature = "host-multicast"))]
    fn laid(
        mut self,
        bind: Option<SocketAddr>,
        host: impl FnOnce(bool) -> Result<Option<MulticastInterface>, IfaceResolveError>,
        holders: impl FnOnce(IpAddr, &mut [u32]) -> Result<Kept, IfaceResolveError>,
    ) -> Result<Self, PlanError> {
        self.lay(bind, host, holders)?;
        Ok(self)
    }

    /// The plan laid as a link's: an unpinned IPv4 plan joins and sends on the interface `host`
    /// names for its family, as upstream's link joins and sends on the first unicast address of the
    /// multicast interfaces; an IPv6 plan joins on its pinned interface or the system's (upstream
    /// joins on index 0) and sends from the pinned interface's address, else from the one `host`
    /// names, scoped to the interface where it is link-local (`fe80::/10`), which the system needs
    /// to bind one at all; a link-local address of an interface the system gave no index, and no
    /// interface, leave the wildcard and the system's choice. `#bind=` of a specified address is
    /// bound as it is and the sender leaves by its interface (`holders` names an IPv6 one's); of
    /// the unspecified address it states the port alone. Each of `host` and `holders` is asked at
    /// most once, and only where the keys leave the answer open.
    fn lay(
        &mut self,
        bind: Option<SocketAddr>,
        host: impl FnOnce(bool) -> Result<Option<MulticastInterface>, IfaceResolveError>,
        holders: impl FnOnce(IpAddr, &mut [u32]) -> Result<Kept, IfaceResolveError>,
    ) -> Result<(), PlanError> {
        let v6 = self.group.is_ipv6();
        if bind.is_some_and(|bind| bind.is_ipv6() != v6) {
            return Err(PlanError::Bind);
        }
        let port = bind.map_or(0, |bind| bind.port());
        let bound = bind.filter(|bind| !bind.ip().is_unspecified());
        let from = match self.iface {
            Some(pinned) => Some(pinned),
            // Only the join of an IPv4 link is the host's to name beside a `#bind=`.
            None if v6 && bound.is_some() => None,
            None => host(v6).ok().flatten(),
        };
        if !v6 {
            self.iface = from;
        }
        self.local.set_port(port);
        match (bound, from) {
            (Some(SocketAddr::V4(local)), _) => {
                self.local = SocketAddr::V4(local);
                self.egress = Some(GroupInterface::V4(*local.ip()));
            }
            (Some(SocketAddr::V6(local)), _) => {
                self.local = SocketAddr::V6(local);
                self.egress = link_egress_index_v6(local, holders)?
                    .map(GroupInterface::Index)
                    .or(self.iface.map(called));
            }
            (
                None,
                Some(MulticastInterface {
                    address: IpAddr::V4(address),
                    ..
                }),
            ) if !address.is_unspecified() => {
                self.local = SocketAddr::from((address, port));
                self.egress = Some(GroupInterface::V4(address));
            }
            (
                None,
                Some(MulticastInterface {
                    index,
                    address: IpAddr::V6(address),
                }),
            ) => {
                let link_local = address.segments()[0] & 0xffc0 == 0xfe80;
                if !(link_local && index == 0) {
                    let scope = if link_local { index } else { 0 };
                    self.local = SocketAddr::V6(SocketAddrV6::new(address, port, 0, scope));
                    self.egress = (index != 0).then_some(GroupInterface::Index(index));
                }
            }
            // No interface, or the IPv4 wildcard: the family's wildcard on the port, by routing.
            (None, _) => {}
        }
        Ok(())
    }
}

/// A multicast LINK's two sockets, as upstream's link holds them: the joined one every member's
/// datagrams are read on, the one this member sends from, and the group and port it writes to.
pub struct LinkSockets<S> {
    /// The socket joined to the group on its port, bound to it on a host that lets a socket be
    /// (`Plan::link_bind_addr`).
    pub read: S,
    /// The sockets joined to the `#join=` groups, on a host that hears each on its own.
    #[cfg(feature = "host-multicast")]
    beside: LaidBeside<S>,
    /// The socket this member sends from, on a port of its own.
    pub write: S,
    /// The group and the port its datagrams are written to: the joined socket's port when the
    /// link named port 0.
    pub group: SocketAddr,
    /// The datagrams the joined socket's reader keeps, by where they were sent.
    #[cfg(feature = "host-multicast")]
    pub destinations: Destinations,
    /// What the link stands on, which its receive half is told.
    #[cfg(feature = "host-multicast")]
    pub stands: StandsOn,
}

wz_runtime_coop::with_heap_link_seams! {
/// The joined sockets of a link's `#join=` groups, beside the one of its own group.
#[cfg(all(feature = "host-multicast", any(target_os = "linux", target_os = "android")))]
type Beside<S> = OwnSockets<S>;
/// See Linux's.
#[cfg(all(feature = "host-multicast", not(any(target_os = "linux", target_os = "android"))))]
type Beside<S> = OneSocket<S>;

/// What a link is laid with of [`Beside`], for the half that reads them.
#[cfg(feature = "host-multicast")]
type LaidBeside<S> = Beside<S>;

/// A socket for each of `groups`, as `lay` makes one.
#[cfg(feature = "host-multicast")]
#[inline(always)]
fn laid_beside<S, E>(
    groups: &[IpAddr],
    lay: impl FnMut(IpAddr) -> Result<S, MulticastError<E>>,
) -> Result<LaidBeside<S>, MulticastError<E>> {
    Beside::laid(groups, lay)
}

/// The joined sockets of a link's `#join=` groups, one for each, on a host that hears each group of a
/// link on a socket bound to it (`Plan::binds_each_group`): a row the heap holds from the link's
/// laying to its close, and none, a null pointer, for a link of one group.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[cfg(feature = "host-multicast")]
struct OwnSockets<S>(Option<Block<BesideRow<S>>>);

/// The row of [`OwnSockets`]: the sockets, from the first on, how many they are, and the one that takes
/// the reader's place at its next turn.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[cfg(feature = "host-multicast")]
struct BesideRow<S> {
    sockets: [Option<S>; GROUP_JOIN_CAPACITY],
    len: usize,
    next: usize,
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[cfg(feature = "host-multicast")]
impl<S> OwnSockets<S> {
    const NONE: Self = Self(None);

    /// How many groups beside a link's own its reader reads a socket of each.
    const MOST: usize = GROUP_JOIN_CAPACITY;

    /// A socket for each of `groups`, as `lay` makes one; nothing from the heap for none.
    fn laid<E>(
        groups: &[IpAddr],
        mut lay: impl FnMut(IpAddr) -> Result<S, MulticastError<E>>,
    ) -> Result<Self, MulticastError<E>> {
        if groups.is_empty() {
            return Ok(Self::NONE);
        }
        let row = BesideRow {
            sockets: [const { None }; GROUP_JOIN_CAPACITY],
            len: 0,
            next: 0,
        };
        let mut laid = kept::try_box(row).map_err(|_| MulticastError::NoMemory)?;
        let row = &mut *laid;
        for (place, group) in row.sockets.iter_mut().zip(groups) {
            *place = Some(lay(*group)?);
            row.len += 1;
        }
        Ok(Self(Some(laid)))
    }

    /// Whether the sockets of `by`, the link laid again, each took the place of one of these, which
    /// are closed; it does not matter which, as the half reads them all alike.
    #[cold]
    fn is_replaced_by(&self, mut by: Self) -> bool
    where
        S: MulticastSocket,
    {
        if self.len() != by.len() {
            return false;
        }
        let Some(row) = &mut by.0 else {
            return true;
        };
        // Both rows hold their sockets from the first place on.
        for (old, new) in self.each().zip(&mut row.sockets) {
            let taken = old.number().zip(new.take());
            // SAFETY: the row holds the old socket open here.
            if !taken.is_some_and(|(number, new)| unsafe { new.take_number(number) }) {
                return false;
            }
        }
        true
    }

    fn is_none(&self) -> bool {
        self.0.is_none()
    }

    fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |row| row.len)
    }

    fn each(&self) -> impl Iterator<Item = &S> {
        // One slice walked, and not a walk of rows of which there is one.
        let sockets = self.0.as_ref().map_or(&[][..], |row| &row.sockets);
        sockets.iter().flatten()
    }

    /// Have the reader read the next socket, the one it read taking its place here.
    fn turn(&mut self, read: &mut Option<S>) {
        if let Some(row) = &mut self.0 {
            let at = row.next;
            if let Some(place) = row.sockets.get_mut(at) {
                core::mem::swap(place, read);
            }
            row.next = if at + 1 < row.len { at + 1 } else { 0 };
        }
    }
}
}

wz_runtime_coop::without_heap_link_seams! {
/// See the heap profile's form.
#[cfg(feature = "host-multicast")]
type Beside<S> = OneSocket<S>;

/// See the heap profile's form: none, in a build that hands a link to no half that receives.
#[cfg(feature = "host-multicast")]
type LaidBeside<S> = PhantomData<S>;

/// See the heap profile's form: a link of groups with a socket each was refused before
/// (`OneSocket::MOST`).
#[cfg(feature = "host-multicast")]
fn laid_beside<S, E>(
    _groups: &[IpAddr],
    _lay: impl FnMut(IpAddr) -> Result<S, MulticastError<E>>,
) -> Result<LaidBeside<S>, MulticastError<E>> {
    Ok(PhantomData)
}
}

/// See `OwnSockets`: none, where a link's one joined socket hears every group of it, and in a build
/// that makes no half that receives.
#[cfg(feature = "host-multicast")]
#[cfg_attr(any(target_os = "linux", target_os = "android"), allow(dead_code))]
struct OneSocket<S>(PhantomData<fn() -> S>);

#[cfg(feature = "host-multicast")]
// A host whose link is not laid again beneath its session compares none, and one whose link of
// several groups has the rows names none of these.
#[cfg_attr(
    any(target_os = "linux", target_os = "android", windows),
    allow(dead_code)
)]
impl<S> OneSocket<S> {
    const NONE: Self = Self(PhantomData);
    const MOST: usize = 0;

    fn laid<E>(
        _groups: &[IpAddr],
        _lay: impl FnMut(IpAddr) -> Result<S, MulticastError<E>>,
    ) -> Result<Self, MulticastError<E>> {
        Ok(Self::NONE)
    }

    const fn is_replaced_by(&self, _by: Self) -> bool {
        true
    }

    const fn is_none(&self) -> bool {
        true
    }

    const fn len(&self) -> usize {
        0
    }

    fn each(&self) -> impl Iterator<Item = &S> {
        core::iter::empty()
    }

    fn turn(&mut self, _read: &mut Option<S>) {}
}

wz_runtime_coop::with_heap_link_seams! {
/// What a link was laid on: what the host is asked of again while the link runs
/// ([`HostGroupReceive::stand_on`]).
#[cfg(feature = "host-multicast")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stands {
    /// The index of the interface the link was laid on, 0 where the host gave none.
    index: u32,
    laid: Laid,
    /// Whether the host's other members observe what the link sends, as its session states it and
    /// no locator does: what the link is laid again under.
    loopback: Loopback,
    /// The length of the prefix of the address the link sends from, which says what other addresses
    /// of the host are of its network ([`Hears`]); `None` where the link does not send from the
    /// interface's own, or the host does not say.
    prefix: Option<u8>,
    /// The address the group was joined by, as the system gave it, which it is asked of again;
    /// `None` where the system said nothing of it.
    #[cfg(any(windows, test))]
    given: Option<interfaces::GivenAddress>,
    /// Whether the group was joined by that address's interface, and not by the system's choice.
    #[cfg(any(windows, test))]
    pinned: bool,
}

/// By what a link's interface was chosen ([`Stands`]).
#[cfg(feature = "host-multicast")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Laid {
    /// By the name its locator gives, the link sending from the interface's own address.
    Name,
    /// By the name its locator gives, the link sending from an address the locator states, which
    /// the interface of the index held here holds.
    NameAndAddress(u32),
    /// By an address its locator states, which the link sends from.
    Address,
    /// By the host, for a locator that names no interface.
    Choice,
}

#[cfg(feature = "host-multicast")]
impl Stands {
    /// What a link of `plan` stands on; `None` for one the system's routing sends, which stands on
    /// no interface, and one whose interface the system named none of.
    #[inline(never)]
    fn of(plan: &Plan<'_>, cfg: &SocketConfig<'_>) -> Option<Self> {
        let own = plan.local.ip();
        if own.is_unspecified() {
            return None;
        }
        let holder_of = |address| {
            let mut first = [0];
            let kept = interfaces::interface_indices_of_address(address, &mut first).ok()?;
            first_kept(&first, kept)
        };
        let holder = || holder_of(own);
        let named = cfg.iface.filter(|iface| !Self::is_no_name(iface, cfg));
        let (index, laid) = match (named, plan.iface) {
            (Some(_), Some(on)) if on.index != 0 => {
                let laid = if own == on.address {
                    Laid::Name
                } else {
                    Laid::NameAndAddress(holder()?)
                };
                (on.index, laid)
            }
            _ => {
                #[cfg(feature = "multicast-locator-keys")]
                let bound = cfg.sends.bind.is_some_and(|bind| bind.ip() == own);
                #[cfg(not(feature = "multicast-locator-keys"))]
                let bound = false;
                let laid = if bound || cfg.iface.is_some_and(Self::is_address) {
                    Laid::Address
                } else {
                    Laid::Choice
                };
                let index = match (plan.iface, plan.egress) {
                    (Some(on), _) if on.index != 0 && on.address == own => on.index,
                    (_, Some(GroupInterface::Index(index))) if index != 0 => index,
                    _ => holder()?,
                };
                (index, laid)
            }
        };
        #[cfg(any(windows, test))]
        let on = plan.iface.filter(|on| !on.address.is_unspecified());
        #[cfg(windows)]
        let given = {
            let (index, address) = on.map_or((index, own), |on| (on.index, on.address));
            let index = Some(index).filter(|&index| index != 0);
            (index.or_else(|| holder_of(address)))
                .and_then(|index| interfaces::given_address(address, index))
        };
        Some(Self {
            index,
            laid,
            loopback: cfg.loopback,
            prefix: (plan.iface.filter(|on| on.address == own))
                .and_then(|_| interfaces::prefix(index, own)),
            #[cfg(windows)]
            given,
            #[cfg(all(test, not(windows)))]
            given: None,
            #[cfg(any(windows, test))]
            pinned: on.is_some(),
        })
    }

    /// Whether `iface` names an interface by an address of it.
    fn is_address(iface: &str) -> bool {
        #[cfg(feature = "interface-by-address")]
        let is_address = read_ip_addr(iface.as_bytes()).is_some();
        #[cfg(not(feature = "interface-by-address"))]
        let is_address = {
            let _ = iface;
            false
        };
        is_address
    }

    /// Whether `iface` is no interface's name: an address, or a word of the interface rule of `cfg`.
    fn is_no_name(iface: &str, cfg: &SocketConfig<'_>) -> bool {
        #[cfg(feature = "interface-rule")]
        if cfg.iface_rule.steps_named(iface).is_some() {
            return true;
        }
        let _ = cfg;
        Self::is_address(iface)
    }

    /// What became of the interface the link stands on, which `iface` names in its locator where
    /// it names one, the link sending from `own`.
    fn now(&mut self, iface: Option<&str>, own: IpAddr) -> Standing {
        #[cfg(windows)]
        let stands = self.by_its_address(interfaces::address_now, |on| on.listed(iface, own));
        #[cfg(not(windows))]
        let stands = self.listed(iface, own);
        self.on_its_network(stands, || interfaces::prefix(self.index, own))
    }

    /// `stands`, or [`Standing::Moved`] of an interface that is here with its address on another
    /// network: `now` tells the length of the address's prefix.
    fn on_its_network(&self, stands: Standing, now: impl FnOnce() -> Option<u8>) -> Standing {
        match self.prefix {
            Some(laid) if stands == Standing::Here && now().is_some_and(|now| now != laid) => {
                Standing::Moved
            }
            _ => stands,
        }
    }

    /// [`Self::now`] by the address the group was joined by, which `now` says what became of;
    /// `listed` answers for a link that holds none, and what the host's list says for one whose
    /// address is gone.
    #[cfg(any(windows, test))]
    fn by_its_address(
        &mut self,
        now: impl FnOnce(&interfaces::GivenAddress) -> interfaces::AddressNow,
        listed: impl FnOnce(Self) -> Standing,
    ) -> Standing {
        let on = *self;
        match &mut self.given {
            Some(given) => {
                let now = now(given);
                let stands = given.stands(now, || listed(on));
                if let (Standing::Returned, interfaces::AddressNow::Held { index, .. }) =
                    (stands, now)
                {
                    self.is_numbered(index);
                }
                stands
            }
            None => listed(on),
        }
    }

    /// Hold the interface by `index`, the one it has since it returned.
    #[cfg(any(windows, test))]
    fn is_numbered(&mut self, index: u32) {
        let was = core::mem::replace(&mut self.index, index);
        if let Laid::NameAndAddress(from) = &mut self.laid {
            if *from == was {
                *from = index;
            }
        }
    }

    /// The interface the group was joined on and the one the link, which sends from `own`, leaves
    /// by, each as the link's own calls name it (`Plan::join_groups`, `sent_from`).
    #[cfg(any(windows, test))]
    fn interfaces(&self, own: IpAddr) -> (GroupInterface, GroupInterface) {
        let from = match self.laid {
            Laid::NameAndAddress(from) => from,
            _ => self.index,
        };
        let address = (self.given.filter(|_| self.pinned)).map(|given| given.address());
        let on = MulticastInterface {
            index: if self.pinned { self.index } else { 0 },
            address: address.unwrap_or_else(|| unspecified_like(own)),
        };
        let by = MulticastInterface {
            index: from,
            address: own,
        };
        (called(on), called(by))
    }

    /// [`Self::now`] by the interface's index and address, as the host lists them.
    fn listed(self, iface: Option<&str>, own: IpAddr) -> Standing {
        let at = |index, laid| interfaces::standing(index, laid, own.is_ipv6());
        match (self.laid, iface) {
            (Laid::Name, Some(name)) => at(self.index, LaidOn::Name(name, Some(own))),
            (Laid::NameAndAddress(from), Some(name)) => {
                match at(self.index, LaidOn::Name(name, None)) {
                    Standing::Here => at(from, LaidOn::Address(own)),
                    elsewhere => elsewhere,
                }
            }
            (Laid::Name | Laid::NameAndAddress(_), None) => Standing::Here,
            (Laid::Address, _) => at(self.index, LaidOn::Address(own)),
            (Laid::Choice, _) => at(self.index, LaidOn::Choice(own)),
        }
    }

    /// What `now` answers of the link, asked where the host `told` something of it, by a send it
    /// refused or a notice of its interfaces, or where it is asked at each beacon; a link the host is
    /// not asked of stands.
    fn asked(&mut self, told: bool, now: impl FnOnce(&mut Self) -> Standing) -> Standing {
        if told || self.asked_at_a_beacon() {
            now(self)
        } else {
            Standing::Here
        }
    }

    /// Whether the host is asked of the link's interface with nothing refused: of one its locator
    /// names, on Linux, and on Windows of one joined by an address the system told, each of which
    /// is asked without memory.
    const fn asked_at_a_beacon(&self) -> bool {
        #[cfg(any(windows, test))]
        if self.given.is_some() {
            return true;
        }
        cfg!(target_os = "linux") && matches!(self.laid, Laid::Name | Laid::NameAndAddress(_))
    }
}

/// What a link stands on, as the half that receives holds it: none for one that stands on no
/// interface.
#[cfg(feature = "host-multicast")]
pub type StandsOn = Option<Stands>;

/// What a link of `plan` as `cfg` states it stands on.
#[cfg(feature = "host-multicast")]
fn stands_on(plan: &Plan<'_>, cfg: &SocketConfig<'_>) -> StandsOn {
    Stands::of(plan, cfg)
}
}

wz_runtime_coop::without_heap_link_seams! {
/// What a link stands on, in a build that makes no half that receives: nothing asks for it.
#[cfg(feature = "host-multicast")]
pub type StandsOn = PhantomData<()>;

/// See the heap profile's form.
#[cfg(feature = "host-multicast")]
fn stands_on(_plan: &Plan<'_>, _cfg: &SocketConfig<'_>) -> StandsOn {
    PhantomData
}
}

/// What a joined socket is asked to tell of each datagram it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Nothing beside the bytes and the source: a scouting socket's bound to its group, which the
    /// bind keeps to that group. Only a build that holds scouting sockets lays one.
    #[cfg(feature = "host-multicast")]
    Nothing,
    /// Nothing either, the socket bound to hear its link's datagrams alone
    /// ([`MulticastSocket::bind_hearing`]): a link's, which stands on the interface its group was
    /// joined on.
    OwnGroups,
    /// The address each datagram was sent to and the interface it arrived on: a link's, and a
    /// scouting socket's bound to the wildcard, which keep their own groups' datagrams by them.
    #[cfg(feature = "host-multicast")]
    Destination,
}

/// The datagrams a joined socket's reader keeps, by where each was sent (`wz_dgram_dest::Destinations`,
/// the rule both engines' readers keep by): a group link's, with `group-destinations` and of an
/// IPv6 group on Linux, those sent to its group or one of its `#join=` groups that arrived on its
/// interface, and otherwise every datagram its socket is handed; a scouting socket's bound to the wildcard, those sent to its
/// group ([`ScoutGroupSocket`]). One type in every form, so what lays a socket and what reads it
/// agree whatever a build unifies.
#[cfg(feature = "host-multicast")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destinations(Option<wz_dgram_dest::Destinations>);

#[cfg(feature = "host-multicast")]
impl Destinations {
    /// Every datagram kept: the reader of sockets whose destinations are not read.
    pub fn unjudged() -> Self {
        Self(None)
    }

    /// The datagrams sent to `group` or one of `joins` kept, and, with `interface`, only those
    /// that arrived on it where the host says which. Out of line and of one argument type: a link's
    /// and a scouting socket's rule are made by one body, not one for each shape of the addresses.
    #[inline(never)]
    pub(crate) fn of_groups(group: IpAddr, joins: &[IpAddr], interface: Option<u32>) -> Self {
        Self(Some(wz_dgram_dest::Destinations::of_groups(
            core::iter::once(group).chain(joins.iter().copied()),
            interface,
        )))
    }

    /// Whether a datagram is judged at all.
    fn judges(&self) -> bool {
        self.0.is_some()
    }

    /// Whether the datagram `arrival` tells of is this socket's.
    pub(crate) fn keeps(&self, arrival: &Arrival) -> bool {
        self.0.as_ref().is_none_or(|own| own.keeps(arrival))
    }

    /// The datagram `arrival` tells of as its reader takes it, `None` when it was sent to no
    /// group this keeps: a socket bound to the wildcard is handed every datagram of its port the
    /// host takes for it, another group's and one sent to an address of the host alike, and its
    /// reader reads past them.
    pub fn judge(&self, arrival: Arrival) -> Option<Received> {
        self.keeps(&arrival).then_some(Received {
            len: arrival.len,
            from: arrival.from,
            cut: arrival.cut,
            to: Destination::told(arrival.to),
        })
    }
}

/// What a group link's reader keeps of the datagrams its joined socket reads, and how many it
/// dropped as another group's or another interface's. A receive hands the datagram's length and
/// source as the socket's own receive does, and [`Self::dropped`] says whether that datagram was
/// not this link's, so a link that judges none reads its socket as it is, nothing beside.
#[cfg(feature = "host-multicast")]
struct Keeping {
    /// The datagrams kept, by where they were sent and the interface they arrived on.
    destinations: Destinations,
    /// How many datagrams were dropped as not this link's.
    foreign: u32,
    /// Whether the datagram the last receive read was not this link's.
    dropped: bool,
    /// How many datagrams the socket cut to the receive buffer, which the reader drops unread.
    cut: u32,
}

#[cfg(feature = "host-multicast")]
impl Keeping {
    wz_runtime_coop::with_heap_link_seams! {
        fn of(destinations: Destinations) -> Self {
            Self {
                destinations,
                foreign: 0,
                dropped: false,
                cut: 0,
            }
        }
    }

    /// Whether this link's datagrams are judged by their arrival, which its socket is then read
    /// with. Never on a host whose links read none, where the judging is not linked.
    fn judges<S: MulticastSocket>(&self) -> bool {
        links_read_arrivals::<S>() && self.destinations.judges()
    }

    /// Whether the reader keeps the datagram of a burst `arrival` tells of: not one the socket
    /// cut to its slot, nor one that is not this link's, each counted so.
    #[cfg(feature = "group-rx-burst")]
    fn keeps(&mut self, arrival: &Arrival) -> bool {
        if arrival.cut {
            self.cut = self.cut.saturating_add(1);
            return false;
        }
        let _ = self.judge(arrival);
        !self.dropped
    }

    /// `got`, counted when the socket cut it to the buffer, which the reader drops for that
    /// whoever sent it: none of it is read.
    fn counted(&mut self, got: Option<Received>) -> Option<Received> {
        if got.is_some_and(|got| got.cut) {
            self.cut = self.cut.saturating_add(1);
        }
        got
    }

    /// Whether the datagram the last receive read was not this link's, which the reader drops.
    fn dropped(&self) -> bool {
        self.dropped
    }

    /// The datagram `arrival` tells of, noting whether the destinations drop it and counting it
    /// when they do: the rule says which, the link counts what it drops. A cut one is dropped as
    /// cut, and counted so ([`Self::counted`]), whatever it was sent to.
    fn judge(&mut self, arrival: &Arrival) -> Received {
        self.dropped = !arrival.cut && !self.destinations.keeps(arrival);
        if self.dropped {
            self.foreign = self.foreign.saturating_add(1);
        }
        Received {
            len: arrival.len,
            from: arrival.from,
            cut: arrival.cut,
            to: Destination::told(arrival.to),
        }
    }

    /// [`DatagramSocket::try_recv`] of `socket` into `buf`: with the datagram's arrival, by which
    /// it is judged ([`Self::dropped`]), where the link judges; as it is where it does not; and, on
    /// a socket whose receives complete into the buffer they are given, the datagram a receive
    /// posted into `buf` completed with, or one posted there.
    ///
    /// `buf` is the receive half's buffer, the same one at each call: it lies on the heap, apart
    /// from the half, which reads it only after a call that answered a datagram and gives it back
    /// only once the socket is closed (the drop of `HostGroupReceive`).
    fn try_recv<S: MulticastSocket>(
        &mut self,
        socket: &mut S,
        buf: &mut [u8],
    ) -> Result<Option<Received>, S::Error> {
        let got = if self.judges::<S>() {
            self.read_judged(socket, buf, false)?
        } else if S::COMPLETES_INTO_BUFFER {
            // SAFETY: the buffer is handed to every receive of the socket as above, which is the
            // contract a receive posted into it holds the caller to; the socket's drop ends the
            // receive before the buffer goes.
            unsafe { socket.recv_posted(buf) }?
        } else {
            socket.try_recv(buf)?
        };
        Ok(self.counted(got))
    }

    /// [`DatagramSocket::recv_waiting`] of `socket` into `buf`, judged as [`Self::try_recv`]'s.
    fn recv_waiting<S: MulticastSocket>(
        &mut self,
        socket: &mut S,
        buf: &mut [u8],
    ) -> Result<Option<Received>, S::Error> {
        let got = if self.judges::<S>() {
            self.read_judged(socket, buf, true)?
        } else {
            socket.recv_waiting(buf)?
        };
        Ok(self.counted(got))
    }

    /// One read of `socket` into `buf` with the datagram's arrival, waiting for the socket's
    /// receive timeout where `wait`, the datagram judged by it ([`Self::judge`]).
    // Out of line: a link that judges none waits in its socket's receive with no room for an
    // arrival under it.
    #[inline(never)]
    fn read_judged<S: MulticastSocket>(
        &mut self,
        socket: &mut S,
        buf: &mut [u8],
        wait: bool,
    ) -> Result<Option<Received>, S::Error> {
        let arrival = if wait {
            socket.recv_waiting_to(buf)
        } else {
            socket.try_recv_to(buf)
        }?;
        Ok(arrival.map(|arrival| self.judge(&arrival)))
    }
}

/// Whether a group link of this build judges what its socket `S` reads by each datagram's
/// arrival: every link with `group-destinations`, and without it an IPv6 one on a host that hands
/// a socket its group whichever interface brought it ([`MulticastSocket::OWN_GROUPS_BY_ARRIVAL`]).
#[cfg(feature = "host-multicast")]
const fn links_read_arrivals<S: MulticastSocket>() -> bool {
    (cfg!(feature = "group-destinations") && S::GIVES_DESTINATION) || S::OWN_GROUPS_BY_ARRIVAL
}

/// Whether a group link of this build over sockets `S` reads the datagrams of its group on its
/// interface alone, whatever other group is joined on its port: by each datagram's arrival, or
/// because the host hands it no other.
#[cfg(feature = "host-multicast")]
pub const fn links_read_their_own<S: MulticastSocket>() -> bool {
    links_read_arrivals::<S>() || S::HANDS_OWN_GROUPS
}

/// The destinations a link of `plan` keeps: its group, its `#join=` groups and, for a link whose
/// locator `pinned` an interface, that interface.
#[cfg(feature = "host-multicast")]
fn destinations_of(plan: &Plan<'_>, pinned: bool) -> Destinations {
    let interface = plan.iface.filter(|_| pinned).and_then(|interface| {
        if interface.address.is_ipv6() {
            return Some(interface.index);
        }
        // An IPv4 link of another build judges nothing, so the look-up is not linked.
        if !cfg!(feature = "group-destinations") {
            return None;
        }
        let mut index = [0u32];
        match interfaces::interface_indices_of_address(interface.address, &mut index) {
            Ok(Kept {
                len: 1,
                more: false,
            }) => index.first().copied(),
            _ => None,
        }
    });
    Destinations::of_groups(
        plan.group,
        plan.joins,
        interface.filter(|index| *index != 0),
    )
}

/// Make a multicast LINK's two sockets from one plan (`Plan::link_into`): the socket joined to the
/// group, bound on the family's wildcard, then the sender, aimed at the joined socket's port when
/// `port` is 0. The keys, the link's interface and the sender's address are laid once, before
/// either socket exists, so both sockets stand on the same interface whatever the host's table
/// says between the two, and a refused key leaves no membership behind. A
/// `multicast-link-requires-iface` policy refuses a link whose locator chose no interface.
///
/// The interface is chosen once and both sockets stand on it, as zenoh-pico's POSIX link names one
/// interface (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `static unsigned int __get_ip_from_iface(`) and joins and sends on its address; a locator that
/// names none takes the one the host names first, as zenoh's link does. A receive of the joined
/// socket waits, as a holder that waits in its own calls needs it: `bind_link` is the form whose
/// does not. Its holder reads the one socket, so a link of several groups is refused on a host that
/// hears each on its own (`PlanError::JoinsUnread`). No send does ([`sent_from`]). The joined socket tells nothing of a datagram's destination, which its holder does not read.
pub fn lay_link<S: MulticastSocket>(
    group: IpAddr,
    port: u16,
    cfg: &SocketConfig<'_>,
) -> Result<LinkSockets<S>, MulticastError<S::Error>> {
    lay_link_told(group, port, cfg, Told::OwnGroups, 0, true)
}

/// [`lay_link`] whose joined sockets tell what `told` says, for a holder that reads those of
/// `most` groups beside the link's own, and whose receives wait where it `waits`.
fn lay_link_told<S: MulticastSocket>(
    group: IpAddr,
    port: u16,
    cfg: &SocketConfig<'_>,
    told: Told,
    most: usize,
    waits: bool,
) -> Result<LinkSockets<S>, MulticastError<S::Error>> {
    #[cfg(all(feature = "host-multicast", feature = "stream-socket-buffers"))]
    receive_stated_holds(cfg)?;
    let mut plan = Plan::unpinned(group);
    let hops = plan.link_into(cfg)?;
    // Read ahead of the joins, so an address given again while they are made is not the link's.
    #[cfg(feature = "host-multicast")]
    let stands = stands_on(&plan, cfg);
    #[cfg(feature = "host-multicast")]
    let destinations = match told {
        Told::Destination if links_read_arrivals::<S>() => {
            destinations_of(&plan, cfg.iface.is_some())
        }
        _ => Destinations::unjudged(),
    };
    let apart = plan.joins_apart(most)?;
    // A link's membership is the link, so a refused one ends it.
    let read = joined_on::<S>(&plan, plan.link_bind_addr(port), false, cfg.loopback, told)
        .map_err(MulticastError::Socket)?;
    let port = match port {
        0 => read.socket.local().port(),
        named => named,
    };
    let write = sent_from::<S>(&plan, cfg.loopback, hops, port).map_err(MulticastError::Socket)?;
    // Nothing is read on the sender, so it holds what it sends alone.
    #[cfg(feature = "stream-socket-buffers")]
    if cfg.buffers != StreamBuffers::NONE {
        size_group_socket(
            &write.socket,
            StreamBuffers {
                receive: None,
                ..cfg.buffers
            },
        )?;
    }
    let short = readies_joined(&plan, &read.socket, &write.socket, cfg, told, waits)?;
    // Told once for the link: the system's maximum is every socket's of it.
    #[cfg(feature = "host-multicast")]
    tell_receive_room(cfg, short);
    #[cfg(all(feature = "host-multicast", feature = "multicast-loopback"))]
    if off_is_the_receivers(cfg.loopback, S::LOOPBACK_OFF_KEEPS_SENDS) {
        wz_session_core::diag_warn!(
            "multicast-loopback is off, which on this system is the receiver's choice: this node \
             hears nothing from members on its own host, and two members of one host that both \
             state off do not hear each other"
        );
    }
    #[cfg(not(feature = "host-multicast"))]
    let _ = short;
    // The link sends on this socket alone, so it alone is marked, as upstream's link marks its own.
    #[cfg(all(feature = "host-multicast", feature = "multicast-locator-keys"))]
    if let Some(dscp) = cfg.sends.dscp {
        mark_traffic_class(&write.socket, dscp).map_err(MulticastError::Socket)?;
    }
    #[cfg(feature = "host-multicast")]
    let beside = laid_beside(apart, |group| {
        plan.group = group;
        let read = joined_on::<S>(&plan, plan.link_bind_addr(port), false, cfg.loopback, told)
            .map_err(MulticastError::Socket)?;
        readies_joined(&plan, &read.socket, &write.socket, cfg, told, waits)?;
        Ok(read.socket)
    })?;
    #[cfg(not(feature = "host-multicast"))]
    let _ = apart;
    Ok(LinkSockets {
        read: read.socket,
        #[cfg(feature = "host-multicast")]
        beside,
        write: write.socket,
        group: write.peer,
        #[cfg(feature = "host-multicast")]
        destinations,
        #[cfg(feature = "host-multicast")]
        stands,
    })
}

/// Have the joined socket `read` of `plan`'s group take what its link's reader keeps, as much as its
/// locator states or a group needs: what `write`, the link's send socket, sends comes back to it,
/// and need not wake its reader. Its receive waits where that reader `waits` in it.
// Out of line: the socket of the link's group and those of its `#join=` groups are made ready by it.
#[inline(never)]
fn readies_joined<S: MulticastSocket>(
    plan: &Plan<'_>,
    read: &S,
    write: &S,
    cfg: &SocketConfig<'_>,
    told: Told,
    waits: bool,
) -> Result<Option<u32>, MulticastError<S::Error>> {
    #[cfg(feature = "group-own-source-filter")]
    if told == Told::OwnGroups || plan.group.is_ipv6() {
        read.hear(&plan.hears(Some(write.local())));
    }
    // It sends nothing, so it holds what it receives alone.
    #[cfg(feature = "stream-socket-buffers")]
    if cfg.buffers != StreamBuffers::NONE {
        size_group_socket(
            read,
            StreamBuffers {
                send: None,
                ..cfg.buffers
            },
        )?;
    }
    #[cfg(feature = "host-multicast")]
    let short = if states_receive_buffer(cfg) {
        None
    } else {
        widen_receive(read, write)
    };
    #[cfg(not(feature = "host-multicast"))]
    let short = None;
    let _ = (plan, write, cfg, told);
    if !waits {
        read.make_nonblocking().map_err(MulticastError::Socket)?;
    }
    Ok(short)
}

/// The bytes a group's joined socket is asked to hold where its locator states none: four of the
/// longest message a session rejoins, as two members that each put one at the same moment send
/// them, the socket hearing its own node's datagrams too, and each byte counted twice, as a host
/// charges a datagram for more than its bytes: Winsock's default (65,536) was measured full at 28
/// datagrams of 1,441 bytes, so some 900 to 990 beside each, less than the bytes of a fragment that
/// fills an Ethernet frame. A Linux host charges about as much, and doubles what it is asked for.
/// Never under 1,310,720 bytes, which a build of short messages is given too: what arrives in the
/// milliseconds a reader may come late is a matter of the wire's speed, not of one message's length.
#[cfg(feature = "host-multicast")]
const GROUP_RECEIVE_BYTES: u32 = {
    const LEAST: usize = 1_310_720;
    let two = wz_session_core::caps::PICO_FRAG_MAX_BYTES.saturating_mul(2);
    let charged = two.saturating_mul(2);
    if charged < LEAST {
        LEAST as u32
    } else if charged < i32::MAX as usize {
        charged as u32
    } else {
        i32::MAX as u32
    }
};

/// Whether `cfg` states the receive buffer of its joined socket, which is then the one it holds.
#[cfg(feature = "host-multicast")]
fn states_receive_buffer(cfg: &SocketConfig<'_>) -> bool {
    #[cfg(feature = "stream-socket-buffers")]
    {
        cfg.buffers.receive.is_some()
    }
    #[cfg(not(feature = "stream-socket-buffers"))]
    {
        let _ = cfg;
        false
    }
}

/// Have the joined socket `read` hold [`GROUP_RECEIVE_BYTES`] where it holds less, or as much of
/// them as the host allows: the bytes it then holds where they are fewer. `write`, on which nothing
/// is read, is asked first: a host whose bound on what a program may ask for is under its own default
/// would leave `read` with less than it has. A host that refuses a size past its maximum, rather than
/// holding the socket to it, is asked for half as much while that is more than the socket has.
#[cfg(feature = "host-multicast")]
fn widen_receive<S: MulticastSocket>(read: &S, write: &S) -> Option<u32> {
    let held = read.receive_room().bytes;
    let mut ask = GROUP_RECEIVE_BYTES;
    while ask > held {
        write.ask_receive_buffer(ask);
        if write.receive_room().bytes > held {
            read.ask_receive_buffer(ask);
            break;
        }
        ask /= 2;
    }
    let holds = read.receive_room().bytes;
    (holds < GROUP_RECEIVE_BYTES).then_some(holds)
}

/// Refuse a receive buffer stated under [`LEAST_STATED_RECEIVE_BYTES`].
#[cfg(all(feature = "host-multicast", feature = "stream-socket-buffers"))]
fn receive_stated_holds(cfg: &SocketConfig<'_>) -> Result<(), PlanError> {
    match cfg.buffers.receive {
        Some(bytes) if bytes < LEAST_STATED_RECEIVE_BYTES => {
            Err(PlanError::ReceiveBufferSmall(bytes))
        }
        _ => Ok(()),
    }
}

/// Whether `loopback` off chooses what this host's sockets hear and not what they send, as it does
/// where the option is the receiver's (`keeps_sends` false): a meaning of its own, which the open
/// of a group's link tells.
#[cfg(all(feature = "host-multicast", feature = "multicast-loopback"))]
fn off_is_the_receivers(loopback: Loopback, keeps_sends: bool) -> bool {
    matches!(loopback, Loopback::Off) && !keeps_sends
}

/// Tell what the joined socket of a link holds short of a group's need: a stated size under
/// [`GROUP_RECEIVE_BYTES`], or a size the system would not give (`short`, as it reports it). A size
/// the locator states that the system holds to less is told where it is set.
#[cfg(feature = "host-multicast")]
fn tell_receive_room(cfg: &SocketConfig<'_>, short: Option<u32>) {
    #[cfg(feature = "stream-socket-buffers")]
    if let Some(stated) = short_of_need(cfg.buffers.receive) {
        wz_session_core::diag_warn!(
            "#so_rcvbuf={stated} is under the {GROUP_RECEIVE_BYTES} bytes a group needs to lose \
             nothing while its reader comes late"
        );
    }
    let _ = cfg;
    if let Some(held) = short {
        wz_session_core::diag_warn!(
            "the system holds the group's receive buffer to {held} bytes, under the \
             {GROUP_RECEIVE_BYTES} a group needs (on Linux, raise net.core.rmem_max)"
        );
    }
}

/// The receive size `stated` where it is short of what a group needs, which is told.
#[cfg(all(feature = "host-multicast", feature = "stream-socket-buffers"))]
fn short_of_need(stated: Option<u32>) -> Option<u32> {
    stated.filter(|&bytes| bytes < GROUP_RECEIVE_BYTES)
}

/// Give `socket` the buffers a group's locator states, refused on a stack that sizes no socket: a key
/// the locator states is never left unapplied. A host that holds a socket to less tells it
/// ([`DatagramSocket::size_buffers`]).
#[cfg(feature = "stream-socket-buffers")]
fn size_group_socket<S: MulticastSocket>(
    socket: &S,
    buffers: StreamBuffers,
) -> Result<(), MulticastError<S::Error>> {
    match socket.size_buffers(buffers) {
        Some(sized) => sized.map_err(MulticastError::Socket),
        None => Err(PlanError::UnsizedStack.into()),
    }
}

/// [`lay_link`]'s two sockets, the joined one made non-blocking too: its reader waits in the heap
/// profile's engine, on its links and its groups at once. An IPv4 link reads its own group's
/// datagrams as `lay_link`'s does where the host hands it no other
/// ([`MulticastSocket::bind_hearing`]). Elsewhere its joined socket tells each datagram's
/// destination with `group-destinations`, so its reader keeps its own on a port another group
/// shares, as an IPv6 link's does without it on a host that hands a socket its group whichever
/// interface brought it.
#[cfg(feature = "host-multicast")]
pub fn bind_link<S: MulticastSocket>(
    group: IpAddr,
    port: u16,
    cfg: &SocketConfig<'_>,
) -> Result<LinkSockets<S>, MulticastError<S::Error>> {
    let told = if links_read_arrivals::<S>()
        && (group.is_ipv6() || (cfg!(feature = "group-destinations") && !S::HEARS_ITS_OWN))
    {
        Told::Destination
    } else {
        Told::OwnGroups
    };
    bind_link_told(group, port, cfg, told)
}

/// [`bind_link`] whose joined socket tells what `told` says: a link's the destination, and the
/// CONTROL of the tests of cross-reception nothing, the receive a link had before destinations
/// were read (and on Linux every group joined on its port, `IP_MULTICAST_ALL` left on).
#[cfg(feature = "host-multicast")]
fn bind_link_told<S: MulticastSocket>(
    group: IpAddr,
    port: u16,
    cfg: &SocketConfig<'_>,
    told: Told,
) -> Result<LinkSockets<S>, MulticastError<S::Error>> {
    lay_link_told(group, port, cfg, told, Beside::<S>::MOST, false)
}

/// The joined socket of `plan` bound shared at `at`: every group of the plan joined
/// (`skip_refused_v4` as [`Plan::join_groups`] reads it) and the loopback policy applied, which a
/// Windows host reads on the socket that receives, aimed at the group on `at`'s port. The one body
/// a link's and a scouting window's joined sockets are made by. A link sends nothing on it, so what
/// shapes a send is a scouting socket's to set ([`scout_joined`]), as zenoh-pico's listening socket
/// is given no egress.
#[inline(never)]
fn joined_on<S: MulticastSocket>(
    plan: &Plan,
    at: SocketAddr,
    skip_refused_v4: bool,
    loopback: Loopback,
    told: Told,
) -> Result<Bound<S>, S::Error> {
    let socket = match told {
        Told::OwnGroups => S::bind_hearing(at, &plan.hears(None))?,
        #[cfg(feature = "host-multicast")]
        Told::Nothing => S::bind_shared(at)?,
        #[cfg(feature = "host-multicast")]
        Told::Destination => {
            let socket = S::bind_shared(at)?;
            // Before any join, so none of a group's datagrams is read without it.
            socket.receive_destination()?;
            socket
        }
    };
    plan.join_groups(&socket, skip_refused_v4)
        .and_then(|()| Plan::loop_back(&socket, loopback))?;
    Ok(Bound {
        socket,
        peer: plan.peer(at.port()),
    })
}

/// A scouting socket joined to its group: the socket, the group and port it writes to, and the
/// datagrams its reader keeps of those it is handed. Bound to its group, the socket is handed that
/// group's datagrams alone and its reader keeps every one; bound to the wildcard (Windows), it is
/// handed every datagram of its port the host takes for it, and its reader keeps those sent to its
/// group by each one's destination ([`Destinations::judge`] of [`MulticastSocket::try_recv_to`]),
/// so it hears what a socket bound to the group hears on every other host.
#[cfg(feature = "host-multicast")]
pub struct ScoutGroupSocket<S> {
    /// The socket.
    pub socket: S,
    /// The group and port a datagram is sent to: the group itself.
    pub peer: SocketAddr,
    /// The datagrams its reader keeps.
    pub keeps: Destinations,
}

/// The scouting socket of `plan`'s group bound at `at` and joined ([`joined_on`]), leaving by the
/// plan's interface with the hop limit `hops`, since it answers on the socket it hears, non-blocking. Bound to the wildcard on a host that tells each
/// datagram's destination, it asks for the destinations before it joins and keeps its group's.
#[cfg(feature = "host-multicast")]
fn scout_joined<S: MulticastSocket>(
    plan: &Plan,
    at: SocketAddr,
    hops: Option<u8>,
) -> Result<ScoutGroupSocket<S>, S::Error> {
    let (told, keeps) = if at.ip().is_unspecified() && S::GIVES_DESTINATION {
        (
            Told::Destination,
            Destinations::of_groups(plan.group, &[], None),
        )
    } else {
        (Told::Nothing, Destinations::unjudged())
    };
    let bound = joined_on::<S>(plan, at, true, Loopback::OsDefault, told)?;
    plan.pin_egress(&bound.socket)?;
    if let Some(hops) = hops {
        bound.socket.set_multicast_hops(hops)?;
    }
    bound.socket.make_nonblocking()?;
    Ok(ScoutGroupSocket {
        socket: bound.socket,
        peer: bound.peer,
        keeps,
    })
}

/// The socket a scouting window reads `group` on `port` by: bound on the group itself where the
/// platform lets a socket bind one, joined on the system's choice of interface, a refused IPv4
/// membership passed over, as upstream's scouting socket goes on past a join it is refused, and
/// every option the system's. A window states no locator key, so none is read.
#[cfg(all(feature = "scout-group-socket", feature = "host-multicast"))]
pub fn bind_scout_group<S: MulticastSocket>(
    group: IpAddr,
    port: u16,
) -> Result<ScoutGroupSocket<S>, S::Error> {
    let plan = Plan::scouting(group, None);
    scout_joined::<S>(&plan, plan.scout_bind_addr(port), None)
}

/// Where a node that answers Scouts hears its group ([`bind_scout_answer`]).
#[cfg(feature = "host-multicast")]
#[derive(Debug, Clone, Copy)]
pub enum AnswerOn<'a> {
    /// The interfaces the config names (`scouting/multicast/interface`): the membership and the
    /// egress on the first, and the group joined on each of the rest beside it. None named is the
    /// system's choice, as an unnamed one is.
    Named(&'a [MulticastInterface]),
    /// Every interface that can carry multicast: the membership on the system's choice, and an
    /// IPv4 group joined on each of these beside it. An IPv6 one is joined once, as upstream joins
    /// it.
    Every(&'a [MulticastInterface]),
}

/// The socket a node answers the Scouts of `group` on `port` by: bound as a window's group
/// socket is, joined where `on` says, as zenoh's scouting socket is joined on every interface it
/// scouts on, the Hellos it sends to the group with `hops` for their hop limit, non-blocking. A
/// membership refused beside the first (an interface the first already holds, or one gone since it
/// was listed) is passed over, as upstream's scouting socket goes on past a join it is refused. A
/// socket bound to an IPv6 group of a link's own scope is of one zone, and hears the group on the
/// first alone.
#[cfg(feature = "host-multicast")]
pub fn bind_scout_answer<S: MulticastSocket>(
    group: IpAddr,
    port: u16,
    on: AnswerOn<'_>,
    hops: Option<u8>,
) -> Result<ScoutGroupSocket<S>, S::Error> {
    let (named, beside) = match on {
        AnswerOn::Named([first, rest @ ..]) => (Some(*first), rest),
        AnswerOn::Every(all) if group.is_ipv4() => (None, all),
        AnswerOn::Named([]) | AnswerOn::Every(_) => (None, &[][..]),
    };
    let plan = Plan::scouting(group, named);
    let joined = scout_joined::<S>(&plan, plan.scout_bind_addr(port), hops)?;
    for iface in beside {
        let _ = joined.socket.join_group(group, called(*iface));
    }
    Ok(joined)
}

/// The socket a scouting window asks `group` on `port` from by `interface`, non-blocking and every
/// option but its egress the system's. An IPv4 one is bound to the interface's address on a port
/// the system picks and leaves by it, as zenoh-pico's scout binds one; an IPv6 one is bound to the
/// wildcard, since an IPv6 address may need a scope to be bound to, and leaves by the interface's
/// index, or by the system's choice for index 0, as zenoh's scout makes one
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `let idx = zenoh_util::net::get_index_of_interface(IpAddr::V6(addr))?;`). An interface named by
/// an address of the other family than the group's is refused before a socket exists.
#[cfg(feature = "host-multicast")]
pub fn bind_scout_asker<S: MulticastSocket>(
    group: IpAddr,
    port: u16,
    interface: MulticastInterface,
) -> Result<Bound<S>, MulticastError<S::Error>> {
    if interface.address.is_ipv6() != group.is_ipv6() {
        return Err(PlanError::IfaceFamily.into());
    }
    let (local, egress) = match called(interface) {
        GroupInterface::Index(index) => (
            unspecified_like(group),
            (index != 0).then_some(GroupInterface::Index(index)),
        ),
        by_address => (interface.address, Some(by_address)),
    };
    let plan = Plan {
        local: SocketAddr::new(local, 0),
        egress,
        ..Plan::unpinned(group)
    };
    sent_from::<S>(&plan, Loopback::OsDefault, None, port).map_err(MulticastError::Socket)
}

/// The send socket of `plan`: bound to the address the plan laid, leaving by the plan's egress or
/// by the interface the system's routing picks, the loopback policy and the hop limit `hops`
/// applied, aimed at the group on `port`. A send that finds no room on it returns, so an interface
/// that takes nothing holds no sender in the kernel, where nothing bounds the wait. The one body a
/// link's sender and a scouting window's asker are made by.
fn sent_from<S: MulticastSocket>(
    plan: &Plan<'_>,
    loopback: Loopback,
    hops: Option<u8>,
    port: u16,
) -> Result<Bound<S>, S::Error> {
    let socket = S::bind(&(), plan.local)?;
    match plan.egress {
        Some(egress) => socket.set_multicast_interface(egress)?,
        None => socket.send_by_routing()?,
    }
    Plan::loop_back(&socket, loopback)?;
    if let Some(hops) = hops {
        socket.set_multicast_hops(hops)?;
    }
    socket.make_nonblocking()?;
    Ok(Bound {
        socket,
        peer: plan.peer(port),
    })
}

/// Mark what `socket` sends with the traffic class `dscp` (`#dscp=`), as written. A platform
/// whose socket of this family has no such option warns and sends unmarked, as upstream does.
#[cfg(all(feature = "host-multicast", feature = "multicast-locator-keys"))]
fn mark_traffic_class<S: MulticastSocket>(socket: &S, dscp: u32) -> Result<(), S::Error> {
    if !socket.set_traffic_class(dscp)? {
        wz_session_core::diag_warn!(
            "{} DSCP is unsupported on this platform",
            if socket.local().is_ipv4() {
                "IPv4"
            } else {
                "IPv6"
            }
        );
    }
    Ok(())
}

/// One group joined on the host's sockets: a session's [`GroupTransport`]. The joined socket is
/// read by the receive half ([`HostGroupReceive`]), made beside this one by the join
/// (`HostGroupTransport::halves`) and held apart from the send socket the group's senders share.
/// `L` is the buffer the session lends that half ([`GroupRx`]).
#[cfg(feature = "host-multicast")]
pub struct HostGroupTransport<S: MulticastSocket, L: RxBytes = ByteBuf> {
    /// The socket every datagram is sent from, `None` once the session has released the link.
    write: Option<S>,
    /// The group and its port, where every datagram is sent.
    group: SocketAddr,
    /// The group's carrier, which the receive half holds too, wherever it is taken.
    carrier: Carrier,
    /// The buffer of the receive half, which names that half's type.
    receive: PhantomData<fn() -> L>,
}

/// Whether a group's link still carries: the one state its send half and its receive half answer
/// by, shared by the two wherever the receive half is held (`HostGroupTransport::halves`), so a
/// send the socket refused for good ends the group for the reader that steps it. An interface that
/// went away leaves the joined socket silent on a POSIX kernel and refuses the next send, which
/// loses the datagram alone (`crate::datagram_loss::of_group_send`): the reader then asks what
/// became of the interface, and the group ends where it is another by now
/// (`GroupReceive::look_at_interface`). Upstream's link ends at a failed write as at a failed read
/// (`io/zenoh-transport/src/multicast/link.rs` @ `tracing::debug!("TX task failed: {}", e);`).
#[cfg(feature = "host-multicast")]
#[derive(Clone)]
struct Carrier(CarrierHold);

/// What a group's two halves share ([`Carrier`]).
#[cfg(feature = "host-multicast")]
struct Carried {
    /// Whether the link carries.
    up: AtomicBool,
    /// The number of the group's send socket.
    sender: SenderNumber,
}

wz_runtime_coop::with_heap_link_seams! {
/// The number of a group's send socket, by which the receive half puts another in its place
/// ([`MulticastSocket::take_number`]) or has it leave by its interface again
/// (`MulticastSocket::leave_by`); `None` for a socket of no host.
#[cfg(feature = "host-multicast")]
type SenderNumber = Option<crate::group::SocketNumber>;

/// How each of a group's two halves holds what they share.
#[cfg(feature = "host-multicast")]
type CarrierHold = wz_runtime_coop::kept::Shared<Carried>;
}

wz_runtime_coop::without_heap_link_seams! {
/// See the heap profile's form: a build that makes no half that receives opens none again.
#[cfg(feature = "host-multicast")]
type SenderNumber = PhantomData<()>;

/// See the heap profile's form: none is made here.
#[cfg(feature = "host-multicast")]
type CarrierHold = &'static Carried;
}

#[cfg(feature = "host-multicast")]
impl Carrier {
    // Made where the two halves are, in the heap profile alone.
    wz_runtime_coop::with_heap_link_seams! {
        /// The carrier of a group just joined, sent to by the socket of the number `sender`, or the
        /// heap's refusal of the memory the halves share.
        fn up(sender: SenderNumber) -> Result<Self, wz_session_core::link::HeapRefused> {
            CarrierHold::try_boxed(Carried {
                up: AtomicBool::new(true),
                sender,
            })
            .map(Self)
            .map_err(|_| wz_session_core::link::HeapRefused)
        }

        /// The number of the group's send socket ([`SenderNumber`]).
        fn sender(&self) -> SenderNumber {
            self.0.sender
        }
    }

    // Relaxed: the state orders nothing else; a step that reads it a step late ends the group then.
    fn is_up(&self) -> bool {
        self.0.up.load(Ordering::Relaxed)
    }

    fn fail(&self) {
        self.0.up.store(false, Ordering::Relaxed);
    }
}

/// The receive half of a group joined on the host's sockets: the joined socket, the buffer each
/// datagram is read into, and the datagram it lent and was asked to keep.
#[cfg(feature = "host-multicast")]
pub struct HostGroupReceive<S: MulticastSocket, L: RxBytes = ByteBuf> {
    /// The joined socket the group is read on, `None` once the session has released the link; of a
    /// link of several groups, the one the next receive begins at.
    read: ManuallyDrop<Option<S>>,
    /// The joined sockets of the link's other groups, where each has its own.
    beside: Beside<S>,
    /// The address the group's own send socket sends from: what it sends comes back on the joined
    /// socket while the loopback is on, the system's default, and is dropped on receipt.
    own: SocketAddr,
    /// The datagrams kept, by where they were sent, and how many were dropped.
    keeping: Keeping,
    /// What each datagram is read into: a buffer the session lent, or the half's own, cut into
    /// `slots` slots of a datagram each.
    rx: ManuallyDrop<GroupRx<Vec<u8>, L>>,
    /// The slots `rx` is cut into, each as long as the group's batch: more than one where the
    /// joiner gave a buffer of a burst ([`GROUP_RX_SLOTS`]), which a host whose sockets take
    /// several datagrams in one call ([`MulticastSocket::RECEIVES_BURSTS`]) reads at once.
    #[cfg(feature = "group-rx-burst")]
    slots: usize,
    /// What the last burst of the joined socket took and the half has not lent yet.
    #[cfg(feature = "group-rx-burst")]
    burst: Burst,
    /// The datagram that lies in `rx` until the socket is read into it again: the one the last
    /// receive lent, or one kept.
    held: Option<Held>,
    /// Whether the next receive lends `held`: one asked to be kept ([`GroupTransport::keep`]), or
    /// read ahead of that receive.
    kept: bool,
    /// The group's carrier, which a failed receive of the joined socket ends, as a send its
    /// transport's socket refused for good does.
    carrier: Carrier,
    /// Whether a receive that passes no flag waits on the joined socket, up to its receive timeout:
    /// made so where the socket can be given a time to wait for.
    waits: bool,
    /// The receive timeout last set on the joined socket, in milliseconds; 0 where none was, which no
    /// wait arms.
    armed_ms: c_int,
    /// What the link was laid on, which the host is asked of again.
    stands: StandsOn,
    /// The host's notices of its interfaces, on one that gives them, for a link that stands on one:
    /// what a wait for the group's input waits on beside it. Never `None` for a link of several
    /// joined sockets, which are waited on by it together.
    notices: Option<Notices>,
    /// How long no datagram of a member came, in microseconds as far as the half's waits tell; 0
    /// from a datagram until the socket is found empty.
    quiet_us: u32,
    /// Whether a notice came that the interface was not asked for since.
    changed: bool,
}

/// A datagram a group's receive half read, where it lies in the half's buffer: its length and
/// source, from the buffer's start, where the half reads a datagram a call.
#[cfg(all(feature = "host-multicast", not(feature = "group-rx-burst")))]
type Held = (usize, SocketAddr);

/// A datagram a group's receive half read, where it lies in the half's buffer: `len` bytes from
/// `at`, sent from `from`.
#[cfg(feature = "group-rx-burst")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    at: usize,
    len: usize,
    from: SocketAddr,
}

/// The datagrams one receive of a group's joined socket took at once
/// ([`MulticastSocket::recv_burst`]), by the slot each lies in: the length and source of each a
/// member sent, `None` for one the reader drops (cut, another group's, the group's own), and the
/// next slot to lend. Lent in the order the socket took them, one a receive.
#[cfg(feature = "group-rx-burst")]
struct Burst {
    taken: [Option<(usize, SocketAddr)>; GROUP_RX_SLOTS],
    filled: usize,
    next: usize,
}

#[cfg(feature = "group-rx-burst")]
impl Burst {
    wz_runtime_coop::with_heap_link_seams! {
        /// A burst that holds nothing.
        const EMPTY: Self = Self {
            taken: [None; GROUP_RX_SLOTS],
            filled: 0,
            next: 0,
        };
    }

    /// The next datagram of the burst a member sent, in slots of `width` bytes, past those the
    /// reader drops; `None` once the burst is lent whole.
    fn next(&mut self, width: usize) -> Option<Held> {
        while self.next < self.filled {
            let slot = self.next;
            self.next += 1;
            if let Some(&Some((len, from))) = self.taken.get(slot) {
                return Some(Held {
                    at: slot.saturating_mul(width),
                    len,
                    from,
                });
            }
        }
        None
    }

    // Read where the half tells that it holds input (`GroupReceive::holds_input`), a seam of the
    // heap profile alone.
    wz_runtime_coop::with_heap_link_seams! {
        /// Whether a datagram of the burst a member sent is still to be lent.
        fn holds(&self) -> bool {
            self.taken
                .get(self.next..self.filled)
                .is_some_and(|rest| rest.iter().any(Option::is_some))
        }
    }

    /// Take a burst of `socket` into `buf`, cut into slots of `width` bytes, judging each
    /// datagram by `keeping` and dropping what `own` sent; `wait` as
    /// [`MulticastSocket::recv_burst`]'s. How many datagrams it took, those dropped among them:
    /// 0 when none was queued. Out of line: the one body every receive of the half reads by.
    #[inline(never)]
    fn fill<S: MulticastSocket>(
        &mut self,
        keeping: &mut Keeping,
        socket: &mut S,
        buf: &mut [u8],
        width: usize,
        own: SocketAddr,
        wait: bool,
    ) -> Result<usize, S::Error> {
        // Slots past `filled` are never read: only the ones this burst takes are written.
        self.filled = 0;
        self.next = 0;
        let slots = &mut self.taken;
        let told = keeping.judges::<S>();
        let taken = socket.recv_burst(buf, width, wait, told, |at, arrival| {
            if let Some(slot) = slots.get_mut(at) {
                *slot = (keeping.keeps(&arrival) && !sent_by_own(own, arrival.from))
                    .then_some((arrival.len, arrival.from));
            }
        })?;
        self.filled = taken.min(GROUP_RX_SLOTS);
        Ok(taken)
    }
}

/// How much longer than the time left a joined socket's armed receive timeout may be and still be
/// kept: a millisecond, the finest tick a host runs a socket's receive timeout on (Linux counts
/// `SO_RCVTIMEO` in jiffies of 1 ms at the finest, Windows ends it at an interrupt of its timer, 1 ms
/// at the finest a program asks for). A wait so armed ends at most a tick past the read's deadline,
/// as the rounding of the time left up to whole milliseconds already lets it.
#[cfg(feature = "host-multicast")]
const RECEIVE_TIMEOUT_SLACK_MS: c_int = 1;

/// Whether a receive that is to wait `ms` milliseconds arms the socket's timeout again over
/// `armed`, the one last set: where none was (0), where the armed one would end the wait with time
/// left (a wake and a turn of the read for nothing), and where it would end it later than the time
/// left by more than `RECEIVE_TIMEOUT_SLACK_MS`.
#[cfg(feature = "host-multicast")]
fn arms_again(armed: c_int, ms: c_int) -> bool {
    ms > armed || armed - ms > RECEIVE_TIMEOUT_SLACK_MS
}

#[cfg(feature = "host-multicast")]
impl<S: MulticastSocket, L: RxBytes> HostGroupTransport<S, L> {
    /// What a refused send of its socket made of the datagram, read by the one table of refused
    /// datagram sends: one that loses the datagram alone (no room, too long, a route or an interface
    /// that is not there now) leaves the group as it was, and one of a socket that has ended ends
    /// its link.
    fn refused(&self, error: &S::Error) -> GroupSend {
        let made = GroupSend::from(S::lost_datagram(error));
        if made == GroupSend::Lost {
            wz_session_core::diag_warn!(
                "group {}: its socket refused a send for good, which ends the link: {}",
                AddrText(self.group),
                CallText(*error)
            );
            self.carrier.fail();
        }
        made
    }

    /// The group and port this transport sends to.
    pub fn group(&self) -> SocketAddr {
        self.group
    }
}

// One body for every holder's drop: a transport, a split reader and a group's side each drop a
// receive half, and the socket's close and the buffer's release inlined into each was most of their
// drop glue.
#[cfg(feature = "host-multicast")]
impl<S: MulticastSocket, L: RxBytes> Drop for HostGroupReceive<S, L> {
    #[inline(never)]
    fn drop(&mut self) {
        // Before the joined socket, to which a host may be telling one now.
        self.notices = None;
        // SAFETY: each is dropped once, here, and nothing reads it after.
        unsafe {
            ManuallyDrop::drop(&mut self.read);
            ManuallyDrop::drop(&mut self.rx);
        }
    }
}

#[cfg(feature = "host-multicast")]
impl<S: MulticastSocket, L: RxBytes> HostGroupReceive<S, L> {
    /// A receive of the joined socket failed with `error`: the group's link ends.
    // Out of line: the note's text is written in its frame, not under the receive that waits.
    #[cold]
    #[inline(never)]
    fn failed_receive(&self, error: &S::Error) {
        wz_session_core::diag_warn!(
            "the group on port {}: its socket failed a receive: {}",
            self.read.as_ref().map_or(0, |read| read.local().port()),
            CallText(*error)
        );
        self.carrier.fail();
    }
}

/// How long a joined socket is waited on in its own receive after the last datagram of a member,
/// the kernel's notices of its interfaces not looked at: a group whose interface went hears nothing
/// from then on, so its notice is found this much later at most, and a group that hears its members
/// spends no call on them.
#[cfg(feature = "host-multicast")]
const QUIET_MS: c_int = 50;

/// How a wait of a group's receive half goes on ([`HostGroupReceive::waits_for`]).
#[cfg(feature = "host-multicast")]
enum Awaited {
    /// In the receive, for the whole time asked for.
    Whole,
    /// In the receive, for a part of it.
    Part,
    /// No more: the joined socket holds input.
    Input,
}

#[cfg(feature = "host-multicast")]
impl<S: MulticastSocket, L: RxBytes> HostGroupReceive<S, L> {
    /// Wait for at most `timeout_us` past `since_us`, the caller's reading of the clock `now_us`
    /// reads, for a datagram a member sent, past those the group's own send socket sent, and keep it
    /// for the next receive to lend: `true` once one is kept. The wait is the joined socket's receive
    /// while its members are heard, and past [`QUIET_MS`] of silence one for its input and the
    /// host's notices together, which ends at a notice (`Self::changed`). The clock is read only after
    /// a datagram the reader drops and where the wait went in parts. The socket's timeout is set in
    /// whole milliseconds, again only when what is left of the time is longer than the armed one or
    /// shorter by more than a tick of the host's timer (`arms_again`), so a stream of datagrams
    /// sets it once every two milliseconds of a read's wait and not at each millisecond that
    /// passes. A half whose socket's receive does not wait waits for nothing.
    pub fn await_member(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        if self.kept {
            return true;
        }
        if !self.waits || self.read.is_none() {
            return false;
        }
        #[cfg(feature = "group-rx-burst")]
        if self.holds_next_of_burst() {
            self.kept = true;
            return true;
        }
        let deadline_us = since_us.saturating_add(timeout_us);
        let mut left_us = timeout_us;
        loop {
            let ms = c_int::try_from(left_us.div_ceil(1000)).unwrap_or(c_int::MAX);
            if ms == 0 {
                return false;
            }
            let Some(awaited) = self.waits_for(ms) else {
                return false;
            };
            match self.read_socket(!matches!(awaited, Awaited::Input)) {
                SocketRead::Member => {
                    self.kept = true;
                    return true;
                }
                SocketRead::Failed => return false,
                // The time ran out, or a signal cut the wait short: the read goes on.
                SocketRead::Nothing if matches!(awaited, Awaited::Whole) => {
                    self.is_quiet_for(left_us);
                    return false;
                }
                SocketRead::Dropped | SocketRead::Nothing => {
                    let left = deadline_us.saturating_sub(now_us());
                    self.is_quiet_for(left_us.saturating_sub(left));
                    left_us = left;
                }
            }
        }
    }

    /// Have the next read of the joined socket wait for at most `ms`, or wait here for as long where
    /// the group is quiet and the host gives notices: how the read goes on, `None` where the wait
    /// ended with no input to read.
    fn waits_for(&mut self, ms: c_int) -> Option<Awaited> {
        let part = match self.notices.as_mut().filter(|_| Notices::WAITED_FOR) {
            // No one socket's receive waits for several.
            Some(notices)
                if !self.beside.is_none() || self.quiet_us >= QUIET_MS.unsigned_abs() * 1_000 =>
            {
                let (noticed, input) = notices.wait(ms);
                self.changed |= noticed;
                // Input that came with a notice waits in the socket for the look the notice asks for.
                return (input && !noticed).then_some(Awaited::Input);
            }
            Some(_) => ms.min(QUIET_MS),
            None => ms,
        };
        if arms_again(self.armed_ms, part) {
            if !(self.read.as_ref()).is_some_and(|socket| socket.set_receive_timeout(part)) {
                return None;
            }
            self.armed_ms = part;
        }
        Some(if part == ms {
            Awaited::Whole
        } else {
            Awaited::Part
        })
    }

    /// `us` more passed with no datagram of a member.
    fn is_quiet_for(&mut self, us: u64) {
        let us = u32::try_from(us).unwrap_or(u32::MAX);
        self.quiet_us = self.quiet_us.saturating_add(us);
    }

    /// A read that waited for nothing found the joined socket empty. The first after a datagram says
    /// that its burst is read out, and is asked nothing more where a notice keeps the wait ready
    /// until it is taken; one after it was made for something else, as a notice is.
    fn found_empty(&mut self) {
        let read_out = self.quiet_us == 0;
        self.quiet_us = self.quiet_us.max(1);
        if Notices::WAITED_FOR && read_out {
            return;
        }
        if self.notices.as_mut().is_some_and(Notices::came) {
            self.changed = true;
        }
    }

    /// Read the joined socket once into the buffer, waiting for the socket's receive timeout where
    /// `wait`, a member's datagram held there (`Self::held`), and note how long the group is quiet. Of
    /// several joined sockets, the first that holds one from the socket after the last one read, so a
    /// group that is never quiet keeps none of the others waiting.
    fn read_socket(&mut self, wait: bool) -> SocketRead {
        let mut read = self.receive(wait);
        for _ in 0..self.beside.len() {
            if !matches!(read, SocketRead::Nothing) {
                break;
            }
            self.beside.turn(&mut self.read);
            read = self.receive(false);
        }
        if !matches!(read, SocketRead::Nothing) {
            self.beside.turn(&mut self.read);
        }
        match read {
            SocketRead::Member => self.quiet_us = 0,
            SocketRead::Dropped if !wait => self.quiet_us = 0,
            SocketRead::Nothing if !wait => self.found_empty(),
            SocketRead::Dropped | SocketRead::Nothing | SocketRead::Failed => {}
        }
        read
    }

    /// Read the joined socket once, without waiting, after a wait found it ready: a datagram the
    /// group's own send socket sent is dropped with no receive after it, and a member's is kept for
    /// the next receive to lend. A datagram already kept is not read past, nor is one a burst took
    /// that is still to be lent, which is kept instead. Nothing of the session is needed, so a
    /// reader makes it before it takes the session, and takes it only for a member's datagram:
    /// where the host loops a publish back to the joined socket, the own datagram the publish
    /// queued wakes the reader into this receive alone. A failed receive is recorded as the step's
    /// receive records one.
    pub fn read_once(&mut self) -> ReadyRead {
        if self.kept {
            return ReadyRead::Kept;
        }
        #[cfg(feature = "group-rx-burst")]
        if self.holds_next_of_burst() {
            self.kept = true;
            return ReadyRead::Kept;
        }
        match self.read_socket(false) {
            SocketRead::Member => {
                self.kept = true;
                ReadyRead::Kept
            }
            SocketRead::Dropped | SocketRead::Nothing => ReadyRead::Nothing,
            SocketRead::Failed => ReadyRead::Unread,
        }
    }
}

/// What one read of a group's joined socket came to (`HostGroupReceive::read_socket`).
#[cfg(feature = "host-multicast")]
#[derive(Clone, Copy)]
enum SocketRead {
    /// A member's datagram, which the half holds (`HostGroupReceive::held`).
    Member,
    /// Only what the reader drops.
    Dropped,
    /// Nothing queued, or the time ran out.
    Nothing,
    /// The receive failed, which ended the link, or the half was released.
    Failed,
}

// A build without `group-rx-burst` reads a datagram a call into the whole buffer, the one body
// zenoh-pico's group read is.
#[cfg(all(feature = "host-multicast", not(feature = "group-rx-burst")))]
impl<S: MulticastSocket, L: RxBytes> HostGroupReceive<S, L> {
    /// One receive of the joined socket (`Self::read_socket`): a datagram the group's own send
    /// socket sent, one cut to the buffer and one sent to another group are told apart from a
    /// member's, as zenoh-pico's link drops its own too, and a receive that failed ends the group's
    /// link.
    // Out of line: the wait, the read after a wait and the step's receive are this one body, each
    // of which carried the judgement of the datagram and of the failure.
    #[inline(never)]
    fn receive(&mut self, wait: bool) -> SocketRead {
        let Some(socket) = &mut *self.read else {
            return SocketRead::Failed;
        };
        let buf = self.rx.as_mut_slice();
        let got = if wait {
            self.keeping.recv_waiting(socket, buf)
        } else {
            self.keeping.try_recv(socket, buf)
        };
        match got {
            Ok(Some(got))
                if got.cut || self.keeping.dropped() || sent_by_own(self.own, got.from) =>
            {
                // The buffer no longer holds what the last receive lent.
                self.held = None;
                SocketRead::Dropped
            }
            Ok(Some(got)) => {
                self.held = Some((got.len, got.from));
                SocketRead::Member
            }
            // Nothing queued, the time ran out, or a signal cut the read short.
            Ok(None) => SocketRead::Nothing,
            Err(e) => {
                self.failed_receive(&e);
                SocketRead::Failed
            }
        }
    }

    // The receive that lends it is a seam of the heap profile alone.
    wz_runtime_coop::with_heap_link_seams! {
        /// The datagram the half holds, where it lies in the buffer, and who sent it.
        fn lent(&self) -> Option<(&[u8], SocketAddr)> {
            let (len, from) = self.held?;
            Some((self.rx.as_slice().get(..len).unwrap_or_default(), from))
        }
    }
}

// A build with `group-rx-burst` reads, on a host whose sockets take several datagrams in one call,
// a burst of them into the buffer's slots and lends it one a receive.
#[cfg(feature = "group-rx-burst")]
impl<S: MulticastSocket, L: RxBytes> HostGroupReceive<S, L> {
    /// The bytes of each slot of the half's buffer: the whole buffer where it is one slot.
    fn width(&self) -> usize {
        self.rx.as_slice().len() / self.slots
    }

    /// Hold the next datagram a member sent of the burst the last read took, not lent yet: whether
    /// there is one, as there is none on a host whose sockets read a datagram a call.
    fn holds_next_of_burst(&mut self) -> bool {
        if !S::RECEIVES_BURSTS {
            return false;
        }
        let width = self.width();
        let next = self.burst.next(width);
        if next.is_some() {
            self.held = next;
        }
        next.is_some()
    }

    /// One receive of the joined socket (`Self::read_socket`): a burst and the first datagram of it a
    /// member sent ([`Burst::fill`]) on a host whose sockets take several in one call, one datagram
    /// elsewhere. What the reader drops is cut, another group's, or the group's own, and a receive
    /// that failed ends the group's link.
    // Out of line: the wait, the read after a wait and the step's receive are this one body.
    #[inline(never)]
    fn receive(&mut self, wait: bool) -> SocketRead {
        let width = self.width();
        let Some(socket) = &mut *self.read else {
            return SocketRead::Failed;
        };
        let read = if S::RECEIVES_BURSTS {
            let taken = self.burst.fill(
                &mut self.keeping,
                socket,
                self.rx.as_mut_slice(),
                width,
                self.own,
                wait,
            );
            taken.map(|taken| (taken != 0).then(|| self.burst.next(width)))
        } else {
            let got = if wait {
                (self.keeping).recv_waiting(socket, self.rx.as_mut_slice())
            } else {
                self.keeping.try_recv(socket, self.rx.as_mut_slice())
            };
            got.map(|got| got.map(|got| self.member(got)))
        };
        match read {
            Ok(Some(member)) => {
                // The buffer no longer holds what the last receive lent.
                self.held = member;
                if member.is_some() {
                    SocketRead::Member
                } else {
                    SocketRead::Dropped
                }
            }
            // Nothing queued, the time ran out, or a signal cut the read short.
            Ok(None) => SocketRead::Nothing,
            Err(e) => {
                self.failed_receive(&e);
                SocketRead::Failed
            }
        }
    }

    /// The datagram `got` tells of as it lies at the start of the buffer, `None` where the reader
    /// drops it: cut to the buffer, another group's, or the group's own.
    fn member(&self, got: Received) -> Option<Held> {
        (!got.cut && !self.keeping.dropped() && !sent_by_own(self.own, got.from)).then_some(Held {
            at: 0,
            len: got.len,
            from: got.from,
        })
    }

    // The receive that lends it is a seam of the heap profile alone.
    wz_runtime_coop::with_heap_link_seams! {
        /// The datagram the half holds, where it lies in the buffer, and who sent it.
        fn lent(&self) -> Option<(&[u8], SocketAddr)> {
            let held = self.held?;
            let bytes = self
                .rx
                .as_slice()
                .get(held.at..held.at.saturating_add(held.len));
            Some((bytes.unwrap_or_default(), held.from))
        }
    }
}

#[cfg(feature = "host-multicast")]
impl<S: MulticastSocket + 'static, L: RxBytes> GroupTransport for HostGroupTransport<S, L> {
    fn open(&mut self) -> bool {
        self.write.is_some()
    }

    // Out of line: each holder of a group's transport inlined the close of its socket.
    #[inline(never)]
    fn close(&mut self) {
        self.write = None;
    }

    // The engine waits, on its links and its groups at once, and steps a group at its tick: there
    // is nothing for the group to wait for here.
    fn service(&self) {}

    /// A host has no carrier to read here; what ends a group is its joined socket failing.
    fn carrier_up(&self) -> bool {
        self.carrier.is_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        // Best-effort, as a multicast send is: the next beacon or retransmission is the retry. A
        // send refused for good ends the link all the same.
        if let Some(socket) = &self.write {
            if let Err(e) = socket.send_to(self.group, datagram) {
                let _ = self.refused(&e);
            }
        }
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        let Some(socket) = &self.write else {
            return GroupSend::Failed;
        };
        let Err(e) = socket.send_to(self.group, datagram) else {
            return GroupSend::Sent;
        };
        let made = self.refused(&e);
        if made == GroupSend::Failed {
            wz_session_core::diag_warn!(
                "group {}: its socket failed a send: {}",
                AddrText(self.group),
                CallText(e)
            );
        }
        made
    }

    // A sleep of the host, which a paced group's sender waits out its gap with.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        crate::hold_for(timeout_us)
    }

    fn wait_for_room(&self, timeout_us: u64) -> bool {
        match &self.write {
            Some(socket) => socket.wait_writable(timeout_us),
            // Released: the send that follows fails.
            None => true,
        }
    }

    wz_runtime_coop::with_heap_link_seams! {
        fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self.write.as_ref()?.room_wait()
        }
    }

    // The joined socket is the receive half's ([`HostGroupReceive`]).
    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        false
    }

    // The port is the joined socket's as bound, which a group named on port 0 was given.
    fn group_addr(&self) -> Option<SocketAddr> {
        Some(self.group)
    }

    // The socket every datagram is sent from, while the group holds it.
    fn source_addr(&self) -> Option<SocketAddr> {
        self.write
            .as_ref()
            .map(wz_runtime_coop::udp_link::DatagramSocket::local)
    }

    // The host's sockets share one walk of its NICs, which the send socket asks while the group
    // holds it; a group that let its link go cannot say.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.write
            .as_ref()
            .is_some_and(|socket| socket.interfaces_of(address, each))
    }
}

#[cfg(feature = "host-multicast")]
wz_runtime_coop::with_heap_link_seams! {
    impl<S: MulticastSocket + 'static, L: RxBytes> wz_runtime_coop::group_transport::SplitGroup
        for HostGroupTransport<S, L>
    {
        type Receive = HostGroupReceive<S, L>;
    }

    impl<S: MulticastSocket + 'static, L: RxBytes> wz_runtime_coop::group_transport::GroupSocket<S>
        for HostGroupTransport<S, L>
    {
        // The socket returns at once, as the join made it ([`bind_link`]).
        fn open_link<O: wz_runtime_coop::group_transport::OverGroup<S>>(
            self,
            over: O,
        ) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
            use wz_session_core::transport_refusal::LinkOpenError;
            over.stack(self.write.ok_or(LinkOpenError::Unsupported)?, self.group)
        }
    }

    /// Whether a receive of the joined socket `read` waits, asked to.
    fn waits_in_receive<S: MulticastSocket>(read: &S) -> bool {
        S::CAN_SET_RECEIVE_TIMEOUT && read.make_receive_wait()
    }

    impl<S: MulticastSocket + 'static, L: RxBytes> HostGroupTransport<S, L> {
        /// The two halves of the group `link` joined ([`bind_link`]), as a session's joiner hands
        /// them, receiving into `rx`, the buffer the session lent or one of the half's own, cut into
        /// `slots` slots of a datagram each ([`crate::group::GROUP_RX_SLOTS`]). Refused where the
        /// heap has no room for what the halves share, or the host none for the set several joined
        /// sockets are waited on by, every socket of the link closed.
        pub fn laid(
            link: LinkSockets<S>,
            rx: GroupRx<Vec<u8>, L>,
            slots: usize,
        ) -> Result<
            wz_runtime_coop::group_transport::GroupHalves<Self>,
            wz_session_core::transport_refusal::LinkOpenError,
        > {
            use wz_session_core::transport_refusal::LinkOpenError;
            let mut halves =
                Self::halves(link.read, link.write, link.group, rx, slots, link.destinations)
                    .map_err(|_| LinkOpenError::NoMemory)?;
            halves.receive.beside = link.beside;
            if !halves.receive.stand_on(link.stands) {
                return Err(LinkOpenError::Exhausted);
            }
            Ok(halves)
        }

        /// The group `group` (its address and port) as a session's joiner hands it, its two halves
        /// apart: the transport sends from `write`, and the half reads `read`, the two sockets
        /// [`bind_link`] makes, keeping the datagrams `destinations` keeps. The half's reader is
        /// its own, so the joined socket's receive waits in it where the socket can be given a
        /// time to wait for. `rx` is the buffer the session lent or one of the half's own, taken
        /// before the sockets are bound, so a buffer the heap refuses refuses the join with no
        /// socket made; it is cut into `slots` slots of a datagram each, which a host whose sockets
        /// take several datagrams in one call reads at once ([`crate::group::GROUP_RX_SLOTS`]), and
        /// a datagram longer than its slot is told cut by the socket and dropped unread. Each half
        /// is made where the result holds it: a half made apart and moved in is a copy of the whole
        /// receive state. Refused where the heap had no room for what the two halves share, both
        /// sockets closed.
        pub(crate) fn halves(
            read: S,
            write: S,
            group: SocketAddr,
            rx: GroupRx<Vec<u8>, L>,
            slots: usize,
            destinations: Destinations,
        ) -> Result<
            wz_runtime_coop::group_transport::GroupHalves<Self>,
            wz_session_core::link::HeapRefused,
        > {
            let own = write.local();
            let waits = waits_in_receive(&read);
            let carrier = Carrier::up(write.number())?;
            Ok(wz_runtime_coop::group_transport::GroupHalves {
                receive: HostGroupReceive::of(
                    read,
                    own,
                    (rx, slots),
                    destinations,
                    carrier.clone(),
                    waits,
                ),
                transport: Self {
                    write: Some(write),
                    group,
                    carrier,
                    receive: PhantomData,
                },
            })
        }
    }

    impl<S: MulticastSocket, L: RxBytes> HostGroupReceive<S, L> {
        /// The half that reads `read`, joined to its group, into the buffer `rx` names, cut into
        /// the slots it names (one at the least), dropping what `own`, the group's send socket,
        /// sent and what `destinations` does not keep, by the group's carrier `carrier`, its
        /// receive waiting on the joined socket where `waits`.
        fn of(
            read: S,
            own: SocketAddr,
            (rx, slots): (GroupRx<Vec<u8>, L>, usize),
            destinations: Destinations,
            carrier: Carrier,
            waits: bool,
        ) -> Self {
            // A half that reads a datagram a call reads it into the whole buffer, its one slot.
            #[cfg(not(feature = "group-rx-burst"))]
            let _ = slots;
            Self {
                read: ManuallyDrop::new(Some(read)),
                beside: Beside::NONE,
                own,
                keeping: Keeping::of(destinations),
                rx: ManuallyDrop::new(rx),
                #[cfg(feature = "group-rx-burst")]
                slots: slots.max(1),
                #[cfg(feature = "group-rx-burst")]
                burst: Burst::EMPTY,
                held: None,
                kept: false,
                carrier,
                waits,
                armed_ms: 0,
                stands: None,
                notices: None,
                quiet_us: 0,
                changed: false,
            }
        }

        /// The half as that of a link laid on `stands` ([`LinkSockets::stands`]), which the host is
        /// asked of again while the link runs, by the notices the host gives of its interfaces too.
        /// Whether its joined sockets are waited on, as several are by one set the host may refuse.
        fn stand_on(&mut self, stands: StandsOn) -> bool {
            self.stands = stands;
            let joined = self.read.as_ref().and_then(|read| read.input_wait());
            #[cfg(any(target_os = "linux", target_os = "android"))]
            let beside = |joined| Notices::beside(joined, stands.is_some(), self.beside.is_none());
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            let beside = |joined| stands.and_then(|_| Notices::beside(joined));
            self.notices = joined.and_then(beside);
            self.waits_on_all()
        }

        /// Have the wait of the half's input name the joined sockets of the link's other groups too:
        /// whether it names each.
        fn waits_on_all(&self) -> bool {
            self.beside.each().all(|read| {
                (self.notices.as_ref().zip(read.input_wait()))
                    .is_some_and(|(notices, joined)| notices.holds(joined))
            })
        }

        /// Lay the link of `group` again on the interface a join now stands on, under what it was
        /// laid under: both of its sockets opened as the join opens them (`bind_link`) and put in the
        /// places of the old, which are closed, so the link's sender and whoever waits on the half
        /// go on by the numbers they hold. The address the link sends from now; `None` where the host
        /// refused a socket, or puts none in the place of another, which leaves the half to be let
        /// go of.
        #[cold]
        #[inline(never)]
        fn lay_again(&mut self, group: &UdpGroup, loopback: Loopback) -> Option<SocketAddr> {
            if !S::TAKES_NUMBERS {
                return None;
            }
            let sender = self.carrier.sender()?;
            let read = self.read.as_ref()?;
            let number = read.number()?;
            // The locator is the one the policy of an interface named let be laid.
            let cfg = SocketConfig::of_group(group, false, loopback);
            let link = bind_link::<S>(group.group().ip(), read.local().port(), &cfg).ok()?;
            let own = link.write.local();
            let waits = waits_in_receive(&link.read);
            // SAFETY: the half holds its joined socket open here, and the send socket is the link's,
            // which its session keeps for as long as it asks this half.
            if !unsafe { link.write.take_number(sender) && link.read.take_number(number) }
                || !self.beside.is_replaced_by(link.beside)
            {
                return None;
            }
            // The kernel let go of the old sockets' places beside the notices with those sockets.
            let joined = self.read.as_ref().and_then(|read| read.input_wait());
            if let (Some(notices), Some(joined)) = (&self.notices, joined) {
                if !notices.holds(joined) {
                    return None;
                }
            }
            if !self.waits_on_all() {
                return None;
            }
            self.own = own;
            self.keeping.destinations = link.destinations;
            self.waits = waits;
            self.armed_ms = 0;
            self.stands = link.stands;
            Some(own)
        }

        /// Ask for the memberships of `group` and the interface the link leaves by again, on the
        /// sockets the link has, by the calls that made them: an interface taken off and put back
        /// took both with it, and one that stood while its address was away kept them, which the
        /// system says of a membership and which leaves the other as it was.
        #[cfg(any(windows, test))]
        #[cold]
        #[inline(never)]
        fn join_in_place(&self, group: &UdpGroup) -> Result<(), S::Error> {
            let (Some(stands), Some(read), Some(sender)) =
                (&self.stands, &*self.read, self.carrier.sender())
            else {
                return Err(S::interface_family());
            };
            let (on, by) = stands.interfaces(self.own.ip());
            for joined in core::iter::once(group.group().ip()).chain(group.joins().iter().copied())
            {
                match read.join_group(joined, on) {
                    Err(e) if !S::is_member_already(&e) => return Err(e),
                    Ok(()) | Err(_) => {}
                }
            }
            // SAFETY: the send socket is the link's, which its session keeps for as long as it asks
            // this half.
            unsafe { S::leave_by(sender, by) }
        }

        /// What the half comes to where its interface `stands` as told, asked by `look`: as it is
        /// there, laid again on another or ended with it, and a member in its group again on the
        /// sockets it has on one that returned.
        fn come_to(&mut self, stands: Standing, look: InterfaceLook<'_>) -> LookedAt {
            match stands {
                Standing::Here => return LookedAt::Stands,
                Standing::Away => return LookedAt::Away,
                Standing::Moved => {
                    let loopback = self.stands.map(|stands| stands.loopback);
                    let laid = (look.group.filter(|_| look.lays_again).zip(loopback))
                        .and_then(|(group, loopback)| self.lay_again(group, loopback));
                    if let Some(from) = laid {
                        return LookedAt::LaidAgain(from);
                    }
                }
                #[cfg(any(windows, test))]
                Standing::Returned => match look.group.map(|group| self.join_in_place(group)) {
                    Some(Ok(())) => return LookedAt::Returned,
                    Some(Err(e)) => wz_session_core::diag_warn!(
                        "the group is not joined again on the interface that returned: {}",
                        CallText(e)
                    ),
                    None => {}
                },
            }
            self.carrier.fail();
            LookedAt::Stands
        }
    }

    impl<S: MulticastSocket, L: RxBytes> wz_runtime_coop::group_transport::GroupReceive
        for HostGroupReceive<S, L>
    {
        // The one kept first, where it lies in the buffer still, then the next a burst took, then one
        // queued on the joined socket, past every datagram the group's own send socket sent.
        fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            let mut holds = core::mem::take(&mut self.kept);
            #[cfg(feature = "group-rx-burst")]
            {
                holds = holds || self.holds_next_of_burst();
            }
            while !holds {
                match self.read_socket(false) {
                    SocketRead::Member => holds = true,
                    SocketRead::Dropped => {}
                    // Nothing queued, or a signal cut the read short: the next step reads again.
                    SocketRead::Nothing | SocketRead::Failed => return false,
                }
            }
            let Some((bytes, from)) = self.lent() else {
                return false;
            };
            f(bytes, from);
            true
        }

        // The datagram lies in the receive buffer, which nothing writes until the next receive: a
        // datagram kept is lent again from where it lies, and costs no copy.
        fn keeps_input(&self) -> bool {
            true
        }

        fn keep(&mut self) {
            self.kept = self.held.is_some();
        }

        // A lent buffer is the session's, which holds what it reads there until it asks for the
        // next datagram; a buffer of the half's own is lent for the call.
        fn lends_until_next_receive(&self) -> bool {
            self.rx.is_lent()
        }

        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            let read = self.read.as_ref()?;
            (self.notices.as_ref())
                .and_then(Notices::wait_on)
                .or_else(|| read.input_wait())
        }

        fn interfaces_changed(&self) -> bool {
            self.changed
        }

        // A receive posted into the buffer that completed: the datagram lies there already. So do
        // those a burst took and the half has not lent, which no wait on the socket would see.
        fn holds_input(&self) -> bool {
            #[cfg(feature = "group-rx-burst")]
            if self.burst.holds() {
                return true;
            }
            S::COMPLETES_INTO_BUFFER
                && self.read.as_ref().is_some_and(|read| {
                    read.posted_read() == wz_runtime_coop::session_drive::PostedRead::Done
                })
        }

        fn failed(&self) -> bool {
            !self.carrier.is_up()
        }

        fn look_at_interface(&mut self, look: InterfaceLook<'_>) -> LookedAt {
            let iface = look.group.and_then(UdpGroup::iface);
            let own = self.own.ip();
            let told = core::mem::take(&mut self.changed) || look.refused;
            let Some(stands) = &mut self.stands else {
                return LookedAt::Stands;
            };
            let stands = stands.asked(told, |on| on.now(iface, own));
            self.come_to(stands, look)
        }

        fn awaits_input(&self) -> bool {
            self.waits && self.read.is_some()
        }

        fn await_input(
            &mut self,
            timeout_us: u64,
            since_us: u64,
            now_us: &mut dyn FnMut() -> u64,
        ) -> bool {
            self.await_member(timeout_us, since_us, now_us)
        }

        // Closing the joined socket is leaving the group: the host drops its memberships with it.
        fn close(&mut self) {
            // As the half's drop orders them.
            self.notices = None;
            *self.read = None;
            self.beside = Beside::NONE;
            self.held = None;
            self.kept = false;
            #[cfg(feature = "group-rx-burst")]
            {
                self.burst = Burst::EMPTY;
            }
        }
    }
}

#[cfg(all(test, feature = "group-destinations"))]
wz_runtime_coop::with_heap_link_seams! {
    use wz_runtime_coop::udp_link::UDP_RX_CAPACITY;

    /// The loopback a test's members on one host hear each other by: on where the build sets it, and
    /// the system's otherwise, which a POSIX host leaves on.
    #[cfg(feature = "multicast-loopback")]
    const HEARD_ON_THIS_HOST: Loopback = Loopback::On;
    /// See the form with `multicast-loopback`.
    #[cfg(not(feature = "multicast-loopback"))]
    const HEARD_ON_THIS_HOST: Loopback = Loopback::OsDefault;

    /// What two group links of one host, each joined to its own group on one shared port, receive
    /// ([`port_cross_talk`]).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct CrossTalk {
        /// The first link read the datagram sent to its own group.
        pub(crate) first_heard_its_own: bool,
        /// The first link read the datagram sent to the second's group.
        pub(crate) first_heard_the_other: bool,
        /// The second link read the datagram sent to its own group.
        pub(crate) second_heard_its_own: bool,
        /// The second link read the datagram sent to the first's group.
        pub(crate) second_heard_the_other: bool,
        /// How many datagrams the two links' readers dropped as another group's.
        pub(crate) dropped: u32,
    }

    /// Join `first` and `second` on one port as two group links of one host are joined
    /// ([`bind_link`]: the port shared and the first's the system's choice), send one datagram to each group from a third member's sender, and then a
    /// last one to each, which that group's link hears behind whatever the host handed it of the
    /// first two: what each link's reader was handed by then. `judged`: the links as a session
    /// opens them, each reader keeping its own group's datagrams by their destination; otherwise
    /// the CONTROL, the links as they were before destinations were read, which shows whether the
    /// host hands a link a group it did not join. `iface` is the `#iface=` value, or `None` for the
    /// interface routing chooses.
    pub(crate) fn port_cross_talk<S: MulticastSocket + 'static>(
        first: IpAddr,
        second: IpAddr,
        iface: Option<&str>,
        judged: bool,
    ) -> Result<CrossTalk, MulticastError<S::Error>> {
        use wz_host_test_support::stall::until;
        use wz_runtime_coop::group_transport::{GroupHalves, GroupReceive};
        let cfg = SocketConfig {
            iface,
            loopback: HEARD_ON_THIS_HOST,
            ..SocketConfig::default()
        };
        let link = |group, port| -> Result<_, MulticastError<S::Error>> {
            let sockets = if judged {
                bind_link::<S>(group, port, &cfg)
            } else {
                bind_link_told::<S>(group, port, &cfg, Told::Nothing)
            }?;
            let rx = GroupRx::lent_or_own(None, || alloc::vec![0; UDP_RX_CAPACITY]);
            Ok(HostGroupTransport::<S>::halves(
                sockets.read,
                sockets.write,
                sockets.group,
                rx,
                1,
                sockets.destinations,
            )
            .expect("the heap has room"))
        };
        let GroupHalves { transport: at, receive: mut a } = link(first, 0)?;
        let port = at.group().port();
        let GroupHalves { transport: _bt, receive: mut b } = link(second, port)?;
        // The sender is a member of neither link, so neither drops its datagrams as its own.
        let sender = bind_link_told::<S>(first, port, &cfg, Told::Nothing)?;
        for (group, payload) in [
            (first, &b"to-first"[..]),
            (second, &b"to-second"[..]),
            (first, &b"last-to-first"[..]),
            (second, &b"last-to-second"[..]),
        ] {
            sender
                .write
                .send_to(SocketAddr::new(group, port), payload)
                .map_err(MulticastError::Socket)?;
        }
        let mut talk = CrossTalk {
            first_heard_its_own: false,
            first_heard_the_other: false,
            second_heard_its_own: false,
            second_heard_the_other: false,
            dropped: 0,
        };
        let (mut first_ended, mut second_ended) = (false, false);
        until("the last datagram to each group", || {
            while a.recv_with(&mut |got, _| {
                talk.first_heard_its_own |= got == b"to-first";
                talk.first_heard_the_other |= got == b"to-second";
                first_ended |= got == b"last-to-first";
            }) {}
            while b.recv_with(&mut |got, _| {
                talk.second_heard_its_own |= got == b"to-second";
                talk.second_heard_the_other |= got == b"to-first";
                second_ended |= got == b"last-to-second";
            }) {}
            first_ended && second_ended
        });
        talk.dropped = a.keeping.foreign.saturating_add(b.keeping.foreign);
        Ok(talk)
    }

    /// What one group link read whose joined socket also holds the membership of another group on its
    /// port ([`foreign_membership`]).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct ForeignMembership {
        /// The link read the datagram sent to its own group.
        pub(crate) heard_its_own: bool,
        /// The link read the datagram sent to the other group.
        pub(crate) heard_the_other: bool,
        /// How many datagrams its reader dropped as another group's.
        pub(crate) dropped: u32,
    }

    /// A group link of `own` whose joined socket the host also joined to `other` on the same port,
    /// as a socket another program on the host shares can be: every host hands that socket
    /// `other`'s datagrams, whatever it does for a socket that did not join, so the destination
    /// check meets a foreign datagram on every host. One datagram is sent to `other` from a third
    /// member's sender and then one to `own`, which the link hears behind it, and the link is read
    /// until then. `judged`: the link keeps its own group's alone, by destination; otherwise the
    /// CONTROL, a reader that keeps everything.
    pub(crate) fn foreign_membership<S: MulticastSocket + 'static>(
        own: IpAddr,
        other: IpAddr,
        iface: Option<&str>,
        judged: bool,
    ) -> Result<ForeignMembership, MulticastError<S::Error>> {
        use wz_host_test_support::stall::until;
        use wz_runtime_coop::group_transport::{GroupHalves, GroupReceive};
        let both = [other];
        let joined_to_both = SocketConfig {
            iface,
            extra_joins: &both,
            loopback: HEARD_ON_THIS_HOST,
            ..SocketConfig::default()
        };
        let told = if judged {
            Told::Destination
        } else {
            Told::Nothing
        };
        // Laid by hand: a link hears each of its groups on a socket bound to it where the host lets one
        // be, and what is read here is one socket that is handed both.
        let mut plan = Plan::unpinned(own);
        let hops = plan.link_into(&joined_to_both)?;
        let read = joined_on::<S>(&plan, plan.wildcard(0), false, joined_to_both.loopback, told)
            .and_then(|read| read.socket.make_nonblocking().map(|()| read.socket))
            .map_err(MulticastError::Socket)?;
        let port = read.local().port();
        let write = sent_from::<S>(&plan, joined_to_both.loopback, hops, port)
            .map_err(MulticastError::Socket)?
            .socket;
        // The link's own group alone is kept: the second membership is the host's, not the link's.
        let destinations = if judged {
            Destinations::of_groups(own, &[], None)
        } else {
            Destinations::unjudged()
        };
        let rx: GroupRx<Vec<u8>> = GroupRx::lent_or_own(None, || alloc::vec![0; UDP_RX_CAPACITY]);
        let GroupHalves { transport: _sends, receive: mut link } = HostGroupTransport::<S>::halves(
            read,
            write,
            SocketAddr::new(own, port),
            rx,
            1,
            destinations,
        )
        .expect("the heap has room");
        let plain = SocketConfig {
            iface,
            loopback: HEARD_ON_THIS_HOST,
            ..SocketConfig::default()
        };
        let sender = bind_link_told::<S>(own, port, &plain, Told::Nothing)?;
        for (group, payload) in [(other, &b"to-other"[..]), (own, &b"to-own"[..])] {
            sender
                .write
                .send_to(SocketAddr::new(group, port), payload)
                .map_err(MulticastError::Socket)?;
        }
        let mut read = ForeignMembership {
            heard_its_own: false,
            heard_the_other: false,
            dropped: 0,
        };
        until("the datagram to the link's own group", || {
            while link.recv_with(&mut |got, _| {
                read.heard_its_own |= got == b"to-own";
                read.heard_the_other |= got == b"to-other";
            }) {}
            read.heard_its_own
        });
        read.dropped = link.keeping.foreign;
        Ok(read)
    }

    /// The `#iface=` a test of the host's groups joins on: `WZ_TEST_GROUP_IFACE` where the host's
    /// routing reaches no group, else none, which leaves the choice to routing.
    pub(crate) fn test_group_iface() -> Option<std::string::String> {
        std::env::var("WZ_TEST_GROUP_IFACE").ok()
    }
}

#[cfg(all(test, unix, feature = "host-multicast"))]
mod tests {
    use super::*;
    use crate::net::{PosixNetError, PosixUdpSocket};
    use core::ffi::c_int;
    use core::net::Ipv4Addr;
    // The tests open concrete sockets, whose datagram methods are the trait's; the code above
    // reaches them through the `MulticastSocket` bound alone.
    use wz_runtime_coop::udp_link::DatagramSocket;

    wz_runtime_coop::with_heap_link_seams! {
        /// A link whose interface is here with its address on another network is laid again, as the
        /// nodes of this host it hears are those of its network. CONTROL: one whose prefix is as it was
        /// laid, one the host does not say it of, one laid with none and one whose interface is away are
        /// as they stood. Turned red by a prefix not asked for, or by one asked of an interface that
        /// is away.
        #[test]
        fn a_link_whose_address_is_on_another_network_is_laid_again() {
            use Standing::{Away, Here, Moved};
            let laid = |prefix| Stands {
                index: 6,
                laid: Laid::Name,
                loopback: Loopback::OsDefault,
                prefix,
                given: None,
                pinned: true,
            };
            for (prefix, stands, now, told) in [
                (Some(24), Here, Some(16), Moved),
                (Some(24), Here, Some(24), Here),
                (Some(24), Here, None, Here),
                (None, Here, Some(16), Here),
                (Some(24), Away, Some(16), Away),
            ] {
                let link = laid(prefix);
                assert_eq!(
                    link.on_its_network(stands, || now),
                    told,
                    "{prefix:?} {stands:?} {now:?}"
                );
            }
            #[cfg(target_os = "linux")]
            assert_eq!(
                interfaces::interface_named("lo", false)
                    .ok()
                    .flatten()
                    .and_then(|lo| interfaces::prefix(lo.index, lo.address)),
                Some(8),
                "CONTROL: the kernel says the loopback's"
            );
        }

        /// A link joined by an address the system told is asked of at each beacon, with no send
        /// refused, and is to be laid again where that address is another at another place by the
        /// table, and joined again on its sockets where it returned: given again with the address it
        /// had, of either family, or back after it was gone though the time it was given is the same.
        /// The index its interface has since is the one the group and the link that sends from it are
        /// called by (`Stands::interfaces`), and one that sends from another interface keeps that
        /// one's. CONTROL: an address held as it was given leaves the link, and a link of none is
        /// asked of where a send was refused alone, by the host's list. Turned red by a link asked of
        /// at a refused send alone (`Stands::asked_at_a_beacon`), judged by its index and address
        /// (`Stands::listed`), or called by the index it had (`Stands::is_numbered`).
        #[test]
        fn a_link_is_joined_again_wherever_its_address_was_given_again() {
            use crate::interfaces::AddressNow::{self, Gone};
            use crate::interfaces::GivenAddress;

            const INDEX: u32 = 6;
            let v4 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
            let v6 = IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 5));
            let on = |given| Stands {
                index: INDEX,
                laid: Laid::Name,
                loopback: Loopback::OsDefault,
                prefix: None,
                given,
                pinned: true,
            };
            let held = |at| AddressNow::Held { at, index: INDEX };
            // What the link is told at a beacon with nothing refused, one after another; the host's
            // list says `listed` for the same index and address.
            let told = |own, says: &[AddressNow], listed| {
                let mut stands = on(Some(GivenAddress::stated(own, 9, 40)));
                (says.iter())
                    .map(|&now| stands.asked(false, |on| on.by_its_address(|_| now, |_| listed)))
                    .collect::<Vec<_>>()
            };
            use Standing::{Away, Here, Moved, Returned};
            assert_eq!(told(v4, &[Gone], Moved), [Moved], "another address");
            for own in [v4, v6] {
                assert_eq!(told(own, &[held(41)], Here), [Returned], "{own}: given again");
                assert_eq!(told(own, &[Gone], Here), [Moved], "{own}: on another adapter");
                assert_eq!(
                    told(own, &[Gone, held(40), held(40)], Away),
                    [Away, Returned, Here],
                    "{own}: back with the time it had"
                );
                assert_eq!(told(own, &[held(40); 2], Moved), [Here; 2], "CONTROL: held");
            }
            let (own, renumbered) = (v6, AddressNow::Held { at: 41, index: 7 });
            for (laid, by) in [(Laid::Name, 7), (Laid::NameAndAddress(INDEX), 7), (Laid::NameAndAddress(9), 9)] {
                let mut stands = on(Some(GivenAddress::stated(own, 9, 40)));
                stands.laid = laid;
                assert_eq!(stands.by_its_address(|_| renumbered, |_| Here), Returned);
                let called = [7, by].map(GroupInterface::Index);
                assert_eq!(stands.interfaces(own), called.into(), "{laid:?}");
            }
            let mut untold = on(None);
            let mut ask = |refused| {
                let by_list = |_: &GivenAddress| panic!("no address was told");
                untold.asked(refused, |on| on.by_its_address(by_list, |_| Moved))
            };
            let named = if cfg!(target_os = "linux") { Moved } else { Here };
            assert_eq!(ask(false), named, "CONTROL: a name is asked of on Linux alone");
            assert_eq!(ask(true), Moved, "CONTROL: by the host's list");
        }
    }

    const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 9);
    const GROUP_V6: Ipv6Addr = Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0x7a, 0x7709);

    wz_runtime_coop::with_heap_link_seams! {
        /// A group lent a buffer receives into it where it lies, says the bytes stay there until its
        /// next receive, and holds the buffer until it is dropped, which gives it back. The CONTROL is a
        /// group that made its own: it lends a datagram for the call only.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_group_lent_a_buffer_receives_into_it_and_gives_it_back_as_it_drops() {
            use wz_session_core::byte_cells::{ByteCells, ByteSource};

            static CELLS: ByteCells<64, 1> = ByteCells::new();
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let open = |rx: Option<ByteBuf>| {
                let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
                let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
                let to = read.local();
                halves_of(read, write, to, rx)
            };

            let own = open(None).receive;
            assert!(
                !own.lends_until_next_receive(),
                "CONTROL: its own buffer is lent for the call"
            );

            let buf = CELLS.claim().expect("the cell");
            let base = buf.raw().0 as usize;
            let GroupHalves {
                transport,
                receive: mut lent,
            } = open(Some(buf));
            assert!(lent.lends_until_next_receive());
            // From a member's socket: what the transport's own sender sends is dropped on receipt.
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            member.send_to(transport.group(), b"hello").expect("sent");
            let mut seen = None;
            for _ in 0..100_000 {
                if lent
                    .recv_with(&mut |bytes, _| seen = Some((bytes.to_vec(), bytes.as_ptr() as usize)))
                {
                    break;
                }
            }
            let (bytes, at) = seen.expect("the datagram");
            assert_eq!(bytes, b"hello");
            assert_eq!(at, base, "read where the lent buffer lies");
            lent.close();
            assert_eq!(
                CELLS.in_use(),
                1,
                "a closed group holds its buffer until dropped"
            );
            drop(lent);
            assert_eq!(CELLS.in_use(), 0, "the table has its buffer again");
        }

        /// What the group's own send socket sends comes back on the joined socket while the loopback is
        /// on, and a receive drops it and reads on to a member's datagram in the same call. The
        /// CONTROL is the member's datagram, taken with its source.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_group_drops_what_its_own_send_socket_sent() {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let GroupHalves {
                transport: mut group,
                receive: mut half,
            } = halves_of(read, write, to, None);
            group.send_to_group(b"own");
            group.send_to_group(b"own again");
            member.send_to(to, b"member").expect("sent");
            let mut seen = None;
            for _ in 0..100_000 {
                if half.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))) {
                    break;
                }
            }
            assert_eq!(
                seen,
                Some((b"member".to_vec(), member.local())),
                "the member's datagram, past the two its own sender sent"
            );
            assert!(!half.recv_with(&mut |_, _| panic!("its own datagrams were dropped")));
        }

        /// Without the kernel's filter (`group-own-source-filter`) the member's own datagrams reach the
        /// joined socket, and its receive drops each by its source address and port, as zenoh-pico's
        /// group read compares the source with its send socket's local endpoint
        /// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
        /// `if (!((a->sin_port == b->sin_port) && (a->sin_addr.s_addr == b->sin_addr.s_addr))) {`): a
        /// datagram from the send socket's address on another port, and from its port on another
        /// address, is a member's and is kept. Over the loopback, whose `127.0.0.2` stands in for
        /// another host's address. Turned red by a receive that keeps the own datagram (the
        /// `sent_by_own` arm), or drops by the address alone or by the port alone.
        #[cfg(all(not(feature = "group-own-source-filter"), target_os = "linux"))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn without_the_kernels_filter_a_receive_drops_its_own_by_address_and_port() {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let own = write.local();
            let same_address = PosixUdpSocket::bind(loopback).expect("a member on the own address");
            let same_port = PosixUdpSocket::bind(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)),
                own.port(),
            ))
            .expect("a member on the own port");
            let to = read.local();
            let GroupHalves {
                transport: mut group,
                receive: mut half,
            } = halves_of(read, write, to, None);
            group.send_to_group(b"own");
            same_address.send_to(to, b"same address").expect("sent");
            group.send_to_group(b"own again");
            same_port.send_to(to, b"same port").expect("sent");
            let mut seen = std::vec::Vec::new();
            for _ in 0..100_000 {
                half.recv_with(&mut |bytes, from| seen.push((bytes.to_vec(), from)));
                if seen.len() == 2 {
                    break;
                }
            }
            assert_eq!(
                seen,
                [
                    (b"same address".to_vec(), same_address.local()),
                    (b"same port".to_vec(), same_port.local()),
                ],
                "the two members' datagrams, past the two its own sender sent"
            );
            assert!(!half.recv_with(&mut |_, _| panic!("its own datagrams were dropped")));
        }

        /// The NICs `ask` names, each as named, or `None` where it could not say.
        fn named(
            ask: impl FnOnce(&mut dyn FnMut(&str)) -> bool,
        ) -> Option<std::vec::Vec<std::string::String>> {
            let mut names = std::vec::Vec::new();
            let answered = ask(&mut |name: &str| names.push(std::string::String::from(name)));
            answered.then_some(names)
        }

        /// A group names the NICs that hold an address as the host's sockets name them, while it holds
        /// its send socket, and cannot say once it let its link go. The CONTROL is a socket of the
        /// host's asked the same, which names the loopback's NIC. Turned red by a transport that
        /// leaves the call to the provided answer.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_group_names_the_nics_of_an_address_as_the_hosts_sockets_do() {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let control = PosixUdpSocket::bind(loopback).expect("a socket of the host's");
            let to = read.local();
            let mut group = halves_of(read, write, to, None).transport;
            let address = IpAddr::V4(Ipv4Addr::LOCALHOST);
            let host = named(|each| control.interfaces_of(address, each));
            assert!(
                host.as_ref().is_some_and(|names| !names.is_empty()),
                "the host names the loopback's NIC: {host:?}"
            );
            assert_eq!(named(|each| group.interfaces_of(address, each)), host);
            group.close();
            assert_eq!(
                named(|each| group.interfaces_of(address, each)),
                None,
                "a group that let its link go"
            );
        }
    }

    /// The rule of a receive's timeout: armed where none was, again for a wait longer than the armed
    /// one, kept for one shorter by a millisecond, which the host's timer cannot tell apart, and
    /// armed again for one shorter by more. Turned red by an arm at every change of the whole
    /// milliseconds left (`arms_again` as an inequality of the two), or by a longer wait that keeps
    /// the shorter armed time, which would end it with time left.
    #[test]
    fn a_receive_timeout_is_armed_again_only_where_the_time_left_needs_it() {
        assert!(arms_again(0, 50), "none was armed");
        assert!(!arms_again(50, 50), "the same wait");
        assert!(!arms_again(50, 49), "a millisecond less");
        assert!(arms_again(50, 48), "two less");
        assert!(arms_again(50, 51), "longer");
        assert!(arms_again(1, c_int::MAX), "as long as a wait can be armed");
        assert!(!arms_again(c_int::MAX, c_int::MAX - 1));
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// A receive half that waits sets its socket's timeout at its first wait, keeps it for a wait
        /// a millisecond shorter, and sets it again for one shorter by more and for a longer one: what
        /// the half last armed is what it asked the socket for. Turned red by `await_member` arming at
        /// every change of the whole milliseconds left (`self.armed_ms != ms` in place of
        /// `arms_again`), or by one that keeps the armed time for a longer wait.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_receive_half_arms_its_timeout_again_only_where_the_time_left_needs_it() {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let mut half = halves_of(read, write, to, None).receive;
            assert!(half.waits, "the joined socket's receive waits");
            let armed_after = |half: &mut HostGroupReceive<PosixUdpSocket>, left_us: u64| {
                member.send_to(to, b"member").expect("sent");
                assert!(
                    half.await_member(left_us, 0, &mut || 0),
                    "the member's datagram, queued before the wait"
                );
                assert!(half.recv_with(&mut |_, _| {}), "lent by the next receive");
                half.armed_ms
            };
            assert_eq!(
                armed_after(&mut half, 50_000),
                50,
                "the first wait sets it"
            );
            assert_eq!(
                armed_after(&mut half, 49_000),
                50,
                "a millisecond less keeps it"
            );
            assert_eq!(
                armed_after(&mut half, 48_000),
                48,
                "two less set it again"
            );
            assert_eq!(
                armed_after(&mut half, 60_000),
                60,
                "a longer wait sets it again"
            );
        }
    }

    /// A socket option of `socket`, read back into a value of the type it is kept as.
    fn option<T: Copy>(socket: &PosixUdpSocket, level: c_int, name: c_int, mut value: T) -> T {
        let mut len = core::mem::size_of::<T>() as libc::socklen_t;
        // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
        let rc = unsafe {
            libc::getsockopt(
                socket.fd(),
                level,
                name,
                (&mut value as *mut T).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        value
    }

    fn v4_plan(iface: Option<Ipv4Addr>) -> Plan<'static> {
        Plan {
            iface: iface.map(MulticastInterface::from),
            ..Plan::unpinned(IpAddr::V4(GROUP))
        }
    }

    /// The plan of a link the host named the interface `address` lies on, of index `index`.
    fn v4_hosted(index: u32, address: Ipv4Addr) -> Plan<'static> {
        Plan {
            iface: Some(MulticastInterface {
                index,
                address: IpAddr::V4(address),
            }),
            ..v4_plan(None)
        }
    }

    /// The host's loopback as a test of a pinned link names it: by its address where an address
    /// names an interface, by its name elsewhere.
    const LOOPBACK_IFACE: &str = if cfg!(feature = "interface-by-address") {
        "127.0.0.1"
    } else if cfg!(target_os = "linux") {
        "lo"
    } else {
        "lo0"
    };

    /// A `#join=` of the other family than the group's is refused, and one of its family is held
    /// by the plan. Turned red by a plan that joins some of what it was told.
    #[test]
    fn a_join_of_the_other_family_is_refused() {
        let joins = [IpAddr::V4(Ipv4Addr::new(239, 1, 2, 3))];
        let cfg = SocketConfig {
            extra_joins: &joins,
            ..SocketConfig::default()
        };
        assert_eq!(
            Plan::resolve(IpAddr::V4(GROUP), &cfg),
            Ok(Plan {
                joins: &joins,
                ..v4_plan(None)
            })
        );
        assert_eq!(
            Plan::resolve(IpAddr::V6(GROUP_V6), &cfg),
            Err(PlanError::Join)
        );
    }

    /// Without `interface-by-address` an address is a name no interface has, as zenoh-pico
    /// compares `iface` with the interfaces' names alone, for a link and for a scouting window.
    /// Turned red by a selector that reads an address in a build that has no such reading.
    #[cfg(not(feature = "interface-by-address"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn an_address_names_no_interface_in_a_build_that_reads_names() {
        for (address, v6) in [("127.0.0.1", false), ("::1", true), ("0.0.0.0", false)] {
            assert_eq!(
                iface_selector(address, v6),
                Err(PlanError::Iface(IfaceResolveError::NotFound)),
                "{address}"
            );
            assert_eq!(
                named_interface(address, v6),
                iface_selector(address, v6),
                "{address}"
            );
        }
    }

    /// An interface is named by its name in every build, for a link and for a scouting window, and
    /// an IPv4 group's socket is told its address. Turned red by a selector that answers no name.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn a_name_selects_its_interface() {
        let name = if cfg!(target_os = "linux") {
            "lo"
        } else {
            "lo0"
        };
        let named = iface_selector(name, false).expect("the loopback is up");
        assert_eq!(named.address, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(called(named), GroupInterface::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(named_interface(name, false), Ok(named));
        assert_eq!(
            named_interface("wz-no-such-interface", false),
            Err(PlanError::Iface(IfaceResolveError::NotFound))
        );
    }

    /// An `#iface=` address literal is the selector of its own family and refused for the other,
    /// before anything is looked up.
    #[cfg(feature = "interface-by-address")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn the_keys_resolve_against_the_groups_family() {
        let joins = [IpAddr::V4(Ipv4Addr::new(239, 1, 2, 3))];
        let cfg = SocketConfig {
            iface: Some("127.0.0.1"),
            extra_joins: &joins,
            ..SocketConfig::default()
        };
        assert_eq!(
            Plan::resolve(IpAddr::V4(GROUP), &cfg),
            Ok(Plan {
                joins: &joins,
                ..v4_plan(Some(Ipv4Addr::LOCALHOST))
            })
        );
        assert_eq!(
            Plan::resolve(IpAddr::V6(GROUP_V6), &cfg),
            Err(PlanError::IfaceFamily)
        );
        let v6_iface = SocketConfig {
            iface: Some("::1"),
            ..SocketConfig::default()
        };
        assert_eq!(
            Plan::resolve(IpAddr::V4(GROUP), &v6_iface),
            Err(PlanError::IfaceFamily)
        );
    }

    /// The one selector reads an address literal for either family: of the group's family it is
    /// the selector itself, an IPv4 one with no index; of the other family it is refused before
    /// anything is looked up. Turned red by a selector that reads a literal of one family only,
    /// or that looks an address of the other family up as a name.
    #[cfg(feature = "interface-by-address")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn one_selector_reads_a_literal_of_either_family() {
        assert_eq!(
            iface_selector("127.0.0.1", false),
            Ok(MulticastInterface::from(Ipv4Addr::LOCALHOST))
        );
        assert_eq!(
            iface_selector("127.0.0.1", true),
            Err(PlanError::IfaceFamily)
        );
        assert_eq!(iface_selector("::1", false), Err(PlanError::IfaceFamily));
        assert_eq!(
            iface_selector("ff02::1", false),
            Err(PlanError::IfaceFamily),
            "a group's literal is an address of its family whatever it names"
        );
    }

    /// With no interface rule every word of `#iface=` is the name of an interface, as zenoh-pico
    /// reads `iface`: one no interface has is refused, whatever it reads like. Turned red by a plan
    /// that reads a word as anything but a name where no rule names it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn with_no_rule_every_word_of_iface_is_a_name() {
        let cfg = SocketConfig {
            iface: Some("wz-rule-word"),
            iface_rule: IfaceRule::NONE,
            ..SocketConfig::default()
        };
        assert_eq!(
            Plan::resolve(IpAddr::V4(GROUP), &cfg),
            Err(PlanError::Iface(IfaceResolveError::NotFound))
        );
    }

    /// The steps of an interface rule (`interface-rule`), read on answers made for them and on
    /// this host.
    #[cfg(feature = "interface-rule")]
    mod by_rule {
        use super::*;

        const ROUTABLE: MulticastInterface = MulticastInterface {
            index: 2,
            address: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
        };

        fn routed(_: bool) -> Result<Option<MulticastInterface>, IfaceResolveError> {
            Ok(Some(ROUTABLE))
        }

        fn unrouted(_: bool) -> Result<Option<MulticastInterface>, IfaceResolveError> {
            Ok(None)
        }

        fn unreadable(_: bool) -> Result<Option<MulticastInterface>, IfaceResolveError> {
            Err(IfaceResolveError::Undetermined)
        }

        /// The loopback's address held by the interface of index 1.
        fn looped(_: IpAddr, out: &mut [u32]) -> Result<Kept, IfaceResolveError> {
            out[0] = 1;
            Ok(Kept {
                len: 1,
                more: false,
            })
        }

        fn unheld(_: IpAddr, _: &mut [u32]) -> Result<Kept, IfaceResolveError> {
            Ok(Kept {
                len: 0,
                more: false,
            })
        }

        /// The first step that finds an interface is the rule's answer, in the order the rule
        /// states its steps; a step whose question this host cannot answer finds nothing; the
        /// system's choice is the family's wildcard, of no index; a rule none of whose steps finds
        /// one, and a rule of no step, are refused. Turned red by a rule read in another order or
        /// past its first answer, or by a system step that pins an address.
        #[test]
        fn a_rule_answers_by_its_first_step_that_finds_an_interface() {
            use RuleStep::{Loopback, Routable, System};
            let every = [Routable, Loopback, System];
            let lo = |address| MulticastInterface { index: 1, address };
            let lo4 = lo(IpAddr::V4(Ipv4Addr::LOCALHOST));
            assert_eq!(chosen_by_rule(&every, false, routed, looped), Ok(ROUTABLE));
            assert_eq!(
                chosen_by_rule(&[Loopback, Routable], false, routed, looped),
                Ok(lo4)
            );
            assert_eq!(chosen_by_rule(&every, false, unrouted, looped), Ok(lo4));
            assert_eq!(
                chosen_by_rule(&every, false, unreadable, unheld),
                Ok(MulticastInterface::from(Ipv4Addr::UNSPECIFIED))
            );
            assert_eq!(
                chosen_by_rule(&every, true, unreadable, |_, _| Err(
                    IfaceResolveError::Undetermined
                )),
                Ok(MulticastInterface {
                    index: 0,
                    address: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
                })
            );
            assert_eq!(
                chosen_by_rule(&[Loopback], true, unrouted, looped),
                Ok(lo(IpAddr::V6(Ipv6Addr::LOCALHOST)))
            );
            assert_eq!(
                chosen_by_rule(&[Routable, Loopback], false, unrouted, unheld),
                Err(PlanError::RuleFoundNone)
            );
            assert_eq!(
                chosen_by_rule(&[], false, routed, looped),
                Err(PlanError::RuleFoundNone)
            );
        }

        /// The word a rule names is resolved by the rule on this host: its loopback step pins the
        /// loopback's address, and its system step pins the wildcard, which the
        /// `multicast-link-requires-iface` policy passes as a choice made, and which a link joins
        /// and sends by as by no interface without the host being asked for one. A `#join=` of
        /// the other family is still refused, and any other word is the name of an interface.
        /// Turned red by a plan that reads the rule's word as a name, or a name as the rule's word.
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
        )]
        fn the_word_a_rule_names_resolves_by_it_and_any_other_word_is_a_name() {
            const WORD: &str = "wz-rule-word";
            let cfg = |steps: &'static [RuleStep]| SocketConfig {
                iface: Some(WORD),
                link_requires_iface: true,
                iface_rule: IfaceRule::new(WORD, steps),
                ..SocketConfig::default()
            };
            let looped = Plan::resolve(IpAddr::V4(GROUP), &cfg(&[RuleStep::Loopback]))
                .expect("the host has a loopback");
            assert_eq!(
                looped.iface.map(|on| on.address),
                Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
            );

            let system = cfg(&[RuleStep::System]);
            let wildcard = v4_plan(Some(Ipv4Addr::UNSPECIFIED));
            let plan = Plan::resolve(IpAddr::V4(GROUP), &system).expect("the system's choice");
            assert_eq!(plan, wildcard);
            assert_eq!(plan.require_chosen_interface(&system), Ok(()));
            assert_eq!(
                plan.laid(None, unasked, no_holders),
                Ok(Plan {
                    local: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
                    egress: None,
                    ..wildcard
                })
            );
            assert_eq!(
                Plan::resolve(IpAddr::V6(GROUP_V6), &system).map(|plan| plan.iface),
                Ok(Some(MulticastInterface {
                    index: 0,
                    address: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
                }))
            );

            let joins = [IpAddr::V6(GROUP_V6)];
            let other_join = SocketConfig {
                extra_joins: &joins,
                ..system
            };
            assert_eq!(
                Plan::resolve(IpAddr::V4(GROUP), &other_join),
                Err(PlanError::Join)
            );
            let other_word = SocketConfig {
                iface: Some("wz-no-such-interface"),
                ..system
            };
            assert_eq!(
                Plan::resolve(IpAddr::V4(GROUP), &other_word),
                Err(PlanError::Iface(IfaceResolveError::NotFound))
            );
        }
    }

    /// A hop limit above 255 is refused; one stated is kept, and none leaves the system's.
    #[cfg(feature = "multicast-locator-keys")]
    #[test]
    fn a_hop_limit_above_a_byte_is_refused() {
        let ttl = |ttl| SocketConfig {
            sends: SendKeys {
                ttl,
                ..SendKeys::default()
            },
            ..SocketConfig::default()
        };
        assert_eq!(hop_limit(&ttl(Some(256))), Err(PlanError::Ttl(256)));
        assert_eq!(hop_limit(&ttl(Some(4))), Ok(Some(4)));
        assert_eq!(hop_limit(&ttl(None)), Ok(None));
    }

    /// A plan refused for what its keys state is refused for good, and one refused for an interface
    /// or an address the host has not is not: the host may have it later. Turned red by a refusal of
    /// the other kind.
    #[test]
    fn a_plan_is_refused_for_good_by_its_keys_alone() {
        let absent = IfaceResolveError::NotFound;
        for lasts in [
            PlanError::IfaceFamily,
            PlanError::Join,
            PlanError::Bind,
            PlanError::Ttl(256),
            PlanError::NoInterfaceChosen,
        ] {
            assert!(lasts.lasts(), "{lasts}");
        }
        for passes in [
            PlanError::Iface(absent),
            PlanError::IfaceHoldsNoAddress,
            PlanError::IfaceHolders(2),
            PlanError::NoHolder(GROUP_V6),
            PlanError::Holder(GROUP_V6, absent),
        ] {
            assert!(!passes.lasts(), "{passes}");
        }
    }

    /// The host's answer to a link's plan: the interface `address` lies on, of index `index`, asked
    /// for the family of `address` alone.
    fn hosting(
        address: &str,
        index: u32,
    ) -> impl FnOnce(bool) -> Result<Option<MulticastInterface>, IfaceResolveError> {
        let address: IpAddr = address.parse().expect("an address");
        move |v6| {
            assert_eq!(v6, address.is_ipv6(), "a link asks for its own family");
            Ok(Some(MulticastInterface { index, address }))
        }
    }

    /// The host's answer a plan its keys pinned never asks for.
    fn unasked(_: bool) -> Result<Option<MulticastInterface>, IfaceResolveError> {
        panic!("a plan its keys pinned asks the host nothing")
    }

    /// The holders of an address a plan never asks for: every address but a `#bind=` one is laid
    /// with its interface.
    fn no_holders(_: IpAddr, _: &mut [u32]) -> Result<Kept, IfaceResolveError> {
        panic!("an address the plan laid needs no lookup")
    }

    /// The holders a lookup answers, folded into the buffer it is handed as the table's walk folds
    /// them: as many as fit, and whether one was left out.
    fn holding(
        indices: &'static [u32],
    ) -> impl FnOnce(IpAddr, &mut [u32]) -> Result<Kept, IfaceResolveError> {
        move |_, out| {
            let len = indices.len().min(out.len());
            out[..len].copy_from_slice(&indices[..len]);
            Ok(Kept {
                len,
                more: indices.len() > len,
            })
        }
    }

    /// An unpinned IPv4 link joins and sends on the interface the host names for its family: its
    /// plan pins that address, its sender binds it and leaves by it, and `#bind=` of the
    /// unspecified address states the port alone; a specified `#bind=` is bound and left by while
    /// the join stays on the host's interface. A host that names none, or whose table cannot be
    /// read, leaves the system's choice and the wildcard. Under the
    /// `multicast-link-requires-iface` policy only a plan the locator pinned passes. Turned red by a
    /// link whose join, source or egress is not the interface the host named.
    #[test]
    fn an_unpinned_link_joins_and_sends_on_the_interface_the_host_names() {
        let host = Ipv4Addr::new(10, 0, 0, 5);
        assert_eq!(
            Plan::laid(v4_plan(None), None, hosting("10.0.0.5", 2), no_holders),
            Ok(Plan {
                local: SocketAddr::from((host, 0)),
                egress: Some(GroupInterface::V4(host)),
                ..v4_hosted(2, host)
            })
        );
        let port_only = Some(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 7000)));
        assert_eq!(
            Plan::laid(v4_plan(None), port_only, hosting("10.0.0.5", 2), no_holders)
                .map(|link| link.local),
            Ok(SocketAddr::from((host, 7000)))
        );
        let bound = SocketAddr::from((Ipv4Addr::LOCALHOST, 7000));
        assert_eq!(
            Plan::laid(
                v4_plan(None),
                Some(bound),
                hosting("10.0.0.5", 2),
                no_holders
            ),
            Ok(Plan {
                local: bound,
                egress: Some(GroupInterface::V4(Ipv4Addr::LOCALHOST)),
                ..v4_hosted(2, host)
            })
        );
        let unhosted = Plan {
            local: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            egress: None,
            ..v4_plan(None)
        };
        assert_eq!(
            Plan::laid(v4_plan(None), None, |_| Ok(None), no_holders),
            Ok(unhosted.clone())
        );
        assert_eq!(
            Plan::laid(
                v4_plan(None),
                None,
                |_| Err(IfaceResolveError::Undetermined),
                no_holders
            ),
            Ok(unhosted)
        );

        let pinned = v4_plan(Some(Ipv4Addr::new(192, 0, 2, 1)));
        assert_eq!(
            Plan::laid(pinned.clone(), None, unasked, no_holders),
            Ok(Plan {
                local: SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), 0)),
                egress: Some(GroupInterface::V4(Ipv4Addr::new(192, 0, 2, 1))),
                ..pinned.clone()
            })
        );

        let requires = SocketConfig {
            link_requires_iface: true,
            ..SocketConfig::default()
        };
        assert_eq!(
            v4_plan(None).require_chosen_interface(&requires),
            Err(PlanError::NoInterfaceChosen)
        );
        assert_eq!(pinned.require_chosen_interface(&requires), Ok(()));
        assert_eq!(
            v4_plan(None).require_chosen_interface(&SocketConfig::default()),
            Ok(())
        );
    }

    /// The plan of an endpoint with no interface, laid on a host's table, joins and sends on the
    /// interface the table names first for the group's family: an IPv4 link pins and binds the
    /// table's first routable IPv4 address, past a loopback's and a down interface's; an IPv6 link
    /// joins on the system's interface, as upstream's does, and sends from the table's first
    /// routable IPv6 address, scoped to its interface. Turned red by a plan whose interfaces differ
    /// from the ones the table names.
    #[test]
    fn the_plan_of_an_endpoint_with_no_interface_joins_and_sends_on_the_hosts_interface() {
        use crate::interfaces::{InterfaceRow, InterfaceTable};

        let row = |name: &str, index, up, multicast, address: &str| InterfaceRow {
            name: name.into(),
            index,
            up,
            running: up,
            multicast,
            loopback: name == "lo",
            address: Some(address.parse().expect("an address")),
        };
        let table = InterfaceTable::from_rows(alloc::vec![
            row("lo", 1, true, false, "127.0.0.1"),
            row("lo", 1, true, false, "::1"),
            row("down0", 4, false, true, "10.9.0.1"),
            row("eth0", 2, true, true, "fe80::5"),
            row("eth0", 2, true, true, "10.0.0.5"),
            row("wlan0", 3, true, true, "192.168.1.9"),
            row("wlan0", 3, true, true, "fd00::9"),
        ]);
        let lay = |group: IpAddr| {
            let plan = Plan::resolve(group, &SocketConfig::default()).expect("no key refuses");
            Plan::laid(
                plan,
                None,
                |v6| Ok(table.link_interface(v6)),
                |address, out| Ok(table.indices_of_address(address, out)),
            )
            .expect("a link of no key")
        };

        let named = table.link_interface(false).expect("the table names one");
        let IpAddr::V4(address) = named.address else {
            panic!("an IPv4 link is named an IPv4 address");
        };
        assert_eq!(
            lay(IpAddr::V4(GROUP)),
            Plan {
                local: SocketAddr::from((address, 0)),
                egress: Some(GroupInterface::V4(address)),
                ..v4_hosted(2, address)
            }
        );
        assert_eq!(address, Ipv4Addr::new(10, 0, 0, 5));

        let link = lay(IpAddr::V6(GROUP_V6));
        assert_eq!(
            (link.group, link.iface, link.joins),
            (IpAddr::V6(GROUP_V6), None, &[][..])
        );
        assert_eq!(
            link.local,
            SocketAddr::V6(SocketAddrV6::new(
                "fe80::5".parse().expect("an address"),
                0,
                0,
                2
            ))
        );
        assert_eq!(link.egress, Some(GroupInterface::Index(2)));
    }

    /// The plan of an endpoint with no interface, laid on this host's own table, binds the address
    /// the host names for the group's family, or the wildcard where it names none (a sandbox may
    /// list a loopback alone). Turned red by a plan that reads the host otherwise than the table.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn a_links_plan_on_this_host_is_laid_on_the_interface_it_names() {
        let named = interfaces::link_interface(false).ok().flatten();
        let link =
            Plan::of_link(IpAddr::V4(GROUP), &SocketConfig::default()).expect("a link of no key");
        let expected = named.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |named| named.address);
        assert_eq!(link.local.ip(), expected);
        assert_eq!(link.iface, named);
    }

    /// `#bind=` is an address of the group's family, and a specified one is bound as it is; with
    /// none, a pinned IPv4 plan binds its interface's address on a port the system picks.
    #[test]
    fn the_send_address_is_bind_or_the_pinned_interfaces() {
        let plan = v4_plan(Some(Ipv4Addr::LOCALHOST));
        let local =
            |bind| Plan::laid(plan.clone(), bind, unasked, no_holders).map(|link| link.local);
        assert_eq!(
            local(Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 7000)))),
            Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, 7000)))
        );
        assert_eq!(
            local(Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 7000)))),
            Err(PlanError::Bind),
            "the other family is refused"
        );
        assert_eq!(local(None), Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))));
    }

    /// An IPv6 link sends from its pinned interface's address, else from the address the host
    /// names, scoped to the interface where it is link-local, and leaves by that interface; a
    /// link-local address of an interface with no index, and no address at all, leave the wildcard
    /// and the system's choice. A specified `#bind=` leaves by the interface that holds it, the
    /// pinned one where its holders cannot be read, and is refused where no interface holds it.
    /// Turned red by a sender bound otherwise than to its interface's address, or left by another
    /// interface.
    #[test]
    fn an_ipv6_link_sends_from_its_interfaces_address() {
        let v6 = |text: &str| -> Ipv6Addr { text.parse().expect("an address") };
        let plan = |iface| Plan {
            iface,
            ..Plan::unpinned(IpAddr::V6(GROUP_V6))
        };
        let pinned = |index, address: &str| {
            Some(MulticastInterface {
                index,
                address: IpAddr::V6(v6(address)),
            })
        };
        let sends = |link: Result<Plan, PlanError>| link.map(|link| (link.local, link.egress));
        let at = |address: &str, port, scope| {
            SocketAddr::V6(SocketAddrV6::new(v6(address), port, 0, scope))
        };

        assert_eq!(
            sends(Plan::laid(
                plan(pinned(7, "fe80::1")),
                None,
                unasked,
                no_holders
            )),
            Ok((at("fe80::1", 0, 7), Some(GroupInterface::Index(7))))
        );
        assert_eq!(
            sends(Plan::laid(
                plan(pinned(7, "fd00::1")),
                None,
                unasked,
                no_holders
            )),
            Ok((at("fd00::1", 0, 0), Some(GroupInterface::Index(7))))
        );
        assert_eq!(
            sends(Plan::laid(
                plan(None),
                None,
                hosting("fd00::6", 6),
                no_holders
            )),
            Ok((at("fd00::6", 0, 0), Some(GroupInterface::Index(6))))
        );
        assert_eq!(
            sends(Plan::laid(
                plan(None),
                None,
                hosting("fe80::5", 0),
                no_holders
            )),
            Ok((at("::", 0, 0), None))
        );
        assert_eq!(
            sends(Plan::laid(plan(None), None, |_| Ok(None), no_holders)),
            Ok((at("::", 0, 0), None))
        );
        let port_only = Some(at("::", 7000, 0));
        assert_eq!(
            sends(Plan::laid(
                plan(None),
                port_only,
                hosting("fd00::6", 6),
                no_holders
            )),
            Ok((at("fd00::6", 7000, 0), Some(GroupInterface::Index(6))))
        );

        let bound = Some(at("fd00::5", 7000, 0));
        assert_eq!(
            sends(Plan::laid(
                plan(pinned(7, "fd00::1")),
                bound,
                unasked,
                holding(&[4, 9])
            )),
            Ok((at("fd00::5", 7000, 0), Some(GroupInterface::Index(4))))
        );
        assert_eq!(
            sends(Plan::laid(
                plan(pinned(7, "fd00::1")),
                bound,
                unasked,
                |_, _| Err(IfaceResolveError::Undetermined)
            )),
            Ok((at("fd00::5", 7000, 0), Some(GroupInterface::Index(7))))
        );
        assert_eq!(
            sends(Plan::laid(plan(None), bound, unasked, holding(&[]))),
            Err(PlanError::NoHolder(v6("fd00::5")))
        );
    }

    /// An IPv6 link leaves by the scope of a link-local address, else by the first interface that
    /// holds its address; the wildcard and an unreadable table keep the egress it has, and an
    /// address nobody holds, or whose interface is refused, refuses the link.
    #[test]
    fn an_ipv6_link_leaves_by_the_interface_of_its_address() {
        let at =
            |text: &str, scope| SocketAddrV6::new(text.parse().expect("an address"), 0, 0, scope);
        // The holders a lookup answers, folded into the buffer it is handed as the table's walk
        // folds them: as many as fit, and whether one was left out.
        let holding = |indices: &'static [u32]| {
            move |_: IpAddr, out: &mut [u32]| {
                let len = indices.len().min(out.len());
                out[..len].copy_from_slice(&indices[..len]);
                Ok::<Kept, IfaceResolveError>(Kept {
                    len,
                    more: indices.len() > len,
                })
            }
        };
        assert_eq!(
            link_egress_index_v6(at("fe80::1", 7), |_, _| panic!("a scope needs no lookup")),
            Ok(Some(7))
        );
        assert_eq!(
            link_egress_index_v6(at("::", 0), |_, _| panic!("the wildcard needs no lookup")),
            Ok(None)
        );
        assert_eq!(
            link_egress_index_v6(at("fd00::5", 0), holding(&[4, 9])),
            Ok(Some(4))
        );
        assert_eq!(
            link_egress_index_v6(at("fd00::5", 0), holding(&[])),
            Err(PlanError::NoHolder("fd00::5".parse().expect("an address")))
        );
        assert_eq!(
            link_egress_index_v6(at("fd00::5", 0), |_, _| Err(
                IfaceResolveError::Undetermined
            )),
            Ok(None)
        );
        assert_eq!(
            link_egress_index_v6(at("fd00::5", 0), |_, _| Err(IfaceResolveError::NotUp)),
            Err(PlanError::Holder(
                "fd00::5".parse().expect("an address"),
                IfaceResolveError::NotUp
            ))
        );
    }

    /// A scouting window's asker binds the address it is handed, leaves by it, writes to the
    /// group, does not block and keeps the system's loopback and hop limit, as a socket that sets
    /// neither does; a group of the other family is refused before a socket exists, as an
    /// `#iface=` literal of the other family is. Turned red by an asker bound to the wildcard, one that
    /// leaves by the system's interface, or one made for an IPv6 group.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_scouting_asker_is_bound_to_its_address_and_leaves_by_it() {
        let asker =
            bind_scout_asker::<PosixUdpSocket>(IpAddr::V4(GROUP), 7446, Ipv4Addr::LOCALHOST.into())
                .expect("an asker on the loopback");
        assert_eq!(asker.peer, SocketAddr::from((GROUP, 7446)));
        assert_eq!(asker.socket.local().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_ne!(asker.socket.local().port(), 0);
        let egress = option(
            &asker.socket,
            libc::IPPROTO_IP,
            libc::IP_MULTICAST_IF,
            libc::in_addr { s_addr: 0 },
        );
        assert_eq!(
            Ipv4Addr::from(egress.s_addr.to_ne_bytes()),
            Ipv4Addr::LOCALHOST
        );
        let plain = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .expect("a socket that sets no option");
        for (level, name) in [
            (libc::IPPROTO_IP, libc::IP_MULTICAST_TTL),
            (libc::IPPROTO_IP, libc::IP_MULTICAST_LOOP),
        ] {
            assert_eq!(
                option(&asker.socket, level, name, -1),
                option(&plain, level, name, -1),
                "option {name}"
            );
        }
        // SAFETY: a plain system call on the socket's own descriptor.
        let flags = unsafe { libc::fcntl(asker.socket.fd(), libc::F_GETFL) };
        assert_ne!(flags & libc::O_NONBLOCK, 0, "an asker does not block");
        assert!(matches!(
            bind_scout_asker::<PosixUdpSocket>(
                IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x1)),
                7446,
                Ipv4Addr::LOCALHOST.into()
            ),
            Err(MulticastError::Plan(PlanError::IfaceFamily))
        ));
    }

    /// An IPv6 asker is bound to the IPv6 wildcard, leaves by the index of its interface and writes
    /// to the group; index 0 leaves it on the system's interface, and an IPv4 group is refused.
    /// Needs the host's IPv6 loopback. Turned red by an IPv6 asker bound to its address, left on the
    /// system's interface where its interface has an index, or made for an IPv4 group.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn an_ipv6_asker_leaves_by_its_interfaces_index() {
        let group = IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x1));
        let mut holders = [0u32; 1];
        let kept =
            interfaces::interface_indices_of_address(IpAddr::V6(Ipv6Addr::LOCALHOST), &mut holders)
                .expect("the host's interfaces");
        assert_eq!(kept.len, 1, "CONTROL: one interface holds ::1");
        let by = |index, address| MulticastInterface {
            index,
            address: IpAddr::V6(address),
        };
        let loopback = by(holders[0], Ipv6Addr::LOCALHOST);
        let asker = bind_scout_asker::<PosixUdpSocket>(group, 7446, loopback)
            .expect("an asker by the loopback");
        assert_eq!(asker.peer, SocketAddr::new(group, 7446));
        assert_eq!(asker.socket.local().ip(), IpAddr::V6(Ipv6Addr::UNSPECIFIED));
        let egress = option(
            &asker.socket,
            libc::IPPROTO_IPV6,
            libc::IPV6_MULTICAST_IF,
            -1,
        );
        assert_eq!(u32::try_from(egress).ok(), holders.first().copied());

        let unpinned =
            bind_scout_asker::<PosixUdpSocket>(group, 7446, by(0, Ipv6Addr::UNSPECIFIED))
                .expect("an asker by the system's interface");
        let plain = PosixUdpSocket::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)))
            .expect("a socket that sets no option");
        assert_eq!(
            option(
                &unpinned.socket,
                libc::IPPROTO_IPV6,
                libc::IPV6_MULTICAST_IF,
                -1
            ),
            option(&plain, libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_IF, -1),
        );

        assert!(matches!(
            bind_scout_asker::<PosixUdpSocket>(IpAddr::V4(GROUP), 7446, loopback),
            Err(MulticastError::Plan(PlanError::IfaceFamily))
        ));
    }

    /// With `interface-by-address` a window asks by the one interface that holds an address, by the
    /// system's for the unspecified one, and by none for an address of the other family or one no
    /// interface holds. Turned red by a holder looked up otherwise than the host's list holds it.
    #[cfg(feature = "interface-by-address")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn a_window_is_asked_by_the_interface_that_holds_an_address() {
        let mut holders = [0u32; 1];
        interfaces::interface_indices_of_address(IpAddr::V6(Ipv6Addr::LOCALHOST), &mut holders)
            .expect("the host's interfaces");
        let by = |index, address| Ok(MulticastInterface { index, address });
        assert_eq!(
            named_interface("::1", true),
            by(holders[0], IpAddr::V6(Ipv6Addr::LOCALHOST))
        );
        assert_eq!(
            named_interface("::", true),
            by(0, IpAddr::V6(Ipv6Addr::UNSPECIFIED))
        );
        assert_eq!(
            named_interface("127.0.0.1", false),
            by(0, IpAddr::V4(Ipv4Addr::LOCALHOST))
        );
        for (address, v6, why) in [
            ("127.0.0.1", true, PlanError::IfaceFamily),
            ("::1", false, PlanError::IfaceFamily),
            ("2001:db8::1", true, PlanError::IfaceHolders(0)),
        ] {
            assert_eq!(named_interface(address, v6), Err(why), "{address}");
        }
    }

    /// A scouting window's group plan is the plan of a locator that states no key: no interface,
    /// no other group, of the group's family. Turned red by a plan that pins or joins anything.
    #[cfg(feature = "scout-group-socket")]
    #[test]
    fn a_scouting_group_plan_is_a_plan_of_no_key() {
        for group in [
            IpAddr::V4(GROUP),
            IpAddr::V6(Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0, 0x231)),
        ] {
            assert_eq!(
                Plan::unpinned(group),
                Plan::resolve(group, &SocketConfig::default()).expect("no key refuses nothing"),
                "{group:?}"
            );
        }
    }

    /// A link's sender leaves by the interface of the address it binds, `#bind=` here, whatever
    /// interface the host would have offered an unpinned link.
    #[cfg(feature = "multicast-locator-keys")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_link_sender_leaves_by_the_address_it_binds() {
        let cfg = SocketConfig {
            sends: SendKeys {
                bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
                ..SendKeys::default()
            },
            ..SocketConfig::default()
        };
        let link = Plan::of_link(IpAddr::V4(GROUP), &cfg).expect("a link bound on the loopback");
        let sender = sent_from::<PosixUdpSocket>(&link, cfg.loopback, None, 7446)
            .expect("a link's sender on the loopback");
        assert_eq!(sender.socket.local().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        let egress = option(
            &sender.socket,
            libc::IPPROTO_IP,
            libc::IP_MULTICAST_IF,
            libc::in_addr { s_addr: 0 },
        );
        assert_eq!(
            Ipv4Addr::from(egress.s_addr.to_ne_bytes()),
            Ipv4Addr::LOCALHOST
        );
    }

    /// A link's plan is resolved once for both of its sockets: the keys' interface, the hop limit
    /// and the address the sender binds, filled from that interface. Turned red by a link plan that
    /// reads the sender's address otherwise than from the plan both sockets are made by.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn a_links_plan_holds_its_interface_hops_and_sender_address() {
        let cfg = SocketConfig {
            iface: Some(LOOPBACK_IFACE),
            #[cfg(feature = "multicast-locator-keys")]
            sends: SendKeys {
                ttl: Some(3),
                ..SendKeys::default()
            },
            ..SocketConfig::default()
        };
        let link = Plan::of_link(IpAddr::V4(GROUP), &cfg).expect("a plan on the loopback");
        let named = iface_selector(LOOPBACK_IFACE, false).expect("the loopback is up");
        assert_eq!(
            (link.group, link.iface, link.joins),
            (IpAddr::V4(GROUP), Some(named), &[][..])
        );
        // A build without `multicast-locator-keys` reads no `#ttl=`: the system's hop limit.
        let hops = if cfg!(feature = "multicast-locator-keys") {
            Some(3)
        } else {
            None
        };
        assert_eq!(Plan::unpinned(IpAddr::V4(GROUP)).link_into(&cfg), Ok(hops));
        assert_eq!(link.local, SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
        assert_eq!(link.egress, Some(GroupInterface::V4(Ipv4Addr::LOCALHOST)));
    }

    /// Every refusal of a link's keys comes before either of its sockets exists, the sender's
    /// `#bind=` among them, which a link made as two calls read only once its group was joined.
    /// Turned red by a link that makes its joined socket before it reads the sender's keys.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces (getifaddrs), which the interpreter does not have"
    )]
    fn a_links_refusals_come_before_either_socket() {
        let requires = SocketConfig {
            link_requires_iface: true,
            ..SocketConfig::default()
        };
        let joins = [IpAddr::V6(Ipv6Addr::LOCALHOST)];
        let other_join = SocketConfig {
            iface: Some(LOOPBACK_IFACE),
            extra_joins: &joins,
            ..SocketConfig::default()
        };
        #[cfg(feature = "multicast-locator-keys")]
        let other_bind = SocketConfig {
            iface: Some(LOOPBACK_IFACE),
            sends: SendKeys {
                bind: Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))),
                ..SendKeys::default()
            },
            ..SocketConfig::default()
        };
        #[cfg(feature = "multicast-locator-keys")]
        let too_far = SocketConfig {
            iface: Some(LOOPBACK_IFACE),
            sends: SendKeys {
                ttl: Some(256),
                ..SendKeys::default()
            },
            ..SocketConfig::default()
        };
        for (cfg, refused) in [
            (requires, PlanError::NoInterfaceChosen),
            (other_join, PlanError::Join),
            #[cfg(feature = "multicast-locator-keys")]
            (other_bind, PlanError::Bind),
            #[cfg(feature = "multicast-locator-keys")]
            (too_far, PlanError::Ttl(256)),
        ] {
            assert_eq!(Plan::of_link(IpAddr::V4(GROUP), &cfg).err(), Some(refused));
            assert!(
                matches!(
                    bind_link::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, &cfg),
                    Err(MulticastError::Plan(e)) if e == refused
                ),
                "{refused:?}"
            );
        }
    }

    /// A link's sender is made from the link's plan: bound to the address the plan filled, leaving
    /// by it, the loopback policy and the hop limit applied, aimed at the group on the port it is
    /// handed, and never blocking. Turned red by a sender that reads keys of its own, or by one
    /// whose send waits in the kernel.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_links_sender_is_made_from_the_links_plan() {
        // A build without `multicast-loopback` sets none, and the socket keeps the system's, on.
        #[cfg(feature = "multicast-loopback")]
        let (loopback, looped) = (Loopback::Off, 0);
        #[cfg(not(feature = "multicast-loopback"))]
        let (loopback, looped) = (Loopback::OsDefault, 1);
        let cfg = SocketConfig {
            iface: Some(LOOPBACK_IFACE),
            #[cfg(feature = "multicast-locator-keys")]
            sends: SendKeys {
                ttl: Some(3),
                ..SendKeys::default()
            },
            loopback,
            ..SocketConfig::default()
        };
        let mut link = Plan::unpinned(IpAddr::V4(GROUP));
        let hops = link.link_into(&cfg).expect("a plan on the loopback");
        let sender = sent_from::<PosixUdpSocket>(&link, cfg.loopback, hops, 7446)
            .expect("a link's sender on the loopback");
        assert_eq!(sender.peer, SocketAddr::from((GROUP, 7446)));
        assert_eq!(sender.socket.local().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_ne!(sender.socket.local().port(), 0);
        let egress = option(
            &sender.socket,
            libc::IPPROTO_IP,
            libc::IP_MULTICAST_IF,
            libc::in_addr { s_addr: 0 },
        );
        assert_eq!(
            Ipv4Addr::from(egress.s_addr.to_ne_bytes()),
            Ipv4Addr::LOCALHOST
        );
        // A build without `multicast-locator-keys` sets no hop limit: the system's, one subnet.
        assert_eq!(
            option(&sender.socket, libc::IPPROTO_IP, libc::IP_MULTICAST_TTL, -1),
            if cfg!(feature = "multicast-locator-keys") {
                3
            } else {
                1
            }
        );
        assert_eq!(
            option(
                &sender.socket,
                libc::IPPROTO_IP,
                libc::IP_MULTICAST_LOOP,
                -1
            ),
            looped
        );
        assert!(nonblocking(&sender.socket));
    }

    /// What shapes a multicast datagram `socket` sends: the address of the interface it leaves by
    /// and its hop limit.
    fn sends_by(socket: &PosixUdpSocket) -> (Ipv4Addr, c_int) {
        let egress = option(
            socket,
            libc::IPPROTO_IP,
            libc::IP_MULTICAST_IF,
            libc::in_addr { s_addr: 0 },
        );
        (
            Ipv4Addr::from(egress.s_addr.to_ne_bytes()),
            option(socket, libc::IPPROTO_IP, libc::IP_MULTICAST_TTL, -1),
        )
    }

    /// A link's joined socket, which it sends nothing on, is left as the system made it, and its
    /// send socket leaves by the link's interface. Turned red by a joined socket given an egress.
    #[test]
    fn a_links_joined_socket_is_given_nothing_that_shapes_a_send() {
        let cfg = SocketConfig {
            iface: Some(LOOPBACK_IFACE),
            ..SocketConfig::default()
        };
        let link =
            lay_link::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, &cfg).expect("a link on the loopback");
        assert_eq!(sends_by(&link.read), (Ipv4Addr::UNSPECIFIED, 1));
        assert_eq!(sends_by(&link.write), (Ipv4Addr::LOCALHOST, 1));
    }

    /// A node answers Scouts on the socket it hears them by, so that socket leaves by the first
    /// interface the config names, with the hop limit it states. Turned red by an answer socket
    /// left on the system's choice of either.
    #[test]
    fn a_scout_answer_leaves_by_its_first_interface_with_its_hop_limit() {
        let on = [Ipv4Addr::LOCALHOST.into()];
        let answer = |hops| {
            bind_scout_answer::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, AnswerOn::Named(&on), hops)
                .expect("an answer socket on the loopback")
        };
        assert_eq!(sends_by(&answer(Some(3)).socket), (Ipv4Addr::LOCALHOST, 3));
        assert_eq!(sends_by(&answer(None).socket), (Ipv4Addr::LOCALHOST, 1));
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// A socket of no host, which keeps each membership it is asked for and the interface it is
        /// told to leave by, and refuses a membership on [`Self::GONE`]. Its loopback option is the
        /// sender's, or with `KEEPS_SENDS` false the receiver's.
        struct NoHost<const KEEPS_SENDS: bool = true> {
            joins: core::cell::RefCell<Vec<(IpAddr, GroupInterface)>>,
            /// The code a membership is refused with, 0 for none.
            refuses: core::cell::Cell<c_int>,
            egress: core::cell::Cell<Option<GroupInterface>>,
            /// The bytes its receive buffer holds, `None` for a host that does not say.
            receives: core::cell::Cell<Option<u32>>,
            /// The most it holds of what it is asked for, `None` for a host that refuses.
            allows: Option<u32>,
            /// The size past which it refuses to be asked, `None` for one that refuses none.
            refuses_past: Option<u32>,
            /// The code a send is refused with, 0 for none.
            refuses_sends: alloc::sync::Arc<core::sync::atomic::AtomicI32>,
        }

        std::thread_local! {
            /// The number and the interface of each socket told by its number to leave by one.
            static LEFT_BY: core::cell::RefCell<Vec<(crate::group::SocketNumber, GroupInterface)>> =
                const { core::cell::RefCell::new(Vec::new()) };
            /// The address each joined socket was bound to hear its group by, and the group.
            static HEARD_BY: core::cell::RefCell<Vec<(Option<Ipv4Addr>, IpAddr)>> =
                const { core::cell::RefCell::new(Vec::new()) };
        }

        impl<const KEEPS_SENDS: bool> NoHost<KEEPS_SENDS> {
            /// The code this stack refuses a member's second join with.
            const MEMBER: c_int = libc::EADDRINUSE;
            /// A number of no open socket, which no egress is stated of.
            const CLOSED: crate::group::SocketNumber = 78;

            /// The address of an interface gone since it was listed.
            const GONE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 66);
        }

        impl<const KEEPS_SENDS: bool> DatagramSocket for NoHost<KEEPS_SENDS> {
            type Error = PosixNetError;
            type Carried = wz_runtime_coop::erased_socket::Present;
            type Waits = wz_runtime_coop::session_drive::NoWaits;
            type Net = ();

            fn bind(_net: &(), at: SocketAddr) -> Result<Self, PosixNetError> {
                Self::bind_shared(at)
            }

            fn local(&self) -> SocketAddr {
                SocketAddr::from((GROUP, 7446))
            }

            fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), PosixNetError> {
                match self.refuses_sends.load(core::sync::atomic::Ordering::Relaxed) {
                    0 => Ok(()),
                    code => Err(PosixNetError::Send(-1, code)),
                }
            }

            fn wait_readable(&self, _timeout_ms: c_int) {}

            fn times_out(&self) -> bool {
                false
            }

            fn receive_room(&self) -> wz_runtime_coop::udp_link::ReceiveRoom {
                use wz_runtime_coop::udp_link::ReceiveRoom;
                let bytes = self.receives.get();
                bytes.map_or(ReceiveRoom::UNTOLD, |bytes| ReceiveRoom { bytes, beside: 1 })
            }

            fn recv_waiting_by(
                &self,
                _right: wz_runtime_coop::read_right::ReadRight<'_>,
                _buf: &mut [u8],
            ) -> Result<Option<Received>, PosixNetError> {
                Ok(None)
            }

            fn try_recv_by(
                &self,
                _right: wz_runtime_coop::read_right::ReadRight<'_>,
                _buf: &mut [u8],
            ) -> Result<Option<Received>, PosixNetError> {
                Ok(None)
            }

            fn lost_cause_of(_: &PosixNetError) -> Option<wz_session_core::link::LostCause> {
                None
            }

            fn lost_datagram(
                error: &PosixNetError,
            ) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
                PosixUdpSocket::lost_datagram(error)
            }

            fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
                DatagramSocket::local(self)
            }

            fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
                false
            }
        }

        impl<const KEEPS_SENDS: bool> MulticastSocket for NoHost<KEEPS_SENDS> {
            #[cfg(feature = "multicast-loopback")]
            const LOOPBACK_OFF_KEEPS_SENDS: bool = KEEPS_SENDS;

            fn bind_shared(_at: SocketAddr) -> Result<Self, PosixNetError> {
                Ok(Self {
                    joins: core::cell::RefCell::default(),
                    refuses: core::cell::Cell::new(0),
                    egress: core::cell::Cell::new(None),
                    receives: core::cell::Cell::new(None),
                    allows: None,
                    refuses_past: None,
                    refuses_sends: alloc::sync::Arc::default(),
                })
            }

            fn bind_hearing(at: SocketAddr, hears: &Hears) -> Result<Self, PosixNetError> {
                HEARD_BY.with_borrow_mut(|heard| heard.push((hears.on, hears.group)));
                Self::bind_shared(at)
            }

            fn join_group(&self, group: IpAddr, on: GroupInterface) -> Result<(), PosixNetError> {
                self.joins.borrow_mut().push((group, on));
                if on == GroupInterface::V4(Self::GONE) {
                    return Err(PosixNetError::Membership(libc::ENODEV));
                }
                match self.refuses.get() {
                    0 => Ok(()),
                    code => Err(PosixNetError::Membership(code)),
                }
            }

            fn set_multicast_interface(&self, on: GroupInterface) -> Result<(), PosixNetError> {
                self.egress.set(Some(on));
                Ok(())
            }

            fn set_multicast_hops(&self, _hops: u8) -> Result<(), PosixNetError> {
                Ok(())
            }

            fn source_toward(&self, _to: SocketAddr) -> Result<SocketAddr, PosixNetError> {
                Ok(self.local())
            }

            fn ask_receive_buffer(&self, bytes: u32) {
                if self.refuses_past.is_some_and(|past| bytes > past) {
                    return;
                }
                if let Some(most) = self.allows {
                    self.receives.set(Some(bytes.min(most)));
                }
            }

            fn interface_family() -> PosixNetError {
                PosixNetError::InterfaceFamily
            }

            fn is_member_already(error: &PosixNetError) -> bool {
                *error == PosixNetError::Membership(Self::MEMBER)
            }

            unsafe fn leave_by(
                number: crate::group::SocketNumber,
                on: GroupInterface,
            ) -> Result<(), PosixNetError> {
                if number == Self::CLOSED {
                    return Err(PosixNetError::MulticastOption(libc::EBADF));
                }
                LEFT_BY.with_borrow_mut(|left| left.push((number, on)));
                Ok(())
            }

            fn make_nonblocking(&self) -> Result<(), PosixNetError> {
                Ok(())
            }

            fn set_multicast_loopback(&self, _on: bool) -> Result<(), PosixNetError> {
                Ok(())
            }

            fn set_traffic_class(&self, _class: u32) -> Result<bool, PosixNetError> {
                Ok(true)
            }

            // As a host's poll answers: a socket whose own buffer is full is not writable, and one the
            // host has no buffer for is.
            fn wait_writable(&self, _timeout_us: u64) -> bool {
                self.refuses_sends.load(core::sync::atomic::Ordering::Relaxed) != libc::EAGAIN
            }

            fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
                None
            }
        }

        /// A link of one group binds one joined socket to hear it by the address it joins it on, in
        /// each of its forms, and holds no row of others. One of several binds a socket for each on a
        /// host that lets one be bound to its group, and is refused there to a holder that reads one
        /// socket; elsewhere its one socket hears them all. Turned red by a link bound to share its
        /// port and told nothing of what it hears, by a group left out, by a row taken for one group,
        /// or by a holder handed sockets it does not read.
        #[test]
        fn a_links_joined_sockets_are_bound_to_hear_each_group_on_its_interface() {
            let others = [[224, 0, 0, 233], [224, 0, 0, 234]].map(IpAddr::from);
            let group = IpAddr::V4(GROUP);
            let cfg = |joins| SocketConfig {
                iface: Some(LOOPBACK_IFACE),
                extra_joins: joins,
                ..SocketConfig::default()
            };
            let heard = || HEARD_BY.with_borrow_mut(core::mem::take);
            let by_its_address = |group| (Some(Ipv4Addr::LOCALHOST), group);
            for form in [lay_link::<NoHost>, bind_link::<NoHost>] {
                let link = form(group, 7446, &cfg(&[])).expect("a link of one group");
                assert_eq!(heard(), [by_its_address(group)]);
                assert!(link.beside.is_none());
            }

            let laid = lay_link::<NoHost>(group, 7446, &cfg(&others));
            let bound = bind_link::<NoHost>(group, 7446, &cfg(&others)).expect("a link of three");
            if cfg!(any(target_os = "linux", target_os = "android")) {
                assert_eq!(laid.err(), Some(PlanError::JoinsUnread.into()));
                let every = [group, others[0], others[1]].map(by_its_address);
                assert_eq!(heard(), every);
                assert_eq!(bound.beside.each().count(), others.len());
            } else {
                assert!(laid.is_ok());
                assert_eq!(heard(), [by_its_address(group); 2]);
            }
        }

        /// A group named twice, as the link's own or in two `#join=` values, is refused, as the kernel
        /// refuses one socket a second membership of it. Turned red by a link that is handed each
        /// datagram of it twice, by two sockets.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        #[test]
        fn a_group_a_link_joins_twice_is_refused() {
            let other = IpAddr::from([224, 0, 0, 233]);
            let link = |joins| {
                let cfg = SocketConfig {
                    iface: Some(LOOPBACK_IFACE),
                    extra_joins: joins,
                    ..SocketConfig::default()
                };
                bind_link::<NoHost>(IpAddr::V4(GROUP), 7446, &cfg).err()
            };
            let once = [other];
            assert_eq!(link(&once), None, "CONTROL");
            let twice = [[IpAddr::V4(GROUP), other], [other, other]];
            for joins in &twice {
                assert_eq!(link(joins), Some(PlanError::JoinedTwice.into()), "{joins:?}");
            }
        }

        /// The sockets of a link laid again take the places of the old ones where there are as many and the
        /// host puts each there: not where one is over on either side, and not where the host refuses one,
        /// as this one refuses each. Turned red by a socket left over and told as taken
        /// (`OwnSockets::is_replaced_by`), or by a refusal passed over.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        #[test]
        fn a_link_laid_again_takes_the_place_of_as_many_sockets() {
            let others = [[224, 0, 0, 233], [224, 0, 0, 234]].map(IpAddr::from);
            let beside = |count| {
                let cfg = SocketConfig {
                    iface: Some(LOOPBACK_IFACE),
                    extra_joins: &others[..count],
                    ..SocketConfig::default()
                };
                let link = bind_link::<NoHost>(IpAddr::V4(GROUP), 7446, &cfg);
                link.expect("a link").beside
            };
            for (old, new, taken) in [
                (0, 0, true),
                (0, 1, false),
                (1, 0, false),
                (1, 1, false),
                (1, 2, false),
            ] {
                assert_eq!(beside(old).is_replaced_by(beside(new)), taken, "{old} {new}");
            }
        }

        /// What a group's `transport` tells its sender of each refusal of its socket, which the test
        /// states in `refuses`: no room, by either of the host's codes for it, is a datagram to
        /// offer again, any other refusal of the datagram loses it, and the link stands through
        /// both; a socket that has ended ends the link.
        fn assert_each_refusal_told(
            transport: &mut impl GroupTransport,
            refuses: &core::sync::atomic::AtomicI32,
        ) {
            let refuse = |code| refuses.store(code, core::sync::atomic::Ordering::Relaxed);
            for (code, made, waits) in [
                (libc::EAGAIN, GroupSend::Full, true),
                (libc::ENOBUFS, GroupSend::Full, false),
                (libc::EMSGSIZE, GroupSend::Failed, false),
                (libc::EPERM, GroupSend::Failed, false),
            ] {
                refuse(code);
                assert_eq!(transport.try_send_to_group(b"datagram"), made, "{code}");
                assert_eq!(transport.wait_for_room(1_000), !waits, "{code}");
                assert!(transport.carrier_up(), "{code}");
                refuse(0);
                assert!(transport.wait_for_room(1_000));
                assert_eq!(transport.try_send_to_group(b"datagram"), GroupSend::Sent);
            }
            refuse(libc::EBADF);
            assert_eq!(transport.try_send_to_group(b"datagram"), GroupSend::Lost);
            assert!(!transport.carrier_up());
            transport.close();
            assert_eq!(transport.try_send_to_group(b"left"), GroupSend::Failed);
        }

        /// The fixed-memory node's transport tells its sender a socket with no room apart from a
        /// datagram sent, lost or the link's end, by the one table of refused datagram sends. Turned
        /// red by a refusal for room answered as any other, either code of it among them, or by a
        /// wait answered with room there is not.
        #[test]
        fn a_laid_transport_tells_a_socket_with_no_room() {
            let group = SocketAddr::from((GROUP, 7446));
            let socket = || <NoHost as MulticastSocket>::bind_shared(group).expect("a socket");
            let write = socket();
            let refuses = write.refuses_sends.clone();
            let mut transport = crate::group::GroupSockets::<NoHost, 64>::laid(LinkSockets {
                read: socket(),
                beside: Beside::NONE,
                write,
                group,
                destinations: Destinations::unjudged(),
                stands: None,
            });
            assert_each_refusal_told(&mut transport, &refuses);
            assert_eq!(
                transport.failure(),
                Some(PosixNetError::Send(-1, libc::EBADF))
            );
        }

        /// The send half of a heap node's group tells the same of each refusal. Turned red as the
        /// fixed-memory node's is.
        #[test]
        fn a_halved_transport_tells_a_socket_with_no_room() {
            let group = SocketAddr::from((GROUP, 7446));
            let socket = || <NoHost as MulticastSocket>::bind_shared(group).expect("a socket");
            let write = socket();
            let refuses = write.refuses_sends.clone();
            let rx = GroupRx::lent_or_own(None, || alloc::vec![0; 64]);
            let mut halves = HostGroupTransport::<NoHost>::halves(
                socket(),
                write,
                group,
                rx,
                1,
                Destinations::unjudged(),
            )
            .expect("the host has room");
            assert_each_refusal_told(&mut halves.transport, &refuses);
        }

        /// A link whose interface returned is in each group of its locator again by the sockets it
        /// has: every one is asked for on the interface it was joined on, the link leaves by it
        /// again, and it stays up, whether the system lost the memberships or kept them. One the
        /// system refuses the group, or the interface to leave by, is ended, to be joined anew.
        /// Turned red by a member's refusal read as the group's loss (`MulticastSocket::is_member_already`),
        /// a refused join passed over, a `#join=` group left out or a sender left as it was
        /// (`HostGroupReceive::join_in_place`), and by a link ended at each return.
        #[test]
        fn a_link_whose_interface_returned_joins_again_on_the_sockets_it_has() {
            use wz_session_core::group_locator::parse_group_locator;
            use wz_session_core::locator_grammar::PairRule;

            const SENDER: crate::group::SocketNumber = 77;
            let own = Ipv4Addr::new(10, 0, 0, 5);
            let beside = Ipv4Addr::new(239, 255, 77, 10);
            let joins = cfg!(feature = "multicast-locator-keys");
            let key = if joins { ";join=239.255.77.10" } else { "" };
            let text = alloc::format!("udp/{GROUP}:7446#iface=lan2{key}");
            let named = parse_group_locator(&text, PairRule::OF_THE_BUILD).expect("a group");
            let group = named.udp().expect("a udp group");
            let on = GroupInterface::V4(own);
            let every: Vec<_> = (core::iter::once(GROUP).chain(joins.then_some(beside)))
                .map(|group| (IpAddr::V4(group), on))
                .collect();
            for (refuses, sender, returns) in [
                (0, SENDER, true),
                (<NoHost>::MEMBER, SENDER, true),
                (libc::ENODEV, SENDER, false),
                (0, <NoHost>::CLOSED, false),
            ] {
                let case = alloc::format!("{refuses} {sender}");
                LEFT_BY.take();
                let read = <NoHost as MulticastSocket>::bind_shared(SocketAddr::from((GROUP, 7446)))
                    .expect("a socket");
                read.refuses.set(refuses);
                let mut half = HostGroupReceive::of(
                    read,
                    SocketAddr::from((own, 7_700)),
                    (GroupRx::<Vec<u8>>::lent_or_own(None, || alloc::vec![0; 1]), 1),
                    Destinations::unjudged(),
                    Carrier::up(Some(sender)).expect("the heap has room"),
                    false,
                );
                half.stand_on(Some(Stands {
                    index: 6,
                    laid: Laid::Name,
                    loopback: Loopback::OsDefault,
                    prefix: None,
                    given: Some(crate::interfaces::GivenAddress::stated(IpAddr::V4(own), 9, 40)),
                    pinned: true,
                }));
                let look = InterfaceLook {
                    group: Some(group),
                    refused: true,
                    lays_again: false,
                };
                let looked = half.come_to(Standing::Returned, look);
                let (told, left) = if returns {
                    (LookedAt::Returned, Vec::from([(SENDER, on)]))
                } else {
                    (LookedAt::Stands, Vec::new())
                };
                assert_eq!(looked, told, "{case}");
                assert_eq!(half.failed(), !returns, "{case}");
                assert_eq!(LEFT_BY.take(), left, "{case}");
                let asked = half.read.as_ref().expect("the socket it had").joins.take();
                let reached = if refuses == libc::ENODEV { 1 } else { every.len() };
                assert_eq!(asked, every[..reached], "{case}");
            }
        }

        /// A joined socket is widened to what a group needs, or to what its host allows of it, and never
        /// to less than it has. Turned red by a socket left on a default that is
        /// smaller, by one that loses a larger one, and by a refusal that changes what it holds.
        #[test]
        fn a_joined_socket_is_widened_to_two_messages_and_never_narrowed() {
            let widened = |holds, allows| {
                let [read, write] = [(); 2].map(|()| {
                    let socket = <NoHost>::bind_shared(SocketAddr::from((GROUP, 7446)));
                    NoHost {
                        receives: core::cell::Cell::new(holds),
                        allows,
                        ..socket.expect("a socket of no host")
                    }
                });
                widen_receive(&read, &write);
                read.receives.get()
            };
            let (asked, small) = (GROUP_RECEIVE_BYTES, GROUP_RECEIVE_BYTES / 4);
            for (holds, allows, held) in [
                (Some(small), Some(u32::MAX), Some(asked)),
                (Some(small), Some(2 * small), Some(2 * small)),
                (Some(2 * small), Some(small), Some(2 * small)),
                (Some(small), None, Some(small)),
                (Some(2 * asked), Some(u32::MAX), Some(2 * asked)),
                (None, None, None),
            ] {
                assert_eq!(widened(holds, allows), held, "{holds:?} {allows:?}");
            }
        }

        /// A group is asked for no less than 1.25 MiB, and a host that refuses a size past its maximum
        /// is asked for half as much until it takes one, the bytes it then holds being told where they
        /// are short of the need. Turned red by a build of short messages that widens to less, by a
        /// refusal left as it was, and by a shortfall told of no socket.
        #[test]
        fn a_host_that_refuses_a_size_is_asked_for_half_of_it_again() {
            const { assert!(GROUP_RECEIVE_BYTES >= 1_310_720) };
            let widened = |holds: u32, refuses_past| {
                let [read, write] = [(); 2].map(|()| {
                    let socket = <NoHost>::bind_shared(SocketAddr::from((GROUP, 7446)));
                    NoHost {
                        receives: core::cell::Cell::new(Some(holds)),
                        allows: Some(u32::MAX),
                        refuses_past,
                        ..socket.expect("a socket of no host")
                    }
                });
                let short = widen_receive(&read, &write);
                (read.receives.get(), short)
            };
            let (asked, small) = (GROUP_RECEIVE_BYTES, GROUP_RECEIVE_BYTES / 16);
            assert_eq!(widened(small, None), (Some(asked), None), "CONTROL");
            let half = Some(asked / 2);
            assert_eq!(widened(small, Some(asked / 2)), (half, half));
            let quarter = Some(asked / 4);
            assert_eq!(widened(small, Some(asked / 4 + 1)), (quarter, quarter));
            assert_eq!(widened(small, Some(small)), (Some(small), Some(small)));
        }

        /// A stated receive buffer under the least is refused for good before any socket is made,
        /// and one at the least goes on to the host, which here sizes no socket (the CONTROL). Turned
        /// red by a size taken as stated.
        #[cfg(feature = "stream-socket-buffers")]
        #[test]
        fn a_receive_buffer_stated_under_the_least_is_refused() {
            let laid = |receive| {
                let cfg = SocketConfig {
                    iface: Some(LOOPBACK_IFACE),
                    buffers: StreamBuffers {
                        send: None,
                        receive: Some(receive),
                    },
                    ..SocketConfig::default()
                };
                lay_link::<NoHost>(IpAddr::V4(GROUP), 7446, &cfg).err()
            };
            assert_eq!(
                laid(LEAST_STATED_RECEIVE_BYTES - 1),
                Some(MulticastError::Plan(PlanError::ReceiveBufferSmall(
                    LEAST_STATED_RECEIVE_BYTES - 1
                )))
            );
            assert!(PlanError::ReceiveBufferSmall(1).lasts());
            assert_eq!(
                laid(LEAST_STATED_RECEIVE_BYTES),
                Some(MulticastError::Plan(PlanError::UnsizedStack)),
                "CONTROL"
            );
        }

        /// A stated receive buffer under a group's need is told, and one at it or past it is not, nor
        /// an unstated one (the CONTROL). Turned red by a bound read one byte off.
        #[cfg(feature = "stream-socket-buffers")]
        #[test]
        fn a_stated_receive_buffer_short_of_a_groups_need_is_told() {
            let under = GROUP_RECEIVE_BYTES - 1;
            assert_eq!(
                short_of_need(Some(LEAST_STATED_RECEIVE_BYTES)),
                Some(LEAST_STATED_RECEIVE_BYTES)
            );
            assert_eq!(short_of_need(Some(under)), Some(under));
            assert_eq!(short_of_need(Some(GROUP_RECEIVE_BYTES)), None);
            assert_eq!(short_of_need(None), None, "CONTROL: none stated");
        }

        /// Off is the receiver's choice, which the open tells, only where the socket option is the
        /// receiver's: on and the system's own are told nowhere, and neither is off where the option
        /// is the sender's (the CONTROL). Turned red by off told of on a host whose option is the
        /// sender's.
        #[cfg(feature = "multicast-loopback")]
        #[test]
        fn loopback_off_is_the_receivers_choice_where_the_option_is() {
            assert!(off_is_the_receivers(Loopback::Off, false));
            assert!(!off_is_the_receivers(Loopback::Off, true), "CONTROL");
            for loopback in [Loopback::On, Loopback::OsDefault] {
                assert!(!off_is_the_receivers(loopback, false), "{loopback:?}");
            }
        }

        /// A link under loopback off is laid on a host of either option: where it is the receiver's,
        /// off means what that host's option does, which the open tells and does not refuse. Turned
        /// red by off refused for the option's side.
        #[cfg(feature = "multicast-loopback")]
        #[test]
        fn a_link_under_loopback_off_is_laid_where_the_option_is_the_receivers() {
            let cfg = SocketConfig {
                iface: Some(LOOPBACK_IFACE),
                loopback: Loopback::Off,
                ..SocketConfig::default()
            };
            let group = IpAddr::V4(GROUP);
            assert_eq!(
                lay_link::<NoHost<false>>(group, 7446, &cfg).err(),
                None
            );
            assert_eq!(lay_link::<NoHost>(group, 7446, &cfg).err(), None, "CONTROL");
        }

        /// A link whose locator states a buffer is refused for good on a stack that sizes no socket,
        /// and one that states none (the CONTROL) is laid there. Turned red by a buffer dropped with
        /// no word.
        #[cfg(feature = "stream-socket-buffers")]
        #[test]
        fn a_stack_that_sizes_no_socket_refuses_a_link_that_states_a_buffer() {
            let laid = |buffers| {
                let cfg = SocketConfig {
                    iface: Some(LOOPBACK_IFACE),
                    buffers,
                    ..SocketConfig::default()
                };
                lay_link::<NoHost>(IpAddr::V4(GROUP), 7446, &cfg).err()
            };
            assert_eq!(laid(StreamBuffers::NONE), None, "CONTROL");
            for (send, receive) in [(Some(8_192), None), (None, Some(LEAST_STATED_RECEIVE_BYTES))] {
                assert_eq!(
                    laid(StreamBuffers { send, receive }),
                    Some(MulticastError::Plan(PlanError::UnsizedStack))
                );
            }
            assert!(PlanError::UnsizedStack.lasts());
        }

        /// A node hears the Scouts of a group on each interface its config names, the first of them
        /// the one its socket leaves by, a membership refused on one costing the others nothing.
        /// Where the config names none, an IPv4 group is joined on every interface of the host beside
        /// the system's choice, and an IPv6 one on the system's choice alone, as upstream joins it.
        /// Turned red by an answer socket that joins on its first interface alone, stops at a refused
        /// one, or leaves an IPv6 group to the system where the config names an interface.
        #[test]
        fn a_scout_answer_is_heard_on_each_interface_the_config_names() {
            let (first, second) = (Ipv4Addr::new(192, 0, 2, 7), Ipv4Addr::new(198, 51, 100, 9));
            let heard = |group: IpAddr, on: AnswerOn<'_>| {
                let socket = bind_scout_answer::<NoHost>(group, 7446, on, None)
                    .expect("no refusal ends the open")
                    .socket;
                (socket.joins.take(), socket.egress.get())
            };
            let v4 = |on: &[Ipv4Addr]| -> Vec<(IpAddr, GroupInterface)> {
                on.iter()
                    .map(|on| (IpAddr::V4(GROUP), GroupInterface::V4(*on)))
                    .collect()
            };
            let named = [first, <NoHost>::GONE, second];
            let on = named.map(MulticastInterface::from);
            assert_eq!(
                heard(IpAddr::V4(GROUP), AnswerOn::Named(&on)),
                (v4(&named), Some(GroupInterface::V4(first)))
            );
            assert_eq!(
                heard(IpAddr::V4(GROUP), AnswerOn::Named(&[])),
                (v4(&[Ipv4Addr::UNSPECIFIED]), None),
                "a text that names no IPv4 interface leaves the choice to the system"
            );
            let every = [first, second].map(MulticastInterface::from);
            assert_eq!(
                heard(IpAddr::V4(GROUP), AnswerOn::Every(&every)),
                (v4(&[Ipv4Addr::UNSPECIFIED, first, second]), None)
            );
            let v6 = |on: &[u32]| -> Vec<(IpAddr, GroupInterface)> {
                on.iter()
                    .map(|on| (IpAddr::V6(GROUP_V6), GroupInterface::Index(*on)))
                    .collect()
            };
            let on = [4, 7].map(|index| MulticastInterface {
                index,
                address: IpAddr::V6(Ipv6Addr::LOCALHOST),
            });
            assert_eq!(
                heard(IpAddr::V6(GROUP_V6), AnswerOn::Named(&on)),
                (v6(&[4, 7]), Some(GroupInterface::Index(4)))
            );
            for unnamed in [AnswerOn::Named(&[]), AnswerOn::Every(&on)] {
                assert_eq!(
                    heard(IpAddr::V6(GROUP_V6), unnamed),
                    (v6(&[0]), None),
                    "{unnamed:?}"
                );
            }
        }
    }

    /// Whether `socket` returns at once from a call that would wait.
    fn nonblocking(socket: &PosixUdpSocket) -> bool {
        // SAFETY: a plain system call on the socket's own descriptor.
        let flags = unsafe { libc::fcntl(socket.fd(), libc::F_GETFL) };
        flags & libc::O_NONBLOCK != 0
    }

    /// A link's rule keeps what was sent to its group or to one of its `#join=` groups, on its
    /// interface where it is pinned to one, and nothing else; a rule of no `#join=` group keeps its
    /// group alone, on any interface where it is pinned to none. Turned red by a rule that leaves
    /// out the group or a `#join=` group, or keeps another group's.
    #[test]
    fn a_rule_keeps_its_group_and_each_join_and_no_other() {
        let first = IpAddr::V4(Ipv4Addr::new(239, 255, 77, 43));
        let second = IpAddr::V4(Ipv4Addr::new(239, 255, 77, 44));
        let other = IpAddr::V4(Ipv4Addr::new(239, 255, 77, 45));
        let group = IpAddr::V4(GROUP);
        let sent = |to: IpAddr, interface: Option<u32>| Arrival {
            len: 1,
            from: SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
            cut: false,
            to: Some(to),
            interface,
        };
        let link = Destinations::of_groups(group, &[first, second], Some(3));
        for kept in [group, first, second] {
            assert!(link.keeps(&sent(kept, Some(3))), "{kept}");
        }
        assert!(!link.keeps(&sent(other, Some(3))), "another group");
        assert!(!link.keeps(&sent(group, Some(4))), "another interface");
        let alone = Destinations::of_groups(group, &[], None);
        assert!(alone.keeps(&sent(group, Some(4))), "any interface");
        assert!(!alone.keeps(&sent(first, Some(4))), "no #join= group");
    }

    /// A link laid from its plan alone (`lay_link`, the fixed-memory node's) waits in its receives
    /// alone, and the heap profile's (`bind_link`) in no call, the plan the same: the same group,
    /// written to on the joined socket's port. Turned red by a sender either leaves blocking, a
    /// joined socket the lay makes non-blocking or the bind leaves blocking, or another plan.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_laid_link_waits_in_its_receives_alone_and_a_bound_link_in_none() {
        // Both links join the group on no interface, which takes a multicast route the host need
        // not have: the network made for them has one.
        if wz_codegen_build::enter_network(
            "multicast-loopback",
            &wz_codegen_build::libtest_name!(
                a_laid_link_waits_in_its_receives_alone_and_a_bound_link_in_none
            ),
            &[],
        ) == wz_codegen_build::NetworkRun::RanInChild
        {
            return;
        }
        let cfg = SocketConfig::default();
        let laid = lay_link::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, &cfg)
            .expect("a link laid on the host's interface");
        assert!(!nonblocking(&laid.read) && nonblocking(&laid.write));
        assert_eq!(
            laid.group,
            SocketAddr::from((GROUP, laid.read.local().port()))
        );
        let bound = bind_link::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, &cfg)
            .expect("a link bound on the host's interface");
        assert!(nonblocking(&bound.read) && nonblocking(&bound.write));
        assert_eq!(
            bound.group,
            SocketAddr::from((GROUP, bound.read.local().port()))
        );
        assert_eq!(laid.write.local().ip(), bound.write.local().ip());
    }

    /// A link on the loopback's all-hosts group on port 0, pinned to the loopback by its name, as
    /// the session tests of the host name one, is bound, joined and sends to its group. Turned red
    /// by a link the loopback refuses at its bind, its join, its egress or its first send.
    #[cfg(target_os = "linux")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_link_pinned_to_the_loopback_by_name_binds_joins_and_sends() {
        let cfg = SocketConfig {
            iface: Some("lo"),
            ..SocketConfig::default()
        };
        let link = bind_link::<PosixUdpSocket>(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)), 0, &cfg)
            .expect("a link bound on the loopback");
        assert_ne!(link.group.port(), 0, "the port the host gave");
        link.write
            .send_to(link.group, b"join")
            .expect("a datagram sent to the group");
    }

    /// A link whose locator states the buffers of its sockets has its joined socket hold the receive
    /// buffer and its sender the send buffer, read back from the kernel, each other buffer left the
    /// host's, and one that states none holds no smaller receive buffer than a socket the host opens.
    /// Turned red by a link that opens on the host's buffers whatever its locator states, and by one
    /// widened past the receive buffer its locator states.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_links_two_sockets_hold_the_buffers_its_locator_states() {
        let held = |buffers| {
            let cfg = SocketConfig {
                iface: Some(LOOPBACK_IFACE),
                buffers,
                ..SocketConfig::default()
            };
            let link = lay_link::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, &cfg)
                .expect("a link on the loopback");
            [&link.read, &link.write].map(|socket| {
                [libc::SO_RCVBUF, libc::SO_SNDBUF]
                    .map(|name| option(socket, libc::SOL_SOCKET, name, -1))
            })
        };
        let plain = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .expect("a socket on the loopback");
        let host = [libc::SO_RCVBUF, libc::SO_SNDBUF]
            .map(|name| option(&plain, libc::SOL_SOCKET, name, -1));
        assert!(host.iter().all(|bytes| *bytes > 0));
        let [[unstated, read_sends], [_, write_sends]] = held(StreamBuffers::NONE);
        assert_eq!([read_sends, write_sends], [host[1]; 2]);
        assert!(
            unstated >= host[0],
            "{unstated} against the host's {host:?}"
        );
        // A Linux host doubles what it is asked for, for the records it charges.
        let given = |asked: c_int| {
            if cfg!(any(target_os = "linux", target_os = "android")) {
                2 * asked
            } else {
                asked
            }
        };
        let [host_receives, host_sends] = host;
        // The least a locator may state, which the host holds to its own maximum: what it gives a
        // socket asked that size.
        let probe = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .expect("a probe socket");
        let asked = StreamBuffers {
            send: None,
            receive: Some(LEAST_STATED_RECEIVE_BYTES),
        };
        DatagramSocket::size_buffers(&probe, asked)
            .expect("a socket the host sizes")
            .expect("the probe sized");
        let received = option(&probe, libc::SOL_SOCKET, libc::SO_RCVBUF, -1);
        assert_eq!(
            held(StreamBuffers {
                send: Some(16_384),
                receive: Some(LEAST_STATED_RECEIVE_BYTES),
            }),
            [[received, host_sends], [host_receives, given(16_384)]]
        );
    }

    /// A link whose group is not one is not joined: the kernel refuses the membership, and the
    /// refusal is the socket's.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_link_to_an_address_that_is_no_group_is_refused_by_the_kernel() {
        let cfg = SocketConfig {
            iface: Some(LOOPBACK_IFACE),
            ..SocketConfig::default()
        };
        assert!(matches!(
            bind_link::<PosixUdpSocket>(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 0, &cfg),
            Err(MulticastError::Socket(PosixNetError::Membership(
                libc::EINVAL
            )))
        ));
    }

    /// A link that states `#dscp=` marks the socket it sends on with the value as written and
    /// leaves the one it reads the group on alone, and one that states none marks neither. Turned
    /// red by a link that marks its joined socket, or that drops the class it was given.
    #[cfg(feature = "multicast-locator-keys")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_link_marks_what_it_sends_with_the_class_it_states() {
        let class = |socket: &PosixUdpSocket| option(socket, libc::IPPROTO_IP, libc::IP_TOS, -1);
        for (dscp, sent_with) in [(Some(0x28), 0x28), (None, 0)] {
            let cfg = SocketConfig {
                iface: Some(LOOPBACK_IFACE),
                sends: SendKeys {
                    dscp,
                    ..SendKeys::default()
                },
                ..SocketConfig::default()
            };
            let link = lay_link::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, &cfg)
                .expect("a link on the loopback");
            assert_eq!(
                (class(&link.write), class(&link.read)),
                (sent_with, 0),
                "{dscp:?}"
            );
        }
    }

    /// What a link's reader keeps, on a host whose IPv6 sockets hear a group from every interface
    /// (Linux): an IPv6 link pinned to an interface keeps its group's datagrams of that interface
    /// alone, and an IPv4 one, which the host hands no other, judges none unless the build judges
    /// every link's (`group-destinations`). Turned red by an IPv6 link that judges none, one that
    /// keeps its group whichever interface brought it, or an IPv4 one that pays for the judging.
    #[cfg(target_os = "linux")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn an_ipv6_link_keeps_its_interfaces_datagrams_alone() {
        let cfg = SocketConfig {
            iface: Some("lo"),
            ..SocketConfig::default()
        };
        let index = iface_selector("lo", true)
            .expect("the loopback holds ::1")
            .index;
        let v6 = IpAddr::V6(GROUP_V6);
        let link = bind_link::<PosixUdpSocket>(v6, 0, &cfg).expect("a link on the loopback");
        assert_eq!(
            link.destinations,
            Destinations::of_groups(v6, &[], Some(index))
        );
        let link = bind_link::<PosixUdpSocket>(IpAddr::V4(GROUP), 0, &cfg)
            .expect("a link on the loopback");
        assert_eq!(
            link.destinations.judges(),
            cfg!(feature = "group-destinations") && !PosixUdpSocket::HEARS_ITS_OWN
        );
    }

    /// A link's joined socket never chooses by its memberships while it shares its port by
    /// `SO_REUSEPORT`, under which the kernel may hand its datagram to another link of the port: two
    /// nodes of one host on one port then hear each other's group or network, and not their own.
    /// Turned red by either asked of a socket with the other.
    #[cfg(target_os = "linux")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_link_never_chooses_by_its_memberships_on_a_port_it_shares() {
        let cfg = SocketConfig {
            iface: Some("lo"),
            ..SocketConfig::default()
        };
        let group = IpAddr::V4(GROUP);
        for (form, link) in [
            ("laid", lay_link::<PosixUdpSocket>(group, 0, &cfg)),
            ("bound", bind_link::<PosixUdpSocket>(group, 0, &cfg)),
        ] {
            let read = link.expect("a link on the loopback").read;
            let every_copy: c_int = option(&read, libc::IPPROTO_IP, libc::IP_MULTICAST_ALL, -1);
            let shares: c_int = option(&read, libc::SOL_SOCKET, libc::SO_REUSEPORT, -1);
            assert_eq!(
                (every_copy, shares),
                (1, 1),
                "{form}: every copy, and its filter"
            );
        }
    }

    /// A link binds its group, whatever others it joins, an IPv6 one of a link's own scope in the zone
    /// of its interface; and one that names any group the kernel would refuse without a zone binds the
    /// wildcard, which hears each of them. Turned red by a zone given to a group of a wider scope, by one
    /// left out, or by a link bound to one of its groups with another it can bind no socket to.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_link_binds_its_group_where_each_of_its_groups_can_be_bound() {
        let v6 = |second| Ipv6Addr::new(second, 0, 0, 0, 0, 0, 0, 0x4321);
        let on = |index| {
            Some(MulticastInterface {
                index,
                address: IpAddr::V6(Ipv6Addr::LOCALHOST),
            })
        };
        let zoned = |group, zone| SocketAddr::V6(SocketAddrV6::new(group, 7446, 0, zone));
        let bound = |group: IpAddr, joins: &[IpAddr], iface| {
            let plan = Plan {
                joins,
                iface,
                ..Plan::unpinned(group)
            };
            plan.link_bind_addr(7446)
        };
        let any_v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 7446));
        let group = IpAddr::V4(GROUP);
        for joins in [&[][..], &[IpAddr::from([224, 0, 0, 9])]] {
            assert_eq!(bound(group, joins, None), SocketAddr::new(group, 7446));
        }
        for own in [0xff01, 0xff02, 0xff12] {
            assert_eq!(bound(v6(own).into(), &[], on(3)), zoned(v6(own), 3));
            assert_eq!(bound(v6(own).into(), &[], on(0)), any_v6);
            assert_eq!(bound(v6(own).into(), &[], None), any_v6);
        }
        for wider in [0xff05, 0xff0e] {
            assert_eq!(bound(v6(wider).into(), &[], on(3)), zoned(v6(wider), 0));
        }
        let (own, wider) = (v6(0xff02), v6(0xff05));
        assert_eq!(bound(own.into(), &[wider.into()], on(3)), zoned(own, 3));
        assert_eq!(bound(wider.into(), &[own.into()], on(3)), zoned(wider, 0));
        assert_eq!(bound(wider.into(), &[own.into()], on(0)), any_v6);
    }

    /// A scouting socket binds its group, one of a link's own scope in the zone of the interface it
    /// is told or, told none or the system's choice, of the one an unpinned link sends on; a wider group and an IPv4 one keep what they are told. Turned red by a zone left
    /// out or taken in place of the one told.
    #[cfg(unix)]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's interfaces, which the interpreter does not have"
    )]
    fn a_scouting_socket_binds_its_group_in_the_zone_of_its_interface() {
        let on = |index| MulticastInterface {
            index,
            address: IpAddr::V6(Ipv6Addr::LOCALHOST),
        };
        let bound =
            |group: Ipv6Addr, named| Plan::scouting(IpAddr::V6(group), named).scout_bind_addr(7446);
        let zoned = |group, zone| SocketAddr::V6(SocketAddrV6::new(group, 7446, 0, zone));
        let own = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x4321);
        assert_eq!(bound(own, Some(on(3))), zoned(own, 3));
        let hosts = interfaces::link_interface(true).ok().flatten();
        let expected = zoned(own, hosts.map_or(0, |found| found.index));
        for unnamed in [None, Some(on(0))] {
            assert_eq!(bound(own, unnamed), expected, "{unnamed:?}");
        }
        for told in [None, Some(on(3))] {
            assert_eq!(bound(GROUP_V6, told), zoned(GROUP_V6, 0), "{told:?}");
            assert_eq!(Plan::scouting(IpAddr::V6(GROUP_V6), told).iface, told);
        }
        let v4 = Plan::scouting(IpAddr::V4(GROUP), None);
        assert_eq!(
            v4.scout_bind_addr(7446),
            SocketAddr::new(GROUP.into(), 7446)
        );
        assert_eq!(v4.iface, None);
    }

    /// An IPv6 link pinned by the name of an interface joins its group on that interface, by its
    /// index, and sends out of it with the hop limit it states. The membership is read by asking
    /// for it again, which the kernel refuses of a socket that holds it on that interface. Turned
    /// red by a link that joins or sends by the system's choice.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn an_ipv6_link_pinned_by_name_joins_and_sends_on_its_interface() {
        let iface = if cfg!(target_os = "linux") {
            "lo"
        } else {
            "lo0"
        };
        let cfg = SocketConfig {
            iface: Some(iface),
            #[cfg(feature = "multicast-locator-keys")]
            sends: SendKeys {
                ttl: Some(8),
                ..SendKeys::default()
            },
            ..SocketConfig::default()
        };
        let group = IpAddr::V6(GROUP_V6);
        let link = lay_link::<PosixUdpSocket>(group, 0, &cfg).expect("a link on the loopback");
        let named = iface_selector(iface, true).expect("the loopback holds ::1");
        assert_ne!(named.index, 0, "CONTROL: 0 is the system's choice");
        assert_eq!(
            link.read
                .join_group(group, GroupInterface::Index(named.index)),
            Err(PosixNetError::Membership(libc::EADDRINUSE))
        );
        let sends = |name| option(&link.write, libc::IPPROTO_IPV6, name, -1);
        assert_eq!(
            u32::try_from(sends(libc::IPV6_MULTICAST_IF)),
            Ok(named.index)
        );
        #[cfg(feature = "multicast-locator-keys")]
        assert_eq!(sends(libc::IPV6_MULTICAST_HOPS), 8);
    }

    /// A scouting socket goes on past an IPv4 membership the kernel refuses to the groups after
    /// it, and a link, whose membership is the link, ends at it. The refused group is an address
    /// that is none; the one after it is read as held by asking for it again. Turned red by a
    /// scout that ends at the refusal or skips what follows it, or a link that opens past one.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_scouting_socket_goes_on_past_a_membership_the_kernel_refuses() {
        let after = IpAddr::V4(Ipv4Addr::new(239, 1, 0, 2));
        let joins = [IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), after];
        let plan = Plan {
            joins: &joins,
            ..v4_plan(Some(Ipv4Addr::LOCALHOST))
        };
        let joined = |skip_refused_v4| {
            joined_on::<PosixUdpSocket>(
                &plan,
                plan.wildcard(0),
                skip_refused_v4,
                Loopback::OsDefault,
                Told::Nothing,
            )
        };
        assert_eq!(
            joined(false).map(|bound| bound.peer),
            Err(PosixNetError::Membership(libc::EINVAL))
        );
        let scout = joined(true).expect("a scouting socket past the refusal");
        assert_eq!(
            scout
                .socket
                .join_group(after, GroupInterface::V4(Ipv4Addr::LOCALHOST)),
            Err(PosixNetError::Membership(libc::EADDRINUSE))
        );
    }

    /// `#dscp=` marks what an IPv4 socket sends with the value as written.
    #[cfg(feature = "multicast-locator-keys")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn the_traffic_class_is_marked_as_written() {
        let socket =
            PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("a socket");
        mark_traffic_class(&socket, 0x20).expect("marked");
        assert_eq!(option(&socket, libc::IPPROTO_IP, libc::IP_TOS, -1), 0x20);
    }

    /// A send cut short left no code of its own, so the one of a call before it makes no full socket
    /// of it. Turned red by a short send read by the code beside it.
    #[test]
    fn a_short_send_is_no_full_socket() {
        let made = |sent| {
            let lost = PosixUdpSocket::lost_datagram(&PosixNetError::Send(sent, libc::EAGAIN));
            GroupSend::from(lost)
        };
        assert_eq!(made(-1), GroupSend::Full, "CONTROL");
        assert_eq!(made(3), GroupSend::Failed);
    }

    // The two halves of a group, and a wait made from outside the loop, are seams of the heap
    // profile alone: a build that unifies the slot profile in has neither, nor these tests.
    wz_runtime_coop::with_heap_link_seams! {
        #[cfg(feature = "group-destinations")]
        use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
        use wz_runtime_coop::group_transport::{GroupHalves, GroupReceive};
        use wz_runtime_coop::udp_link::UDP_RX_CAPACITY;

        /// A bound for a wait whose test says what ends it: an hour, which a wait that missed its
        /// event sits out where whoever runs the test sees it.
        const LONG_US: u64 = 3_600_000_000;

        /// The halves of a group read on `read` and sent from `write` to `to`, made apart as a
        /// joiner makes them, into `rx` when the session lent one.
        fn halves_of(
            read: PosixUdpSocket,
            write: PosixUdpSocket,
            to: SocketAddr,
            rx: Option<ByteBuf>,
        ) -> GroupHalves<HostGroupTransport<PosixUdpSocket>> {
            let rx = GroupRx::lent_or_own(rx, || alloc::vec![0; UDP_RX_CAPACITY]);
            HostGroupTransport::halves(read, write, to, rx, 1, Destinations::unjudged())
                .expect("the heap has room")
        }

        /// A send the group's socket refuses for good ends the group's link, by `try_send_to_group`
        /// (a data emit) and by `send_to_group` (a beacon) alike; a datagram refused as longer than
        /// the socket sends, or by the host for a reason of its own (one to the broadcast address
        /// from a socket that did not ask to broadcast, `EACCES`), is lost alone (the CONTROL), the
        /// carrier stays up and the next one goes. The refusal for good is that of a socket that has
        /// ended (`datagram_loss::end_socket`). Turned red by a transport whose ended socket leaves
        /// its carrier up, or one that ends the link at a refusal the table reads as the datagram's
        /// loss alone.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_send_the_groups_socket_refuses_for_good_ends_its_link() {
            let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let open = || {
                let read = PosixUdpSocket::bind(loopback).expect("a joined socket");
                let write = PosixUdpSocket::bind(loopback).expect("a send socket");
                let to = read.local();
                (halves_of(read, write, to, None), to)
            };
            let (
                GroupHalves {
                    transport: mut emits,
                    receive: _joined,
                },
                to,
            ) = open();
            assert_eq!(
                emits.try_send_to_group(&alloc::vec![0u8; 65_508]),
                GroupSend::Failed
            );
            assert!(
                emits.carrier_up(),
                "CONTROL: a datagram too long is lost alone"
            );
            assert_eq!(emits.try_send_to_group(b"next"), GroupSend::Sent);
            emits.group = SocketAddr::from((Ipv4Addr::BROADCAST, to.port()));
            assert_eq!(emits.try_send_to_group(b"refused"), GroupSend::Failed);
            assert!(
                emits.carrier_up(),
                "CONTROL: a datagram the host refuses is lost alone"
            );
            emits.group = to;
            assert_eq!(emits.try_send_to_group(b"next"), GroupSend::Sent);
            crate::datagram_loss::end_socket(emits.write.as_ref().expect("a send socket"));
            assert_eq!(emits.try_send_to_group(b"ended"), GroupSend::Lost);
            assert!(
                !emits.carrier_up(),
                "a data emit refused for good ends the link"
            );

            let (
                GroupHalves {
                    transport: mut beacons,
                    receive: _joined,
                },
                to,
            ) = open();
            beacons.group = SocketAddr::from((Ipv4Addr::BROADCAST, to.port()));
            beacons.send_to_group(b"refused");
            assert!(
                beacons.carrier_up(),
                "CONTROL: a beacon the host refuses is lost alone"
            );
            crate::datagram_loss::end_socket(beacons.write.as_ref().expect("a send socket"));
            beacons.send_to_group(b"ended");
            assert!(
                !beacons.carrier_up(),
                "a beacon refused for good ends the link"
            );
        }

        /// The send socket's room is the group's: a datagram it takes is sent and the socket has room,
        /// asked by the session's loop or from outside it; a group that was left fails its send, has
        /// room at once for the send to fail on, and gives no wait to ask. A send socket aimed at a
        /// loopback port stands in for one joined to a group, which needs a multicast route.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn the_send_sockets_room_is_the_groups() {
            use wz_runtime_coop::session_drive::LinkWaits;
            let waits = crate::net::PosixWaits;
            let mut peer =
                PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("a peer");
            let write = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                .expect("a send socket");
            write.make_nonblocking().expect("non-blocking");
            let joined = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                .expect("a joined socket");
            let mut transport = halves_of(joined, write, peer.local(), None).transport;
            let outside = transport.room_wait().expect("a wait from outside");
            assert_eq!(transport.try_send_to_group(b"datagram"), GroupSend::Sent);
            let mut got = [0u8; 16];
            let Received { len, .. } = peer
                .recv_waiting(&mut got)
                .expect("no error")
                .expect("the datagram arrived");
            assert_eq!(&got[..len], b"datagram");
            assert!(transport.wait_for_room(1_000));
            assert!(waits.wait_room(outside, 1_000));

            transport.close();
            assert_eq!(transport.try_send_to_group(b"left"), GroupSend::Failed);
            assert!(transport.wait_for_room(1_000));
            assert!(transport.room_wait().is_none());
            assert!(
                waits.wait_room(outside, 1_000),
                "a wait on the handle after the leave answers, and the send that follows fails"
            );
        }

        /// The socket a group's link is opened over answers each send at once, so an interface that
        /// takes nothing holds no sender in the kernel; a group left opens none. Turned red by an
        /// `open_link` that has the socket block, whose send never returns there.
        #[cfg(unix)]
        #[test]
        fn the_links_socket_never_blocks() {
            use wz_runtime_coop::group_transport::GroupSocket;
            use wz_session_core::transport_refusal::LinkOpenError;

            /// Whether a send of the socket the link is opened over waits for its room.
            struct Blocks<'a>(&'a mut Option<bool>);

            impl wz_runtime_coop::group_transport::OverGroup<PosixUdpSocket> for Blocks<'_> {
                fn stack(
                    self,
                    socket: PosixUdpSocket,
                    _group: SocketAddr,
                ) -> Result<(), LinkOpenError> {
                    // SAFETY: the socket's own descriptor, open for the call; no memory is passed.
                    let flags = unsafe { libc::fcntl(socket.fd(), libc::F_GETFL) };
                    *self.0 = Some(flags & libc::O_NONBLOCK == 0);
                    Ok(())
                }

                fn other<S: wz_runtime_coop::udp_link::DatagramSocket + Send + Sync + 'static>(
                    self,
                    _socket: S,
                    _group: SocketAddr,
                ) -> Result<(), LinkOpenError> {
                    Err(LinkOpenError::Unsupported)
                }
            }

            let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let made = || {
                let write = PosixUdpSocket::bind(loopback).expect("a send socket");
                write.make_nonblocking().expect("non-blocking");
                let joined = PosixUdpSocket::bind(loopback).expect("a joined socket");
                halves_of(joined, write, loopback, None).transport
            };
            let mut blocks = None;
            made().open_link(Blocks(&mut blocks)).expect("a link");
            assert_eq!(blocks, Some(false));
            let mut left = made();
            left.close();
            let mut blocks = None;
            assert_eq!(
                left.open_link(Blocks(&mut blocks)),
                Err(LinkOpenError::Unsupported)
            );
        }

        /// A link laid again beneath its session, its interface having come back as another, holds the
        /// buffers its locator states in the two sockets put in the places of the old, as the ones it
        /// was joined with did. Turned red by a link laid again without what the locator states
        /// (`SocketConfig::of_group`).
        #[cfg(all(target_os = "linux", feature = "host-multicast", feature = "stream-socket-buffers"))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_link_laid_again_holds_the_buffers_its_locator_states() {
            use wz_session_core::group_locator::parse_group_locator;
            use wz_session_core::locator_grammar::PairRule;
            let text = alloc::format!(
                "udp/{GROUP}:7474#iface={LOOPBACK_IFACE};so_rcvbuf={LEAST_STATED_RECEIVE_BYTES};\
                 so_sndbuf=16384"
            );
            let named = parse_group_locator(&text, PairRule::OF_THE_BUILD).expect("a group");
            let group = named.udp().expect("a udp group");
            let cfg = SocketConfig::of_group(group, false, Loopback::OsDefault);
            let link = bind_link::<PosixUdpSocket>(group.group().ip(), group.group().port(), &cfg)
                .expect("a link on the loopback");
            let mut stands = link.stands.expect("a link on an interface");
            // No interface of the host: the loopback is another than the link was laid on.
            stands.index = u32::MAX;
            let numbers = [link.read.fd(), link.write.fd()];
            let GroupHalves { transport: _sends, mut receive } =
                halves_of(link.read, link.write, group.group(), None);
            receive.stand_on(Some(stands));
            let buffers = || {
                [(numbers[0], libc::SO_RCVBUF), (numbers[1], libc::SO_SNDBUF)]
                    .map(|(fd, name)| crate::net::buffer_held(fd, name))
            };
            // A Linux host doubles what it is asked for, for the records it charges, and holds the
            // receive buffer to its own maximum: what it gives a socket asked the stated size.
            let stated = {
                use wz_session_core::locator_grammar::StreamBuffers;
                let probe = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                    .expect("a probe socket");
                let asked = StreamBuffers {
                    send: None,
                    receive: Some(LEAST_STATED_RECEIVE_BYTES),
                };
                DatagramSocket::size_buffers(&probe, asked)
                    .expect("a socket the host sizes")
                    .expect("the probe sized");
                [
                    crate::net::buffer_held(probe.fd(), libc::SO_RCVBUF),
                    Some(2 * 16_384),
                ]
            };
            assert_eq!(buffers(), stated, "CONTROL: as joined");
            let was = receive.own;
            let looked = receive.look_at_interface(InterfaceLook {
                group: Some(group),
                refused: true,
                lays_again: true,
            });
            assert!(matches!(looked, LookedAt::LaidAgain(_)), "{looked:?}");
            assert_ne!(receive.own, was, "a sender of its own port");
            assert_eq!(buffers(), stated, "as laid again");
        }

        /// A link of several groups laid again beneath its session has the socket of each group in the
        /// place of an old one, and a wait of its reader is ended by a datagram of any group. Turned red
        /// by a group left on its old socket, or by a wait that names the sockets the kernel let go of
        /// (`HostGroupReceive::waits_on_all`).
        #[cfg(all(target_os = "linux", feature = "host-multicast", feature = "multicast-locator-keys"))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_link_of_several_groups_laid_again_waits_on_each_of_them() {
            use wz_session_core::group_locator::parse_group_locator;
            use wz_session_core::locator_grammar::PairRule;
            let others = [77_u8, 78].map(|last| Ipv4Addr::new(239, 255, 78, last));
            let text = alloc::format!(
                "udp/{GROUP}:0#iface={LOOPBACK_IFACE};join={}|{}",
                others[0],
                others[1]
            );
            let named = parse_group_locator(&text, PairRule::OF_THE_BUILD).expect("a group");
            let group = named.udp().expect("a udp group");
            let cfg = SocketConfig::of_group(group, false, Loopback::OsDefault);
            let mut link = bind_link::<PosixUdpSocket>(group.group().ip(), 0, &cfg)
                .expect("a link on the loopback");
            let port = link.group.port();
            // No interface of the host: the loopback is another than the link was laid on.
            link.stands.as_mut().expect("a link on an interface").index = u32::MAX;
            let rx: GroupRx<Vec<u8>> = GroupRx::lent_or_own(None, || alloc::vec![0; 64]);
            let GroupHalves { transport: _sends, mut receive } =
                HostGroupTransport::laid(link, rx, 1).expect("the host has room");
            let numbers = |receive: &HostGroupReceive<PosixUdpSocket>| -> Vec<c_int> {
                (receive.read.iter().chain(receive.beside.each()))
                    .map(PosixUdpSocket::fd)
                    .collect()
            };
            let was = (receive.own, numbers(&receive));
            assert_eq!(was.1.len(), 1 + others.len());
            let looked = receive.look_at_interface(InterfaceLook {
                group: Some(group),
                refused: true,
                lays_again: true,
            });
            assert!(matches!(looked, LookedAt::LaidAgain(_)), "{looked:?}");
            assert_ne!(receive.own, was.0, "a sender of its own port");
            assert_eq!(numbers(&receive), was.1, "the sockets it is waited on by");

            let plain = SocketConfig {
                extra_joins: &[],
                ..cfg
            };
            let member = bind_link::<PosixUdpSocket>(group.group().ip(), port, &plain)
                .expect("a member beside it");
            for to in [others[1], GROUP, others[0], others[1]] {
                let said = to.octets();
                let to = SocketAddr::from((to, port));
                member.write.send_to(to, &said).expect("sent");
                assert!(receive.await_member(5_000_000, 0, &mut || 0), "{to}");
                let mut heard = Vec::new();
                while receive.recv_with(&mut |bytes, _| heard.push(bytes.to_vec())) {}
                assert_eq!(heard, [said], "each datagram once");
            }
        }

        /// A link of one group keeps nothing for the groups it does not join: its receive half is as
        /// large as one with a single socket, whose size this states, it reads that socket alone, and
        /// it has no set to wait by where it stands on no interface. Turned red by a row or a set taken
        /// for every link (`OwnSockets`, `Notices::beside`), or by a field its half grows by.
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_link_of_one_group_keeps_nothing_for_others() {
            use core::mem::size_of;
            let half = if cfg!(feature = "group-rx-burst") { 936 } else { 264 };
            assert_eq!(size_of::<HostGroupReceive<PosixUdpSocket>>(), half);
            assert_eq!(size_of::<Beside<PosixUdpSocket>>(), size_of::<usize>());

            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let socket = || PosixUdpSocket::bind(loopback).expect("a socket on the loopback");
            let (read, write) = (socket(), socket());
            let group = read.local();
            let link = LinkSockets {
                read,
                beside: Beside::NONE,
                write,
                group,
                destinations: Destinations::unjudged(),
                stands: None,
            };
            let rx: GroupRx<Vec<u8>> = GroupRx::lent_or_own(None, || alloc::vec![0; 64]);
            let receive = HostGroupTransport::laid(link, rx, 1).expect("the host has room").receive;
            assert!(receive.beside.is_none() && receive.notices.is_none());
            let joined = receive.read.as_ref().and_then(|read| read.input_wait());
            use wz_runtime_coop::group_transport::GroupReceive;
            assert_eq!(receive.input_wait(), joined, "waited on by its one socket");
        }

        /// The sender a link laid again leaves by answers at once, as the link's first one did.
        /// Turned red by one that blocks, whose send an interface that takes nothing would hold in
        /// the kernel.
        #[cfg(all(target_os = "linux", feature = "host-multicast"))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_link_laid_again_never_blocks_as_it_did_not() {
            use wz_runtime_coop::group_transport::GroupSocket;
            use wz_session_core::group_locator::parse_group_locator;
            use wz_session_core::locator_grammar::PairRule;
            use wz_session_core::transport_refusal::LinkOpenError;

            /// The socket a link is opened over, kept open as the link keeps it.
            struct Keeps<'a>(&'a mut Option<PosixUdpSocket>);

            impl wz_runtime_coop::group_transport::OverGroup<PosixUdpSocket> for Keeps<'_> {
                fn stack(
                    self,
                    socket: PosixUdpSocket,
                    _group: SocketAddr,
                ) -> Result<(), LinkOpenError> {
                    *self.0 = Some(socket);
                    Ok(())
                }

                fn other<S: wz_runtime_coop::udp_link::DatagramSocket + Send + Sync + 'static>(
                    self,
                    _socket: S,
                    _group: SocketAddr,
                ) -> Result<(), LinkOpenError> {
                    Err(LinkOpenError::Unsupported)
                }
            }

            let text = alloc::format!("udp/{GROUP}:7475#iface={LOOPBACK_IFACE}");
            let named = parse_group_locator(&text, PairRule::OF_THE_BUILD).expect("a group");
            let group = named.udp().expect("a udp group");
            let cfg = SocketConfig::of_group(group, false, Loopback::OsDefault);
            let link = bind_link::<PosixUdpSocket>(group.group().ip(), group.group().port(), &cfg)
                .expect("a link on the loopback");
            let mut stands = link.stands.expect("a link on an interface");
            // No interface of the host: the loopback is another than the link was laid on.
            stands.index = u32::MAX;
            let GroupHalves { transport, mut receive } =
                halves_of(link.read, link.write, group.group(), None);
            receive.stand_on(Some(stands));
            let mut sender = None;
            transport.open_link(Keeps(&mut sender)).expect("a link");
            let sender = sender.expect("the link's sender");
            let blocks = || {
                // SAFETY: the socket's own descriptor, open for the call; no memory is passed.
                let flags = unsafe { libc::fcntl(sender.fd(), libc::F_GETFL) };
                assert!(flags >= 0, "the sender is open");
                flags & libc::O_NONBLOCK == 0
            };
            assert!(!blocks(), "as joined");
            let was = receive.own;
            let looked = receive.look_at_interface(InterfaceLook {
                group: Some(group),
                refused: true,
                lays_again: true,
            });
            assert!(matches!(looked, LookedAt::LaidAgain(_)), "{looked:?}");
            assert_ne!(receive.own, was, "a sender of its own port");
            assert!(!blocks(), "as laid again");
        }

        /// A buffer the session lent goes back with the receive half made apart from the group, as
        /// the half is dropped, and the transport beside it holds none. Turned red by a transport
        /// that holds the buffer, or a half whose drop keeps it.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_lent_buffer_goes_back_with_the_receive_half() {
            use wz_session_core::byte_cells::{ByteCells, ByteSource};

            static HALF_CELLS: ByteCells<64, 1> = ByteCells::new();
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let to = read.local();
            let buf = HALF_CELLS.claim().expect("the cell");
            let GroupHalves {
                transport: group,
                receive: mut half,
            } = halves_of(read, write, to, Some(buf));
            drop(group);
            assert_eq!(HALF_CELLS.in_use(), 1, "the transport holds none; the half holds it");
            half.close();
            drop(half);
            assert_eq!(HALF_CELLS.in_use(), 0, "the table has its buffer again");
        }

        /// The receive half made apart from a group reads what the group reads: a member's datagram,
        /// past what the group's own send socket sent, kept and lent again from where it lies; the
        /// transport beside it opens, sends and receives nothing, and the half closed has left the
        /// group. Turned red by halves that leave the joined socket with the transport
        /// (`HostGroupTransport::halves`), or an open that asks for the joined socket the half
        /// holds (`HostGroupTransport::open`).
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_groups_receive_half_reads_apart_from_its_send_half() {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let GroupHalves {
                transport: mut group,
                receive: mut half,
            } = halves_of(read, write, to, None);
            assert!(group.open(), "the send half opens without the joined socket");
            assert!(
                group.input_wait().is_none(),
                "the joined socket went with the half"
            );
            assert!(half.input_wait().is_some(), "the half waits on the joined socket");
            group.send_to_group(b"own");
            member.send_to(to, b"member").expect("sent");
            let mut seen = None;
            for _ in 0..100_000 {
                if half.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))) {
                    break;
                }
            }
            assert_eq!(
                seen,
                Some((b"member".to_vec(), member.local())),
                "the member's datagram, past the one the group's own sender sent"
            );
            assert!(!group.recv_with(&mut |_, _| panic!("the send half received")));
            half.keep();
            let mut again = None;
            assert!(half.recv_with(&mut |bytes, from| again = Some((bytes.to_vec(), from))));
            assert_eq!(again, seen, "the kept datagram, lent again");
            assert!(group.carrier_up() && !half.failed());
            half.close();
            assert!(half.input_wait().is_none(), "a closed half has left the group");
            assert!(!half.recv_with(&mut |_, _| panic!("a closed half received")));
        }

        /// The receive half made apart from a group answers by the group's one carrier: a send the
        /// group's socket refuses for good, having ended, ends the half's link too, for the reader that
        /// steps it, though the joined socket failed nothing. The CONTROLS are the half before that
        /// send, and after one the host refused for its destination, which loses the datagram alone.
        /// Turned red by a half that keeps a carrier of its own (`HostGroupTransport::halves`
        /// not sharing it).
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_send_refused_for_good_ends_the_receive_half_taken_out_of_the_group() {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let to = read.local();
            let GroupHalves {
                transport: mut group,
                receive: half,
            } = halves_of(read, write, to, None);
            assert!(half.carrier_up() && !half.failed(), "CONTROL: the half carries");
            group.group = SocketAddr::from((Ipv4Addr::BROADCAST, to.port()));
            group.send_to_group(b"refused");
            assert!(
                group.carrier_up() && half.carrier_up() && !half.failed(),
                "CONTROL: a datagram lost alone ends neither"
            );
            group.group = to;
            crate::datagram_loss::end_socket(group.write.as_ref().expect("a send socket"));
            group.send_to_group(b"ended");
            assert!(!group.carrier_up(), "the send ends the group's link");
            assert!(
                half.failed() && !half.carrier_up(),
                "the half reads the group's one carrier"
            );
        }

        /// A receive half made apart from its group waits in its receive for a member's datagram,
        /// past what the group's own send socket sent, and keeps it for the next receive to lend;
        /// with nothing sent it keeps nothing once its time is over. The clock it is handed stands
        /// still, so the wait past the own datagram has its whole time left. Turned red by
        /// halves whose joined socket's receive returns at once (`make_receive_wait` not asked in
        /// `HostGroupTransport::halves`), or a wait that ends on the group's own datagram.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_groups_receive_half_waits_in_its_receive_past_its_own_datagrams() {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("a sending socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let GroupHalves {
                transport: mut group,
                receive: mut half,
            } = halves_of(read, write, to, None);
            assert!(half.awaits_input(), "a host's joined socket waits in its receive");
            let mut now_us = || 0;
            assert!(!half.await_input(1_000, 0, &mut now_us), "nothing was sent");
            group.send_to_group(b"own");
            member.send_to(to, b"member").expect("sent");
            // It ends: the member's datagram is sent before it.
            assert!(
                half.await_input(LONG_US, 0, &mut now_us),
                "the member's datagram"
            );
            let mut seen = None;
            assert!(half.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))));
            assert_eq!(
                seen,
                Some((b"member".to_vec(), member.local())),
                "kept past the group's own datagram, and lent by the next receive"
            );
        }

        /// A read of the joined socket a wait found ready reads it once: what the group's own send
        /// socket sent costs that receive and is dropped with no receive after it, a member's is
        /// kept and lent by the next receive, a datagram kept is not read past, and a released half
        /// reads nothing. The half is made without the kernel's filter of the own datagrams, as on a
        /// host that loops them back to the joined socket. Turned red by the `sent_by_own` arm
        /// removed from `read_once` (the own datagram kept), or by a read that goes on past the own
        /// datagram (the member's taken by the first read).
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn read_once_drops_an_own_datagram_and_keeps_a_members() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};

            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a joined socket");
            let write = PosixUdpSocket::bind(loopback).expect("the group's send socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let mut half = HostGroupReceive::of(
                read,
                write.local(),
                (GroupRx::<Vec<u8>>::lent_or_own(None, || alloc::vec![0; 64]), 1),
                Destinations::unjudged(),
                Carrier::up(None).expect("the heap has room"),
                false,
            );
            let waits = crate::net::PosixWaits;
            let ready = LinkWait::input(half.input_wait().expect("the joined socket's input"));
            write.send_to(to, b"own").expect("sent");
            member.send_to(to, b"member").expect("sent");
            waits.wait(&[ready], 5_000_000);
            assert_eq!(
                half.read_once(),
                ReadyRead::Nothing,
                "the group's own datagram, dropped"
            );
            waits.wait(&[ready], 5_000_000);
            assert_eq!(
                half.read_once(),
                ReadyRead::Kept,
                "the member's, read by a receive of its own"
            );
            member.send_to(to, b"later").expect("sent");
            assert_eq!(
                half.read_once(),
                ReadyRead::Kept,
                "a kept datagram is not read past"
            );
            let mut seen = None;
            assert!(half.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))));
            assert_eq!(seen, Some((b"member".to_vec(), member.local())));
            waits.wait(&[ready], 5_000_000);
            assert_eq!(
                half.read_once(),
                ReadyRead::Kept,
                "the datagram queued behind it"
            );
            let mut later = None;
            assert!(half.recv_with(&mut |bytes, _| later = Some(bytes.to_vec())));
            assert_eq!(later, Some(b"later".to_vec()));
            assert_eq!(half.read_once(), ReadyRead::Nothing, "nothing is queued");
            half.close();
            assert_eq!(
                half.read_once(),
                ReadyRead::Unread,
                "a released half reads nothing"
            );
        }

        /// A receive that reads only what it drops writes over what the last one lent, so a keep
        /// asked after it keeps nothing: the next receive lends a member's next datagram and not
        /// the bytes written over it. The CONTROL is a keep asked after the receive that lent one,
        /// with nothing read since, which lends it again. Turned red by a read that leaves the
        /// datagram before it held (`HostGroupReceive::read_socket`).
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_datagram_written_over_is_not_kept() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};

            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a joined socket");
            let write = PosixUdpSocket::bind(loopback).expect("the group's send socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let mut half = HostGroupReceive::of(
                read,
                write.local(),
                (GroupRx::<Vec<u8>>::lent_or_own(None, || alloc::vec![0; 64]), 1),
                Destinations::unjudged(),
                Carrier::up(None).expect("the heap has room"),
                false,
            );
            let waits = crate::net::PosixWaits;
            let ready = LinkWait::input(half.input_wait().expect("the joined socket's input"));
            let next = |half: &mut HostGroupReceive<PosixUdpSocket>| {
                let mut seen = None;
                half.recv_with(&mut |bytes, _| seen = Some(bytes.to_vec()));
                seen
            };

            member.send_to(to, b"member").expect("sent");
            waits.wait(&[ready], 5_000_000);
            assert_eq!(next(&mut half), Some(b"member".to_vec()));
            half.keep();
            assert_eq!(next(&mut half), Some(b"member".to_vec()), "CONTROL");

            write.send_to(to, b"own").expect("sent");
            waits.wait(&[ready], 5_000_000);
            assert_eq!(next(&mut half), None, "the group's own, dropped");
            half.keep();
            assert_eq!(next(&mut half), None, "written over, and not lent again");
            member.send_to(to, b"later").expect("sent");
            waits.wait(&[ready], 5_000_000);
            assert_eq!(next(&mut half), Some(b"later".to_vec()));
        }

        /// The joined socket's input is waited for from outside the session's loop: a wait finds none
        /// ready while nothing is queued, alone or beside another socket, and ends at a datagram;
        /// the datagram is then taken with its source, and a group that was left
        /// gives no wait and reads nothing, and is not a failed link.
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn the_joined_sockets_input_is_waited_for_and_taken() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};

            let read = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                .expect("a joined socket");
            let to = read.local();
            let peer =
                PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("a peer");
            let other = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                .expect("another link's socket");
            let write = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                .expect("a send socket");
            let mut half = halves_of(read, write, to, None).receive;
            let waits = crate::net::PosixWaits;
            let ready = LinkWait::input(half.input_wait().expect("a wait from outside"));
            assert_eq!(waits.wait_ready(&mut [ready], 0), 0, "nothing queued");
            let beside = LinkWait::input(other.input_wait().expect("a wait"));
            assert_eq!(
                waits.wait_ready(&mut [ready, beside], 0),
                0,
                "nothing queued on either"
            );

            peer.send_to(to, b"member").expect("sent");
            // It ends: the datagram is sent before it.
            assert_eq!(waits.wait_ready(&mut [ready, beside], LONG_US), 1);
            let mut seen = None;
            assert!(half.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))));
            assert_eq!(seen, Some((b"member".to_vec(), peer.local())));
            // A datagram kept lies in the receive buffer still, and is lent again from there.
            assert!(half.keeps_input());
            half.keep();
            let mut again = None;
            assert!(half.recv_with(&mut |bytes, from| again = Some((bytes.to_vec(), from))));
            assert_eq!(again, seen, "the kept datagram, whole and from its member");
            assert!(!half.recv_with(&mut |_, _| panic!("one datagram was sent")));

            half.close();
            assert!(half.input_wait().is_none(), "a group left gives none");
            assert!(!half.recv_with(&mut |_, _| panic!("a datagram for a group that was left")));
            assert!(
                !half.failed(),
                "a released link is not a failed one"
            );
        }

        /// Two group links on one port, each joined to its own group, read their own group's
        /// datagram and never the other's: each keeps a datagram by the address it was sent to. Turned
        /// red by a reader that keeps a datagram whatever its destination, or that the host tells none.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets in a network namespace of its own, which the interpreter does not have")]
        fn two_group_links_on_one_port_read_their_own_groups_alone() {
            if enter_network(
                "multicast-loopback",
                &libtest_name!(two_group_links_on_one_port_read_their_own_groups_alone),
                &[],
            ) == NetworkRun::RanInChild
            {
                return;
            }
            let iface = test_group_iface();
            let talk = port_cross_talk::<PosixUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 31)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 32)),
                iface.as_deref(),
                true,
            )
            .expect("two links join on one port");
            std::println!("two groups on one port, judged by destination: {talk:?}");
            assert!(
                talk.first_heard_its_own && talk.second_heard_its_own,
                "each link reads its own group: {talk:?}"
            );
            assert!(
                !talk.first_heard_the_other && !talk.second_heard_the_other,
                "no link reads the other group: {talk:?}"
            );
        }

        /// The CONTROL of [`two_group_links_on_one_port_read_their_own_groups_alone`]: the same links
        /// as they were before destinations were read. Reports, as one line, whether this host hands a
        /// link the other group's datagram, and asserts only that each link reads its own, so it passes on
        /// either answer: a host that does not cross here, as Linux does not where a link binds its
        /// group (`Plan::link_bind_addr`), does not have the defect, which says nothing of the check.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets in a network namespace of its own, which the interpreter does not have")]
        fn two_group_links_on_one_port_read_unjudged_report_the_hosts_crossing() {
            if enter_network(
                "multicast-loopback",
                &libtest_name!(two_group_links_on_one_port_read_unjudged_report_the_hosts_crossing),
                &[],
            ) == NetworkRun::RanInChild
            {
                return;
            }
            let iface = test_group_iface();
            let talk = port_cross_talk::<PosixUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 33)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 34)),
                iface.as_deref(),
                false,
            )
            .expect("two links join on one port");
            std::println!("two groups on one port, unjudged (CONTROL): {talk:?}");
            assert!(
                talk.first_heard_its_own && talk.second_heard_its_own,
                "CONTROL: each link reads its own group: {talk:?}"
            );
        }

        /// A link whose joined socket also holds another group's membership on its port, so that the
        /// host hands it that group's datagrams on every host, keeps its own group's datagram and
        /// drops the other's, counting it. Turned red by a reader that keeps a datagram whatever its
        /// destination.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets in a network namespace of its own, which the interpreter does not have")]
        fn a_link_drops_the_datagrams_of_a_group_its_socket_also_joined() {
            if enter_network(
                "multicast-loopback",
                &libtest_name!(a_link_drops_the_datagrams_of_a_group_its_socket_also_joined),
                &[],
            ) == NetworkRun::RanInChild
            {
                return;
            }
            let iface = test_group_iface();
            let read = foreign_membership::<PosixUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 36)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 37)),
                iface.as_deref(),
                true,
            )
            .expect("the link joins both groups");
            std::println!("a link whose socket also joined another group, judged: {read:?}");
            assert!(read.heard_its_own, "its own group: {read:?}");
            assert!(!read.heard_the_other, "not the other group: {read:?}");
            assert!(
                read.dropped >= 1,
                "the other group's datagram counted: {read:?}"
            );
        }

        /// The CONTROL of [`a_link_drops_the_datagrams_of_a_group_its_socket_also_joined`]: the same
        /// socket read with no destination check reads both groups, so the host did hand the link the
        /// other group's datagram. Turned red by a host that does not deliver a membership's datagrams,
        /// which would leave the judged test proving nothing.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets in a network namespace of its own, which the interpreter does not have")]
        fn a_link_unjudged_reads_a_group_its_socket_also_joined() {
            if enter_network(
                "multicast-loopback",
                &libtest_name!(a_link_unjudged_reads_a_group_its_socket_also_joined),
                &[],
            ) == NetworkRun::RanInChild
            {
                return;
            }
            let iface = test_group_iface();
            let read = foreign_membership::<PosixUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 38)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 39)),
                iface.as_deref(),
                false,
            )
            .expect("the link joins both groups");
            std::println!(
                "a link whose socket also joined another group, unjudged (CONTROL): {read:?}"
            );
            assert!(
                read.heard_its_own && read.heard_the_other,
                "CONTROL: both groups reach the socket: {read:?}"
            );
        }

        /// A member's datagram longer than the reader's buffer is told cut by the socket: the reader
        /// counts it as cut, lends none of it, and reads on to the next member's datagram, which it
        /// lends whole (the CONTROL). Turned red by a reader that lends the head of a cut datagram, or
        /// counts it as another group's.
        #[cfg(all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_group_reader_lends_none_of_a_datagram_cut_to_its_buffer() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};

            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
            let write = PosixUdpSocket::bind(loopback).expect("its sending socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let rx = GroupRx::<Vec<u8>>::lent_or_own(None, || alloc::vec![0; 8]);
            let mut link =
                HostGroupTransport::halves(read, write, to, rx, 1, Destinations::unjudged())
                    .expect("the heap has room")
                    .receive;
            member.send_to(to, b"longer than eight").expect("sent");
            member.send_to(to, b"member").expect("sent");
            let ready = LinkWait::input(link.input_wait().expect("the joined socket's input"));
            let mut seen = None;
            // Each wait ends: the member's datagram is queued until a receive lends it.
            while seen.is_none() {
                crate::net::PosixWaits.wait(&[ready], LONG_US);
                link.recv_with(&mut |bytes, _| seen = Some(bytes.to_vec()));
            }
            assert_eq!(seen.as_deref(), Some(&b"member"[..]), "CONTROL");
            assert_eq!(link.keeping.cut, 1);
            assert_eq!(link.keeping.foreign, 0);
        }

        /// A group link's reader keeps a datagram sent to its own group's address and drops, counting
        /// it, one sent to another address and one that arrived on another interface than its own;
        /// one whose destination the host did not tell is dropped too. Over unicast datagrams on the loopback address, whose destination the reader judges as
        /// it judges a group's, so no multicast route is needed. Turned red by a reader that keeps a
        /// datagram whatever its destination, or whatever interface brought it.
        #[cfg(any(
            target_os = "linux",
            target_os = "android",
            all(feature = "group-destinations", target_os = "macos")
        ))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_link_keeps_its_own_destination_and_counts_what_it_drops() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};

            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let mut lo = [0u32];
            let _ = interfaces::interface_indices_of_address(loopback.ip(), &mut lo);
            assert_ne!(lo[0], 0, "CONTROL: the loopback has an index");
            for (kept, on, keeps) in [
                (IpAddr::V4(Ipv4Addr::LOCALHOST), None, true),
                (IpAddr::V4(Ipv4Addr::new(239, 255, 77, 35)), None, false),
                (IpAddr::V4(Ipv4Addr::LOCALHOST), Some(lo[0]), true),
                (IpAddr::V4(Ipv4Addr::LOCALHOST), Some(lo[0] + 1), false),
            ] {
                let read = PosixUdpSocket::bind(loopback).expect("a reading socket");
                read.receive_destination()
                    .expect("the destination is asked for");
                let write = PosixUdpSocket::bind(loopback).expect("its sending socket");
                let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
                let to = read.local();
                let rx = GroupRx::<Vec<u8>>::lent_or_own(None, || alloc::vec![0; UDP_RX_CAPACITY]);
                let mut link = HostGroupTransport::halves(
                    read,
                    write,
                    to,
                    rx,
                    1,
                    Destinations::of_groups(kept, &[], on),
                )
                .expect("the heap has room")
                .receive;
                member.send_to(to, b"mine?").expect("sent");
                let ready = LinkWait::input(link.input_wait().expect("the joined socket's input"));
                // It ends: the datagram is sent before it.
                crate::net::PosixWaits.wait(&[ready], LONG_US);
                let mut seen = false;
                link.recv_with(&mut |bytes, _| seen |= bytes == b"mine?");
                assert_eq!(seen, keeps, "kept {kept} on {on:?}");
                assert_eq!(
                    link.keeping.foreign,
                    u32::from(!keeps),
                    "counted, kept {kept} on {on:?}"
                );
            }
            let untold = Destinations::of_groups(IpAddr::V4(Ipv4Addr::LOCALHOST), &[], None);
            let from = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9);
            assert!(
                !untold.keeps(&Arrival::untold(1, from, false)),
                "no destination, not kept"
            );
            assert!(
                Destinations::unjudged().keeps(&Arrival::untold(1, from, false)),
                "CONTROL"
            );
        }

        /// A half whose buffer holds several slots, on a host whose sockets take several datagrams in
        /// one call, takes a burst at once and lends its datagrams one a receive, in the order they
        /// were sent, past what the group's own send socket sent and what was cut to its slot
        /// (counted); keeps one to be lent again before the rest; reads the burst's rest before the
        /// socket in `read_once`; and tells that it holds input a wait on the socket would not see.
        /// Over the loopback address, which stands in for a group. Red when the half reads a datagram a
        /// call (`MulticastSocket::RECEIVES_BURSTS` not read), lends two datagrams from one slot, reads
        /// the socket again before the burst is lent, or keeps an own or cut datagram.
        #[cfg(all(
            feature = "group-rx-burst",
            any(target_os = "linux", target_os = "android")
        ))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_half_takes_a_burst_in_one_call_and_lends_it_in_order() {
            let slots = GROUP_RX_SLOTS.min(4);
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a joined socket");
            let write = PosixUdpSocket::bind(loopback).expect("the group's send socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let mut half = HostGroupReceive::of(
                read,
                write.local(),
                (
                    GroupRx::<Vec<u8>>::lent_or_own(None, || alloc::vec![0; 16 * slots]),
                    slots,
                ),
                Destinations::unjudged(),
                Carrier::up(None).expect("the heap has room"),
                false,
            );
            member.send_to(to, b"m1").expect("sent");
            write.send_to(to, b"own").expect("sent");
            member
                .send_to(to, b"longer than a slot of sixteen")
                .expect("sent");
            for datagram in [b"m3", b"m4", b"m5"] {
                member.send_to(to, datagram).expect("sent");
            }
            let next = |half: &mut HostGroupReceive<PosixUdpSocket>| {
                let mut seen = None;
                half.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from)))
                    .then_some(())
                    .and(seen)
            };
            let lent = |bytes: &[u8]| Some((bytes.to_vec(), member.local()));
            assert_eq!(next(&mut half), lent(b"m1"));
            if slots > 1 {
                assert_eq!(
                    half.burst.filled, slots,
                    "the burst took {slots} in one call"
                );
                assert!(half.burst.holds(), "the burst holds the next to lend");
            }
            assert_eq!(next(&mut half), lent(b"m3"), "past the own and the cut");
            half.keep();
            assert_eq!(next(&mut half), lent(b"m3"), "the kept one, again");
            assert_eq!(next(&mut half), lent(b"m4"));
            assert_eq!(half.read_once(), ReadyRead::Kept, "the next one, m5");
            assert_eq!(next(&mut half), lent(b"m5"));
            assert!(!half.burst.holds());
            assert_eq!(next(&mut half), None, "nothing more");
            assert_eq!(half.keeping.cut, 1, "the cut one counted");
        }

        /// A half whose receive waits, cut into several slots, waits for a burst and keeps its first
        /// datagram; the next wait keeps the burst's next with no receive of the socket, so it ends
        /// though nothing more is queued. The CONTROL is a wait with nothing sent, which keeps nothing
        /// once its time is over. Red when a wait reads the socket before the burst is lent (the
        /// second wait keeps nothing).
        #[cfg(all(
            feature = "group-rx-burst",
            any(target_os = "linux", target_os = "android")
        ))]
        #[test]
        #[cfg_attr(miri, ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have")]
        fn a_waiting_half_keeps_a_bursts_datagrams_one_a_wait() {
            let slots = GROUP_RX_SLOTS.min(4);
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
            let read = PosixUdpSocket::bind(loopback).expect("a joined socket");
            let write = PosixUdpSocket::bind(loopback).expect("the group's send socket");
            let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let rx = GroupRx::<Vec<u8>>::lent_or_own(None, || alloc::vec![0; 16 * slots]);
            let mut half =
                HostGroupTransport::halves(read, write, to, rx, slots, Destinations::unjudged())
                    .expect("the heap has room")
                    .receive;
            let mut now_us = || 0;
            assert!(
                !half.await_member(1_000, 0, &mut now_us),
                "CONTROL: nothing sent, nothing kept"
            );
            member.send_to(to, b"w1").expect("sent");
            member.send_to(to, b"w2").expect("sent");
            let mut lent = Vec::new();
            for _ in 0..2 {
                assert!(half.await_member(LONG_US, 0, &mut now_us));
                assert!(half.recv_with(&mut |bytes, _| lent.push(bytes.to_vec())));
            }
            assert_eq!(lent, [b"w1".to_vec(), b"w2".to_vec()]);
        }
    }
}
