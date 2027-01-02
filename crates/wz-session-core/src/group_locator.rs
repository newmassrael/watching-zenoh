// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The endpoint a session joins a multicast group by, read once into a value of fixed size.
//!
//! A group endpoint is a `udp/` locator naming a multicast group, its config span carrying the
//! socket keys upstream's multicast link reads (`io/zenoh-links/zenoh-link-udp/src/multicast.rs`
//! @ `let join = config.values(UDP_MULTICAST_JOIN);`): `iface`, `join`, `ttl`,
//! `bind` and `dscp`. [`parse_group_locator`] reads all of them here, and every engine opens its
//! sockets from the [`GroupLocator`] it answers, so no socket layer reads the text again and no
//! two read it differently.
//!
//! Every field has a size fixed by [`MAX_GROUP_ENDPOINT_LEN`], the longest endpoint a session
//! joins by, which this reader refuses past: an interface name or a list of extra groups that
//! fits that text fits its field, so nothing is allocated and nothing is cut.
//!
//! What is refused here and not at the socket: a `join` that is no multicast group of the
//! group's own family, and a `bind` that is no literal address of that family. Upstream refuses
//! both when its link opens; refusing them before any socket exists answers the same set of
//! endpoints, earlier.
//!
//! The spans are read by the preset's rule ([`PairRule`]): zenoh takes a key's first value and
//! zenoh-pico the last, and by either a key no reader takes is passed over and told. A scout's locator is read by the same reader ([`read_udp_endpoint`]).
//!
//! `ttl`, `bind` and `dscp` are read in a build with `multicast-locator-keys` alone: zenoh-pico's
//! multicast link reads `iface` and `join` and no other key
//! (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `UDP_CONFIG_JOIN_KEY`), so a build of its
//! preset carries none of the three. Read by zenoh-pico's rule each is passed over as any key
//! its link does not know; read by zenoh's, each is refused by name
//! (`GroupLocatorError::KeyNotCarried`) rather than open a group without what it asked for.

use core::fmt;
use core::net::{IpAddr, SocketAddr};

use crate::address_text::{read_ip_addr, read_socket_addr};
use crate::bounded::push_text;
use crate::caps::MAX_GROUP_ENDPOINT_LEN;
use crate::endpoint::EndpointView;
use crate::endpoint::{read_endpoint, Scheme};
#[cfg(feature = "multicast-locator-keys")]
use crate::locator_grammar::parse_dscp_value;
/// The rule the reader of a group's endpoint is handed, named beside it for its callers.
pub use crate::locator_grammar::PairRule;
use crate::locator_grammar::{
    endpoint_config, read_link_config, span_in, span_text, split_byte, LinkKey, LinkKeys,
    LinkWords, StreamBuffers, VALUE_SEPARATOR,
};
#[cfg(not(feature = "multicast-locator-keys"))]
use crate::locator_grammar::{split_once_byte, KEY_SEPARATOR};
#[cfg(feature = "stream-socket-buffers")]
use crate::locator_grammar::{SO_RCVBUF, SO_SNDBUF};
/// `iface=<name-or-address>` (zenoh `BIND_INTERFACE`): the interface a `udp/` endpoint's link is
/// placed on. An endpoint to listen on that names one is the group pico's listen opens there, and
/// one to dial is dialled from it ([`udp_link`]).
pub const IFACE_KEY: &str = "iface";
/// `iface=auto`, of a group: the first interface of the host a group is heard and sent on, chosen as
/// the group is first joined, whose name the endpoint names from then on ([`UdpGroup::name_iface`]).
/// An interface that has this name is the one it names, and so it is alone in a build without
/// `group-interface-auto`.
pub const IFACE_AUTO: &str = "auto";
/// `join=<group>|<group>...` (zenoh `UDP_MULTICAST_JOIN`): one list, the value the reader takes.
const JOIN_KEY: &str = "join";
/// `ttl=<n>` (zenoh `UDP_MULTICAST_TTL`).
pub const TTL_KEY: &str = "ttl";
/// `bind=<address:port>` (zenoh `BIND_SOCKET`).
pub const BIND_KEY: &str = "bind";
/// `dscp=<value>` (zenoh `DSCP`).
pub const DSCP_KEY: &str = "dscp";

/// The least a group's endpoint may state for the receive buffer of its joined socket
/// (`so_rcvbuf`): what waits there while a reader comes late, so a size under it loses datagrams of
/// one burst with nothing said. Judged on a host's sockets alone, of the stated value: what a system
/// then gives is warned of, not refused.
pub const LEAST_STATED_RECEIVE_BYTES: u32 = 400_000;

/// The shortest text a group endpoint's config span can follow: the shortest multicast address
/// written (`ff00::`) on port 0.
const SHORTEST_GROUP_HEAD: usize = "udp/[ff00::]:0#".len();

/// The shortest text one more extra group takes in a `join` list.
const SHORTEST_JOIN: usize = "|ff00::".len();

/// The most extra groups an endpoint of [`MAX_GROUP_ENDPOINT_LEN`] bytes can name: what its field
/// holds. The list's first group follows `join=` and no separator, hence the one byte added.
pub const GROUP_JOIN_CAPACITY: usize =
    (MAX_GROUP_ENDPOINT_LEN.saturating_sub(SHORTEST_GROUP_HEAD + "join=".len()) + 1)
        / SHORTEST_JOIN;

/// A group endpoint, read: what a session joins and which sockets it opens for it.
///
/// Which kinds there are is a property of the build (a raw Ethernet group exists only with the
/// raweth transport), so a reader in another crate names the kinds it opens and answers the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GroupLocator {
    /// A UDP multicast group.
    Udp(UdpGroup),
    /// A raw Ethernet group, as zenoh-pico reads a `reth/` endpoint.
    #[cfg(feature = "transport-link-raweth")]
    RawEth(crate::raweth_link::RethLocator),
}

impl GroupLocator {
    /// The UDP group this names, `None` for a group of another kind.
    pub fn udp(&self) -> Option<&UdpGroup> {
        match self {
            Self::Udp(group) => Some(group),
            #[cfg(feature = "transport-link-raweth")]
            Self::RawEth(_) => None,
        }
    }

    /// The UDP group this names, to be given its interface's name ([`UdpGroup::name_iface`]); `None`
    /// for a group of another kind.
    pub fn udp_mut(&mut self) -> Option<&mut UdpGroup> {
        match self {
            Self::Udp(group) => Some(group),
            #[cfg(feature = "transport-link-raweth")]
            Self::RawEth(_) => None,
        }
    }

    /// The raw Ethernet group this names, `None` for a group of another kind.
    #[cfg(feature = "transport-link-raweth")]
    pub fn raweth(&self) -> Option<&crate::raweth_link::RethLocator> {
        match self {
            Self::RawEth(group) => Some(group),
            Self::Udp(_) => None,
        }
    }

    /// The endpoint the group was read from, as written: the one copy of its text, whose views
    /// the group's fields are. A member's link is reported by it, and a stack whose links are a
    /// program's hands it the program as it is.
    pub fn endpoint(&self) -> &str {
        match self {
            Self::Udp(group) => group.endpoint(),
            #[cfg(feature = "transport-link-raweth")]
            Self::RawEth(group) => group.endpoint(),
        }
    }
}

/// What a group's endpoint states of the socket the link SENDS on, as written. `Default` states
/// nothing: the host's hop limit and address, what is sent unmarked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SendKeys {
    /// `ttl=`: the hop limit; `None` leaves the host's, which is 1: one subnet. Whether a
    /// datagram's header can carry it is the socket's question.
    pub ttl: Option<u32>,
    /// `bind=`: the local address, of the group's family. The joined socket binds the wildcard of
    /// its family, or it would not receive the group.
    pub bind: Option<SocketAddr>,
    /// `dscp=`: the traffic class, in upstream's accepted set; `None` leaves it unmarked.
    pub dscp: Option<u32>,
}

/// A UDP multicast group and the socket keys its endpoint states. Made only by
/// [`parse_group_locator`], so each extra group and the bound address are of the group's family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdpGroup {
    /// The endpoint as written, its interface's name in place of `auto` once one was chosen
    /// ([`Self::name_iface`]): the one copy of its text, which `iface` is a view of.
    endpoint: heapless::String<MAX_GROUP_ENDPOINT_LEN>,
    group: SocketAddr,
    /// Where `iface=`'s value lies in `endpoint`: empty when the endpoint names no interface, as
    /// an empty `iface=` names none.
    iface: (u16, u16),
    joins: heapless::Vec<IpAddr, GROUP_JOIN_CAPACITY>,
    #[cfg(feature = "multicast-locator-keys")]
    sends: SendKeys,
}

impl UdpGroup {
    /// The endpoint the group was read from, as written but for a chosen interface's name
    /// ([`Self::name_iface`]).
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The group's address and port; port 0 asks the host for one when the group is joined.
    pub fn group(&self) -> SocketAddr {
        self.group
    }

    /// `iface=`: the interface, by name or by one of its addresses, the membership is installed
    /// on and what is sent leaves by; `None` leaves the choice to the host.
    pub fn iface(&self) -> Option<&str> {
        let iface = span_text(&self.endpoint, self.iface);
        (!iface.is_empty()).then_some(iface)
    }

    /// Whether the endpoint leaves its interface to the joiner ([`IFACE_AUTO`]): never in a build
    /// without `group-interface-auto`, where the word is the name of an interface as any other.
    pub fn iface_is_auto(&self) -> bool {
        cfg!(feature = "group-interface-auto") && self.iface() == Some(IFACE_AUTO)
    }

    /// Name `name` where the endpoint names its interface, in its text as in [`Self::iface`]: whether
    /// it does. An endpoint that names none, and one whose text has no room for the name, stays as it
    /// was.
    pub fn name_iface(&mut self, name: &str) -> bool {
        let (start, end) = self.iface;
        let (Some(head), Some(tail)) = (
            self.endpoint.get(..usize::from(start)),
            self.endpoint.get(usize::from(end)..),
        ) else {
            return false;
        };
        let named = u16::try_from(name.len())
            .ok()
            .and_then(|len| start.checked_add(len));
        let Some(named) = named.filter(|_| start != end) else {
            return false;
        };
        let mut text = heapless::String::new();
        if [head, name, tail]
            .into_iter()
            .any(|part| push_text(&mut text, part).is_err())
        {
            return false;
        }
        self.endpoint = text;
        self.iface = (start, named);
        true
    }

    /// Every group of the `join=` list, in the order written, each of the group's family: joined
    /// beside the group by the one link.
    pub fn joins(&self) -> &[IpAddr] {
        &self.joins
    }

    /// What the endpoint states of the sending socket: nothing in a build without
    /// `multicast-locator-keys`, which refuses each of its keys.
    pub fn sends(&self) -> SendKeys {
        #[cfg(feature = "multicast-locator-keys")]
        {
            self.sends
        }
        #[cfg(not(feature = "multicast-locator-keys"))]
        {
            SendKeys::default()
        }
    }

    /// The buffers the endpoint states for the group's sockets (`so_sndbuf`, `so_rcvbuf`), read of the
    /// text as the group is joined: what a buffer held here would add to every group's row. None in a
    /// build without `stream-socket-buffers`, which reads neither key.
    pub fn buffers(&self) -> StreamBuffers {
        let config = endpoint_config(&self.endpoint);
        if config.is_empty() {
            return StreamBuffers::NONE;
        }
        read_link_config(config, GROUP_BUFFERS, PairRule::OF_THE_BUILD)
            .row
            .buffers
    }

    /// The receive buffer the endpoint states, where it is under [`LEAST_STATED_RECEIVE_BYTES`] and
    /// so refused on a host's sockets.
    pub fn receive_stated_too_small(&self) -> Option<u32> {
        self.buffers()
            .receive
            .filter(|&bytes| bytes < LEAST_STATED_RECEIVE_BYTES)
    }

    /// The words `words` took of `endpoint`'s config ([`read_udp_endpoint`]), for the group
    /// `group` names: `endpoint` kept as written, the interface held as a span of it.
    fn read(
        endpoint: &str,
        group: SocketAddr,
        words: &LinkWords<'_>,
    ) -> Result<Self, GroupLocatorError> {
        let iface = match words.get(LinkKey::Iface) {
            Some(name) => span_in(endpoint, name).ok_or(GroupLocatorError::BadValue(IFACE_KEY))?,
            None => (0, 0),
        };
        let mut joins = heapless::Vec::new();
        // Both presets join each group of the one list their reader takes: zenoh its first pair's
        // (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
        // `let join = config.values(UDP_MULTICAST_JOIN);`), pico its last pair's
        // (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
        // `for (char *ip = strsep(&joins_cursor, "|"); ip != NULL; ip = strsep(&joins_cursor, "|")) {`),
        // and neither joins an empty piece: zenoh reads no address in it, pico's membership of it
        // fails.
        if let Some(list) = words.get(LinkKey::Join) {
            for text in split_byte(list, VALUE_SEPARATOR) {
                let join = read_ip_addr(text.as_bytes())
                    .filter(|join| join.is_ipv4() == group.is_ipv4() && join.is_multicast())
                    .ok_or(GroupLocatorError::BadValue(JOIN_KEY))?;
                joins
                    .push(join)
                    .map_err(|_| GroupLocatorError::BadValue(JOIN_KEY))?;
            }
        }
        #[cfg(not(feature = "multicast-locator-keys"))]
        if let Some(key) = SEND_KEYS.into_iter().find(|key| words.get(*key).is_some()) {
            return Err(GroupLocatorError::KeyNotCarried(key.name()));
        }
        #[cfg(feature = "multicast-locator-keys")]
        let ttl = match words.get(LinkKey::Ttl).filter(|text| !text.is_empty()) {
            None => None,
            Some(text) => Some(
                crate::integer_text::read_u32(text).ok_or(GroupLocatorError::BadValue(TTL_KEY))?,
            ),
        };
        #[cfg(feature = "multicast-locator-keys")]
        let bind = match words.get(LinkKey::Bind) {
            None => None,
            Some(text) => Some(
                read_socket_addr(text.as_bytes())
                    .filter(|bind| bind.is_ipv4() == group.is_ipv4())
                    .ok_or(GroupLocatorError::BadValue(BIND_KEY))?,
            ),
        };
        #[cfg(feature = "multicast-locator-keys")]
        let dscp = match words.get(LinkKey::Dscp) {
            None => None,
            Some(text) => {
                Some(parse_dscp_value(text).ok_or(GroupLocatorError::BadValue(DSCP_KEY))?)
            }
        };
        #[cfg(feature = "stream-socket-buffers")]
        for (key, number) in [
            (LinkKey::SoRcvbuf, SO_RCVBUF),
            (LinkKey::SoSndbuf, SO_SNDBUF),
        ] {
            if words
                .get(key)
                .is_some_and(|text| number.value(text).is_err())
            {
                return Err(GroupLocatorError::BadValue(number.key));
            }
        }
        let mut text = heapless::String::new();
        push_text(&mut text, endpoint).map_err(|_| GroupLocatorError::TooLong)?;
        Ok(Self {
            endpoint: text,
            group,
            iface,
            joins,
            #[cfg(feature = "multicast-locator-keys")]
            sends: SendKeys { ttl, bind, dscp },
        })
    }
}

/// Why an endpoint names no group a session joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupLocatorError {
    /// The endpoint is longer than its kind's bound, [`MAX_GROUP_ENDPOINT_LEN`] for a UDP group:
    /// no row of the build holds it.
    TooLong,
    /// The endpoint is no `udp/` locator of a multicast address.
    NotAGroup,
    /// The key named holds a value no socket is opened with.
    BadValue(&'static str),
    /// The metadata or the config span is one the preset's reader refuses: under zenoh-pico's
    /// rule, a rest of the span with no `=` where a key is looked for
    /// (`vendor/zenoh-pico/src/protocol/config.c` @ `_Z_ERROR_LOG(_Z_ERR_CONFIG_INVALID_VALUE);`).
    Malformed,
    /// The config span names a key this build does not carry: `ttl`, `bind` or `dscp` in a
    /// build without `multicast-locator-keys` whose reader reads past a key it does not know.
    #[cfg(not(feature = "multicast-locator-keys"))]
    KeyNotCarried(&'static str),
}

impl GroupLocatorError {
    /// The refusal in the word a log names it with (`crate::transport_refusal::Refusal::cause`):
    /// the key a refusal names is the door's to write.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooLong => "group_too_long",
            Self::NotAGroup => "not_a_group",
            Self::BadValue(_) => "group_bad_value",
            Self::Malformed => "group_malformed",
            #[cfg(not(feature = "multicast-locator-keys"))]
            Self::KeyNotCarried(_) => "group_key_not_carried",
        }
    }
}

impl fmt::Display for GroupLocatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => f.write_str("the group endpoint is longer than its kind's bound"),
            Self::NotAGroup => f.write_str("the endpoint names no udp multicast group"),
            Self::BadValue(key) => write!(f, "the group endpoint's #{key}= holds no usable value"),
            Self::Malformed => f.write_str("the endpoint's metadata or config is malformed"),
            #[cfg(not(feature = "multicast-locator-keys"))]
            Self::KeyNotCarried(key) => {
                write!(
                    f,
                    "the group endpoint's #{key}= is no key this build carries"
                )
            }
        }
    }
}

/// A `udp/` endpoint read by a preset's rule ([`read_udp_endpoint`]): its socket address, of
/// any kind, and the words its config gives the keys a group and a scout read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UdpEndpoint<'a> {
    /// The address and the port the endpoint names.
    pub address: SocketAddr,
    /// The value the rule took of each key read, as written.
    pub words: LinkWords<'a>,
}

impl<'a> UdpEndpoint<'a> {
    /// `iface=`: the interface the endpoint names, `None` for none or an empty one.
    pub fn iface(&self) -> Option<&'a str> {
        self.words
            .get(LinkKey::Iface)
            .filter(|iface| !iface.is_empty())
    }
}

/// The keys of the sending socket, which a build reads with `multicast-locator-keys` alone.
#[cfg(not(feature = "multicast-locator-keys"))]
const SEND_KEYS: [LinkKey; 3] = [LinkKey::Ttl, LinkKey::Bind, LinkKey::Dscp];

/// The keys of a `udp/` endpoint's config read under `rule`: zenoh-pico's link's (`iface`,
/// `tout`, `join`; `vendor/zenoh-pico/include/zenoh-pico/link/config/udp.h` @
/// `#define UDP_CONFIG_JOIN_KEY 0x03`), and the three of `multicast-locator-keys` where the
/// build carries them or, by zenoh's rule, to be refused by name.
const fn udp_keys(rule: PairRule) -> LinkKeys {
    let link = LinkKeys::NONE
        .with(LinkKey::Iface)
        .with(LinkKey::Tout)
        .with(LinkKey::Join);
    // The keys every link's statement reads of its endpoint, where the build states its links.
    let link = if cfg!(feature = "link-settings") {
        link.and(crate::locator_grammar::BATCH_KEYS)
    } else {
        link
    };
    let link = if cfg!(feature = "link-times") {
        link.and(crate::locator_grammar::RETRY_KEYS)
            .and(crate::locator_grammar::LINK_TIME_KEYS)
    } else {
        link
    };
    if cfg!(feature = "multicast-locator-keys") || !rule.is_pico() {
        link.with(LinkKey::Ttl)
            .with(LinkKey::Bind)
            .with(LinkKey::Dscp)
    } else {
        link
    }
}

/// The keys of the buffers a group's sockets are given, where the build sizes a link's sockets
/// (`stream-socket-buffers`): zenoh-pico's multicast link has none, and wz's reads them as its
/// `udp/` links do, a burst of the group's members being held by the one joined socket.
const GROUP_BUFFERS: LinkKeys = if cfg!(feature = "stream-socket-buffers") {
    LinkKeys::NONE
        .with(LinkKey::SoSndbuf)
        .with(LinkKey::SoRcvbuf)
} else {
    LinkKeys::NONE
};

/// The keys a group's endpoint is read by: every `udp/` endpoint's ([`udp_keys`]) and the buffers of
/// its sockets.
const fn group_keys(rule: PairRule) -> LinkKeys {
    udp_keys(rule).and(GROUP_BUFFERS)
}

/// Whether the metadata of `parts` is one `rule`'s reader takes: zenoh-pico refuses a span with no
/// `=` ([`EndpointView::metadata_unread`]); zenoh keeps every pair of it.
fn read_metadata(parts: &EndpointView<'_>, rule: PairRule) -> Result<(), GroupLocatorError> {
    if rule.is_pico() && parts.metadata_unread() {
        Err(GroupLocatorError::Malformed)
    } else {
        Ok(())
    }
}

/// The `udp/` endpoint `parts` cut, its `keys` read by `rule`.
fn read_udp<'a>(
    parts: &EndpointView<'a>,
    keys: LinkKeys,
    rule: PairRule,
) -> Result<UdpEndpoint<'a>, GroupLocatorError> {
    if parts.scheme != Scheme::Udp {
        return Err(GroupLocatorError::NotAGroup);
    }
    let address = read_socket_addr(parts.address.as_bytes()).ok_or(GroupLocatorError::NotAGroup)?;
    read_metadata(parts, rule)?;
    let read = read_link_config(parts.config, keys, rule);
    if read.malformed {
        return Err(GroupLocatorError::Malformed);
    }
    Ok(UdpEndpoint {
        address,
        words: read.words,
    })
}

/// Name in the log each key of `endpoint`, a group's to join or, with `scouts`, a scout's to ask, that
/// is read for neither: those of its metadata, of which a group's link reads none
/// ([`EndpointView::tell_unread_metadata`]), and of its config ([`EndpointView::admits_keys`]), one of
/// the sending socket with what the build would read it with. Once, where it is opened.
pub fn tell_unread_keys(endpoint: &str, scouts: bool) {
    let parts = read_endpoint(endpoint);
    parts.tell_unread_metadata();
    if parts.config.is_empty() {
        return;
    }
    #[cfg(feature = "transport-link-raweth")]
    if parts.scheme == Scheme::Reth {
        let keys = crate::raweth_link::RETH_KEYS;
        parts.admits_keys(keys, &|pair| keys.reads(pair));
        return;
    }
    let keys = if scouts {
        udp_keys(PairRule::OF_THE_BUILD)
    } else {
        group_keys(PairRule::OF_THE_BUILD)
    };
    parts.admits_keys(keys, &|pair| {
        keys.reads(pair) || tells_send_key(&parts, pair)
    });
}

/// Whether `pair`, which the build does not read, is of a key of the sending socket, named in the log
/// here with the capability that reads it: a member that sends from a port its endpoint states, or so it
/// reads, sends from one of the host's.
#[cfg(not(feature = "multicast-locator-keys"))]
fn tells_send_key(parts: &EndpointView<'_>, pair: &str) -> bool {
    let key = split_once_byte(pair, KEY_SEPARATOR).map_or(pair, |(key, _)| key);
    let told = SEND_KEYS.into_iter().any(|send| send.name() == key);
    if told {
        let locator = parts.locator;
        crate::diag_warn!(
            "the endpoint {locator}: the key `{key}` is passed over, unread: a build with \
             multicast-locator-keys reads it"
        );
    }
    told
}

#[cfg(feature = "multicast-locator-keys")]
fn tells_send_key(_: &EndpointView<'_>, _: &str) -> bool {
    false
}

/// Read `endpoint` as a `udp/` endpoint by `rule`, the preset's: the one reading of a group's
/// endpoint ([`parse_group_locator`]) and of a scout's locator, which zenoh-pico reads by the one
/// reader of its links (`vendor/zenoh-pico/src/session/scout.c` @
/// `_Z_RETURN_IF_ERR(_z_endpoint_from_string(&endpoint, locator));`). The address may be any:
/// a scout asks a unicast one as zenoh-pico's scout dials it.
#[inline(never)]
pub fn read_udp_endpoint(
    endpoint: &str,
    rule: PairRule,
) -> Result<UdpEndpoint<'_>, GroupLocatorError> {
    read_udp(&read_endpoint(endpoint), udp_keys(rule), rule)
}

/// Read `endpoint` as the group a session joins, its metadata and its config read by `rule`,
/// the preset's ([`read_udp_endpoint`]).
///
/// A `reth/` endpoint, in a build with the raweth transport, is read as zenoh-pico reads one
/// (`raweth_link::parse_reth_locator`), to its own bound,
/// `MAX_RAWETH_ENDPOINT_LEN`, since it carries a table a UDP group's endpoint does not.
///
/// The text is read by the one reader of an endpoint ([`read_endpoint`]), its scheme told by the
/// tag. Out of line: an engine's open of a group calls it, and in line the grammar of the text
/// and of its keys was a copy of its own there.
#[inline(never)]
pub fn parse_group_locator(
    endpoint: &str,
    rule: PairRule,
) -> Result<GroupLocator, GroupLocatorError> {
    let parts = read_endpoint(endpoint);
    #[cfg(feature = "transport-link-raweth")]
    if parts.scheme == Scheme::Reth {
        read_metadata(&parts, rule)?;
        return crate::raweth_link::parse_reth_locator(endpoint, rule)
            .map(GroupLocator::RawEth)
            .map_err(|e| match e {
                crate::raweth_link::RawEthError::TooLong => GroupLocatorError::TooLong,
                crate::raweth_link::RawEthError::MalformedConfig => GroupLocatorError::Malformed,
                _ => GroupLocatorError::NotAGroup,
            });
    }
    let read = read_udp(&parts, group_keys(rule), rule)?;
    if endpoint.len() > MAX_GROUP_ENDPOINT_LEN {
        return Err(GroupLocatorError::TooLong);
    }
    if !read.address.ip().is_multicast() {
        return Err(GroupLocatorError::NotAGroup);
    }
    UdpGroup::read(endpoint, read.address, &read.words).map(GroupLocator::Udp)
}

/// Whether a datagram a group link read from `from` is one this member sent from `own`, the
/// address its datagrams leave from: the address, the port and, for IPv6, the scope, as
/// upstream's link compares the source with the address its send socket is bound to
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `if self.unicast_addr == addr {`). A
/// link drops such a datagram before its session reads or counts it: it is none of the group's
/// traffic. An unspecified `own` names no source a datagram has.
#[inline]
pub fn sent_by_own(own: SocketAddr, from: SocketAddr) -> bool {
    match (own, from) {
        (SocketAddr::V6(own), SocketAddr::V6(from)) => {
            own.ip() == from.ip() && own.port() == from.port() && own.scope_id() == from.scope_id()
        }
        (SocketAddr::V4(own), SocketAddr::V4(from)) => own == from,
        _ => false,
    }
}

/// The side of an open an endpoint is read for: one the open dials, or the one it listens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenSide {
    /// A locator of the config's connect list.
    Connect,
    /// The locator the config listens on.
    Listen,
}

/// The link a `udp/` endpoint opens on one side of an open ([`udp_link`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UdpLink {
    /// A unicast link: dialled, or bound to listen on.
    Unicast,
    /// The group the endpoint's address names, joined on the interface its `iface` key names.
    Group,
    /// A group's address to listen on that names no interface: zenoh-pico's listen has no link for
    /// it, and the policy `multicast-link-requires-iface` decides whether a session joins it.
    UnpinnedGroup,
}

/// The link `endpoint` opens on `side`, read off its text as zenoh-pico's open selects one;
/// `None` for an endpoint that is no `udp/` one.
///
/// To listen on, an endpoint whose config span names an interface is a group whatever its address,
/// as zenoh-pico's listen takes its multicast link for it
/// (`vendor/zenoh-pico/src/link/link.c` @ `if (_z_endpoint_udp_multicast_valid(&ep) == _Z_RES_OK) {`),
/// whose test asks for the key and nothing of the address
/// (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `if (iface == NULL) {`); one that names none
/// is a group with no interface where its address is a group's, and unicast otherwise.
///
/// To dial, an endpoint is unicast whatever it names: zenoh-pico's open has no multicast arm
/// (`vendor/zenoh-pico/src/link/link.c` @ `if (_z_endpoint_udp_unicast_valid(&ep) == _Z_RES_OK) {`)
/// and its unicast link dials from the interface the key names
/// (`vendor/zenoh-pico/src/link/unicast/udp.c` @ `return _z_udp_unicast_open(`). A session
/// that joins a group it connects to reads its connect locators as a listen locator is read
/// (`connect-joins-group`).
///
/// The metadata and the config are read by `rule`, the preset's, with the keys a group's endpoint
/// is read with ([`read_udp_endpoint`]): under zenoh-pico's an interface named after a key the
/// link does not know is none. A text the rule refuses is read as unicast, so the open's reading of
/// a unicast endpoint refuses it as pico's parser does.
pub fn udp_link(endpoint: &str, side: OpenSide, rule: PairRule) -> Option<UdpLink> {
    udp_link_of(&read_endpoint(endpoint), side, rule)
}

/// [`udp_link`] of the endpoint `parts` is the reading of, for a caller that read it.
pub fn udp_link_of(parts: &EndpointView<'_>, side: OpenSide, rule: PairRule) -> Option<UdpLink> {
    if parts.scheme != Scheme::Udp {
        return None;
    }
    let read = read_link_config(parts.config, udp_keys(rule), rule);
    if read.malformed || read_metadata(parts, rule).is_err() {
        return Some(UdpLink::Unicast);
    }
    let names_iface = read.words.get(LinkKey::Iface).is_some();
    let group_address = || {
        read_socket_addr(parts.address.as_bytes())
            .is_some_and(|address| address.ip().is_multicast())
    };
    Some(match side {
        OpenSide::Listen if names_iface => UdpLink::Group,
        OpenSide::Listen if group_address() => UdpLink::UnpinnedGroup,
        OpenSide::Listen | OpenSide::Connect => UdpLink::Unicast,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;
    use core::net::{Ipv4Addr, Ipv6Addr};

    /// A source is a member's own when the address, the port and an IPv6 scope are its own; a
    /// different port, address, scope or family is another member's.
    #[test]
    fn a_source_is_the_members_own_only_by_address_port_and_scope() {
        use core::net::SocketAddrV6;
        let own = SocketAddr::from((Ipv4Addr::new(10, 0, 0, 5), 40_000));
        assert!(sent_by_own(own, own));
        assert!(!sent_by_own(
            own,
            SocketAddr::from((Ipv4Addr::new(10, 0, 0, 5), 40_001))
        ));
        assert!(!sent_by_own(
            own,
            SocketAddr::from((Ipv4Addr::new(10, 0, 0, 6), 40_000))
        ));
        let link_local: Ipv6Addr = "fe80::5".parse().expect("an address");
        let v6 = |scope| SocketAddr::V6(SocketAddrV6::new(link_local, 40_000, 0, scope));
        assert!(sent_by_own(v6(2), v6(2)));
        assert!(
            !sent_by_own(v6(2), v6(3)),
            "the same address on another interface"
        );
        assert!(
            sent_by_own(
                v6(2),
                SocketAddr::V6(SocketAddrV6::new(link_local, 40_000, 7, 2))
            ),
            "the flow label is no part of the source"
        );
        assert!(!sent_by_own(own, v6(0)), "another family");
        let wildcard = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 40_000));
        assert!(!sent_by_own(wildcard, own), "a wildcard names no source");
    }

    /// `endpoint` read by zenoh's rule.
    fn zenoh(endpoint: &str) -> Result<GroupLocator, GroupLocatorError> {
        parse_group_locator(endpoint, PairRule::ZENOH)
    }

    /// `endpoint` read by zenoh-pico's rule.
    fn pico(endpoint: &str) -> Result<GroupLocator, GroupLocatorError> {
        parse_group_locator(endpoint, PairRule::PICO)
    }

    fn udp(endpoint: &str) -> UdpGroup {
        match zenoh(endpoint) {
            Ok(GroupLocator::Udp(group)) => group,
            other => panic!("{endpoint}: {other:?}"),
        }
    }

    /// Every key is read into its field from its first value, `join` as the list that value is. The keys are spread over two endpoints, each within
    /// `MAX_GROUP_ENDPOINT_LEN`.
    #[cfg(feature = "multicast-locator-keys")]
    #[test]
    fn every_key_is_read_into_its_field() {
        let group = udp(
            "udp/239.1.2.3:7447?rel=0#iface=eth0;ttl=8;join=239.1.2.4|239.1.2.5;join=239.1.2.6;ttl=9",
        );
        assert_eq!(
            group.group(),
            SocketAddr::from((Ipv4Addr::new(239, 1, 2, 3), 7447))
        );
        assert_eq!(group.iface(), Some("eth0"));
        assert_eq!(
            group.joins(),
            [
                IpAddr::V4(Ipv4Addr::new(239, 1, 2, 4)),
                IpAddr::V4(Ipv4Addr::new(239, 1, 2, 5))
            ]
        );
        assert_eq!(
            group.sends(),
            SendKeys {
                ttl: Some(8),
                bind: None,
                dscp: None,
            }
        );

        let bound = udp("udp/239.1.2.3:7447#bind=10.0.0.1:0;dscp=0x10;bind=10.0.0.2:0;dscp=0x20");
        assert_eq!(
            bound.sends(),
            SendKeys {
                ttl: None,
                bind: Some(SocketAddr::from((Ipv4Addr::new(10, 0, 0, 1), 0))),
                dscp: Some(0x10),
            }
        );
        assert_eq!(bound.iface(), None);
        assert!(bound.joins().is_empty());

        let v6 = udp("udp/[ff05::7a:7703]:0#join=ff02::1;iface=");
        assert_eq!(v6.group().port(), 0);
        assert_eq!(v6.iface(), None);
        assert_eq!(
            v6.joins(),
            [IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1))]
        );
        assert_eq!(v6.sends(), SendKeys::default());
    }

    /// An empty pair is passed over and the config is read around it, by either rule, zenoh's
    /// passing over one of the metadata too. Turned red by a reader that ends at an empty pair.
    #[test]
    fn an_empty_pair_is_passed_over() {
        let group = udp("udp/239.1.2.3:7447?;rel=0;#;iface=eth0;;");
        assert_eq!(group.iface(), Some("eth0"));
        assert!(udp("udp/239.1.2.3:7447?#iface=eth0").iface().is_some());
        let read = pico("udp/239.1.2.3:7447#;iface=eth0").expect("pico's reading");
        assert_eq!(read.udp().and_then(UdpGroup::iface), Some("eth0"));
        let read = pico("udp/239.1.2.3:7447#iface=eth0;;join=239.1.2.4").expect("pico's reading");
        assert_eq!(
            read.udp().map(|group| (group.iface(), group.joins().len())),
            Some((Some("eth0"), 1))
        );
    }

    /// A key given twice keeps its first value under zenoh's rule and its last under
    /// zenoh-pico's, `join` among them. Turned red by a rule that takes the other value.
    #[test]
    fn a_repeated_key_keeps_the_value_its_rule_takes() {
        let text = "udp/239.1.2.3:7447#iface=eth0;join=239.1.2.4;iface=eth1;join=239.1.2.5";
        let keep = |read: Result<GroupLocator, GroupLocatorError>| {
            let read = read.expect("a group");
            let group = read.udp().expect("a udp group");
            (
                alloc::string::String::from(group.iface().unwrap_or_default()),
                group.joins().to_vec(),
            )
        };
        assert_eq!(
            keep(zenoh(text)),
            (
                "eth0".into(),
                alloc::vec![IpAddr::V4(Ipv4Addr::new(239, 1, 2, 4))]
            )
        );
        assert_eq!(
            keep(pico(text)),
            (
                "eth1".into(),
                alloc::vec![IpAddr::V4(Ipv4Addr::new(239, 1, 2, 5))]
            )
        );
    }

    /// An endpoint with two bad keys is refused for the one judged first, whatever the order they
    /// are written in: the interface, then every group of the `join` list, then the rest. A bad
    /// group written after a good one refuses the endpoint as well. Turned red by a reader that
    /// judges the keys in the order they are written, or one that stops at the list's first group.
    #[test]
    fn two_bad_keys_are_refused_for_the_first_one_judged() {
        assert_eq!(
            zenoh("udp/239.1.2.3:7447#ttl=x;join=10.0.0.1"),
            Err(GroupLocatorError::BadValue(JOIN_KEY))
        );
        assert_eq!(
            zenoh("udp/239.1.2.3:7447#join=239.1.2.4|10.0.0.1"),
            Err(GroupLocatorError::BadValue(JOIN_KEY))
        );
        assert_eq!(
            zenoh("udp/[ff05::1]:7447#join=239.1.2.4"),
            Err(GroupLocatorError::BadValue(JOIN_KEY)),
            "a join of the other family"
        );
        assert!(zenoh("udp/239.1.2.3:7447#other=1;iface=eth0").is_ok());
    }

    /// The endpoint is kept as written, in its case and the form its address was written in, and
    /// the interface read from it is a view of that one text: a member's link is reported by the
    /// endpoint as zenoh-pico reports it, the address as the user wrote it
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `static z_result_t _z_locator_address_from_string(_z_string_t *address, const _z_string_t *str) {`),
    /// while the group is read to its value. Turned red by an endpoint written back from the
    /// parsed address (`[ff02::1]` for `[FF02:0:0:0:0:0:0:1]`), or an interface kept apart and
    /// read back otherwise.
    #[test]
    fn the_endpoint_is_held_as_written_and_its_interface_is_a_view_of_it() {
        for (endpoint, iface) in [
            ("udp/224.0.0.224:7446#iface=eth0", Some("eth0")),
            ("udp/[FF02:0:0:0:0:0:0:1]:7447#iface=eth1", Some("eth1")),
            ("udp/[ff02::AB]:7447?rel=0#join=ff02::1;iface=", None),
            ("udp/[ff05::7a:7703]:0", None),
        ] {
            let group = udp(endpoint);
            assert_eq!(group.endpoint(), endpoint, "{endpoint}");
            assert_eq!(
                zenoh(endpoint).map(|read| alloc::string::String::from(read.endpoint())),
                Ok(alloc::string::String::from(endpoint))
            );
            assert_eq!(group.iface(), iface, "{endpoint}");
        }
        assert_eq!(
            udp("udp/[FF02:0:0:0:0:0:0:1]:7447").group(),
            SocketAddr::from((Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1), 7447)),
            "the address is read to its value whatever its form"
        );
    }

    /// The group's address and a `join` are read as `core::net` reads an address of either
    /// family, through the one reader of address text, so the multicast step links no reader of
    /// its own. Turned red by a reader that takes what `core::net` refuses (a leading zero in an
    /// octet, an empty scope) or refuses what it takes (a scope, a port with leading zeros).
    #[test]
    fn the_group_and_its_joins_are_read_as_core_reads_them() {
        use core::str::FromStr;
        for address in [
            "239.1.2.3:7447",
            "239.001.2.3:7447",
            "239.1.2.3:+7447",
            "239.1.2.3:07447",
            "224.0.0.224:65536",
            "[ff02::1]:7447",
            "[ff02::1%3]:7447",
            "[ff02::1%]:7447",
            "[ff02::1]",
        ] {
            let core = SocketAddr::from_str(address)
                .ok()
                .filter(|group| group.ip().is_multicast());
            let ours = zenoh(&alloc::format!("udp/{address}"))
                .ok()
                .and_then(|group| group.udp().map(UdpGroup::group));
            assert_eq!(ours, core, "{address}");
        }
        for join in [
            "239.1.2.4",
            "239.01.2.4",
            "ff02::1",
            "::ffff:239.1.2.4",
            "239.1.2.4:1",
        ] {
            let core = IpAddr::from_str(join)
                .ok()
                .filter(|join| join.is_ipv4() && join.is_multicast());
            let ours = zenoh(&alloc::format!("udp/239.1.2.3:7447#join={join}"))
                .ok()
                .and_then(|group| group.udp().and_then(|group| group.joins().first().copied()));
            assert_eq!(ours, core, "{join}");
        }
    }

    /// A group's endpoint states the buffers of its sockets where the build sizes a link's: each is
    /// read, the value the build's rule takes of a key written twice, a value that is no number
    /// refused by its key as a group's other keys are, and an endpoint that states none (the
    /// CONTROL) asks for none. A scout's endpoint opens no socket the keys size, so its reader reads
    /// past them. Turned red by a group that reads past them, which opens on the host's default with
    /// no refusal.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_group_reads_the_buffers_of_its_sockets() {
        let buffers = |config: &str| {
            let text = alloc::format!("udp/239.1.2.3:7447{config}");
            parse_group_locator(&text, PairRule::OF_THE_BUILD)
                .map(|read| read.udp().expect("a udp group").buffers())
        };
        let of = |send, receive| Ok(StreamBuffers { send, receive });
        assert_eq!(buffers(""), of(None, None), "CONTROL");
        assert_eq!(buffers("#iface=lo"), of(None, None), "CONTROL");
        assert_eq!(
            buffers("#iface=lo;so_rcvbuf=4000000"),
            of(None, Some(4_000_000))
        );
        assert_eq!(
            buffers("#so_sndbuf=8192;iface=lo;so_rcvbuf=65536"),
            of(Some(8_192), Some(65_536))
        );
        let taken = if PairRule::OF_THE_BUILD.is_pico() {
            2
        } else {
            1
        };
        assert_eq!(buffers("#so_rcvbuf=1;so_rcvbuf=2"), of(None, Some(taken)));
        for (config, key) in [
            ("#so_rcvbuf=big", "so_rcvbuf"),
            ("#so_rcvbuf=", "so_rcvbuf"),
            ("#so_sndbuf=-1", "so_sndbuf"),
        ] {
            assert_eq!(
                buffers(config),
                Err(GroupLocatorError::BadValue(key)),
                "{config}"
            );
        }
        let scout = "udp/224.0.0.224:7446#so_rcvbuf=big;iface=lo";
        let read = read_udp_endpoint(scout, PairRule::OF_THE_BUILD).expect("a scout's");
        assert_eq!(read.iface(), Some("lo"));
    }

    /// Only a `udp/` locator of a multicast address names a group, the scheme read whole and in
    /// its case by the endpoint's one reader. Turned red by a scheme told by a prefix of its name,
    /// by its case, or past the locator's end.
    #[test]
    fn an_endpoint_that_names_no_udp_group_is_refused() {
        for endpoint in [
            "udp/127.0.0.1:7447#iface=lo",
            "tcp/239.1.2.3:7447",
            "udpx/239.1.2.3:7447",
            "UDP/239.1.2.3:7447",
            "udp?rel=0/239.1.2.3:7447",
            "/239.1.2.3:7447",
            "udp/239.1.2.3",
            "udp/group.example:7447",
            "not a locator",
        ] {
            assert_eq!(
                zenoh(endpoint),
                Err(GroupLocatorError::NotAGroup),
                "{endpoint}"
            );
        }
        #[cfg(not(feature = "transport-link-raweth"))]
        assert_eq!(
            zenoh("reth/00:00:00:00:00:00"),
            Err(GroupLocatorError::NotAGroup),
            "a build without the raweth transport joins no raw Ethernet group"
        );
    }

    /// With the raweth transport a `reth/` endpoint is a raw Ethernet group, read to its own
    /// bound, which holds a table a UDP group's bound would refuse; its metadata is held to what
    /// a group keeps, as a UDP group's is.
    #[test]
    #[cfg(feature = "transport-link-raweth")]
    fn a_reth_endpoint_is_a_raw_ethernet_group_read_to_its_own_bound() {
        use crate::caps::MAX_RAWETH_ENDPOINT_LEN;

        let endpoint = "reth/01:02:03:04:05:06#iface=eth0;ethtype=1234;\
                        mapping=demo/a#11:12:13:14:15:16#,demo/b/**#01:02:03:04:05:06#0102;\
                        whitelist=11:12:13:14:15:16";
        assert!(endpoint.len() > MAX_GROUP_ENDPOINT_LEN);
        let group = zenoh(endpoint).expect("a raw Ethernet group");
        assert_eq!(group.udp(), None);
        let reth = group.raweth().expect("a raw Ethernet group");
        assert_eq!(reth.interface(), "eth0");
        assert_eq!(reth.mapping_len(), 2);

        assert!(zenoh("reth/01:02:03:04:05:06?rel=1").is_ok());
        assert_eq!(
            pico("reth/01:02:03:04:05:06?junk"),
            Err(GroupLocatorError::Malformed)
        );
        let mut long = String::from("reth/01:02:03:04:05:06#x=");
        while long.len() <= MAX_RAWETH_ENDPOINT_LEN {
            long.push('e');
        }
        assert_eq!(zenoh(&long), Err(GroupLocatorError::TooLong));
    }

    /// A key no socket can be opened with is refused by its name, before any socket exists: an
    /// extra group or a bound address of the other family, an extra group that is no group, a
    /// bound address that is no literal, and a hop limit or traffic class that does not parse.
    #[test]
    fn a_key_no_socket_is_opened_with_is_refused_by_name() {
        for (endpoint, key) in [
            ("udp/239.1.2.3:7447#join=ff02::1", JOIN_KEY),
            ("udp/[ff02::1]:7447#join=239.1.2.4", JOIN_KEY),
            ("udp/239.1.2.3:7447#join=10.0.0.1", JOIN_KEY),
            ("udp/239.1.2.3:7447#join=nope", JOIN_KEY),
        ] {
            assert_eq!(
                zenoh(endpoint),
                Err(GroupLocatorError::BadValue(key)),
                "{endpoint}"
            );
        }
        #[cfg(feature = "multicast-locator-keys")]
        {
            for (endpoint, key) in [
                ("udp/239.1.2.3:7447#bind=[::1]:0", BIND_KEY),
                ("udp/239.1.2.3:7447#bind=localhost:0", BIND_KEY),
                ("udp/239.1.2.3:7447#bind=", BIND_KEY),
                ("udp/239.1.2.3:7447#ttl=-1", TTL_KEY),
                ("udp/239.1.2.3:7447#dscp=0x04|nope", DSCP_KEY),
            ] {
                assert_eq!(
                    zenoh(endpoint),
                    Err(GroupLocatorError::BadValue(key)),
                    "{endpoint}"
                );
            }
            assert_eq!(udp("udp/239.1.2.3:7447#ttl=").sends().ttl, None);
        }
    }

    /// A build without `multicast-locator-keys` refuses `ttl`, `bind` and `dscp` by name,
    /// whatever their value, and reads `iface` and `join` as every build does. The CONTROL is
    /// the same group with the two keys zenoh-pico reads. Turned red by a reader that skips a key
    /// it does not carry, or that refuses one by another name.
    #[cfg(not(feature = "multicast-locator-keys"))]
    #[test]
    fn a_build_without_the_locator_keys_refuses_them_by_name() {
        let group = udp("udp/239.1.2.3:7447#iface=eth0;join=239.1.2.4");
        assert_eq!(group.iface(), Some("eth0"), "CONTROL: iface is read");
        assert_eq!(group.joins().len(), 1, "CONTROL: join is read");
        assert_eq!(group.sends(), SendKeys::default());
        // Laid out where the build reads by zenoh's rule, which refuses them.
        let by_name = LinkKey::Ttl.read_by_the_build();
        for (endpoint, key) in [
            ("udp/239.1.2.3:7447#iface=eth0;ttl=8", TTL_KEY),
            ("udp/239.1.2.3:7447#ttl=", TTL_KEY),
            ("udp/239.1.2.3:7447#bind=10.0.0.1:0", BIND_KEY),
            ("udp/239.1.2.3:7447#join=239.1.2.4;dscp=0x10", DSCP_KEY),
        ]
        .into_iter()
        .filter(|_| by_name)
        {
            assert_eq!(
                zenoh(endpoint),
                Err(GroupLocatorError::KeyNotCarried(key)),
                "{endpoint}"
            );
        }
        // By zenoh-pico's rule it is a key its link does not know, passed over.
        let group = pico("udp/239.1.2.3:7447#iface=eth0;ttl=8;join=239.1.2.4").expect("pico's");
        let group = group.udp().expect("a udp group");
        assert_eq!((group.iface(), group.joins().len()), (Some("eth0"), 1));
    }

    /// The metadata is refused only where the preset's reader refuses it: zenoh keeps every pair,
    /// and zenoh-pico reads it with no key, so it refuses a span with no `=` and takes any other.
    /// Turned red by a reader that judges what the metadata asks for, or by a pico reading that
    /// takes a span with no `=`.
    #[test]
    fn metadata_is_refused_only_where_the_presets_reader_refuses_it() {
        for endpoint in [
            "udp/239.1.2.3:7447?rel=1",
            "udp/239.1.2.3:7447?rel=0;rel=1",
            "udp/239.1.2.3:7447?prio=1-3",
            "udp/239.1.2.3:7447?junk;rel=1",
            "udp/239.1.2.3:7447?#join=239.1.2.4",
        ] {
            assert!(zenoh(endpoint).is_ok(), "{endpoint}");
            assert!(pico(endpoint).is_ok(), "{endpoint}");
        }
        for endpoint in ["udp/239.1.2.3:7447?junk", "udp/239.1.2.3:7447?;"] {
            assert!(zenoh(endpoint).is_ok(), "{endpoint}");
            assert_eq!(
                pico(endpoint),
                Err(GroupLocatorError::Malformed),
                "{endpoint}"
            );
        }
        assert_eq!(
            pico("udp/239.1.2.3:7447#iface=eth0;bare"),
            Err(GroupLocatorError::Malformed),
            "a word of the config with no `=`"
        );
    }

    /// A scout's locator is read by the one reader of a `udp/` endpoint: any address, a
    /// unicast one as zenoh-pico's scout dials it, its interface by the preset's rule, an empty
    /// one none. Turned red by a reader that refuses a unicast address, or keeps an empty
    /// interface.
    #[test]
    fn a_scout_locator_is_read_by_the_one_udp_reader() {
        let read = read_udp_endpoint("udp/192.0.2.9:7446#iface=eth0;iface=eth1", PairRule::PICO)
            .expect("a unicast address");
        assert_eq!(
            read.address,
            SocketAddr::from((Ipv4Addr::new(192, 0, 2, 9), 7446))
        );
        assert_eq!(read.iface(), Some("eth1"));
        let read =
            read_udp_endpoint("udp/224.0.0.224:7446#iface=", PairRule::ZENOH).expect("a group");
        assert_eq!(read.iface(), None);
        assert_eq!(
            read_udp_endpoint("tcp/224.0.0.224:7446", PairRule::PICO),
            Err(GroupLocatorError::NotAGroup)
        );
    }

    /// An endpoint that leaves its interface to the joiner is named the one chosen, in its text and
    /// in what is read of it, whatever stands beside the key, and the word is written back as it was.
    /// CONTROLS: another word, an address and an endpoint without the key leave nothing to the
    /// joiner, nor does any in a build without `group-interface-auto`. Turned red by a name that does
    /// not move the view of it, or that takes a byte of what lies beside it.
    #[test]
    fn a_chosen_interface_is_named_where_the_endpoint_left_it_open() {
        let read = |endpoint: &str| {
            let read = parse_group_locator(endpoint, PairRule::OF_THE_BUILD).expect("a group");
            read.udp().expect("a UDP group").clone()
        };
        for (head, tail) in [
            ("udp/239.1.2.3:7447#iface=", ""),
            ("udp/239.1.2.3:7447#iface=", ";join=239.1.2.4"),
            ("udp/[ff05::7]:7447#join=ff02::1;iface=", ""),
        ] {
            let written = alloc::format!("{head}auto{tail}");
            let mut group = read(&written);
            let left = cfg!(feature = "group-interface-auto");
            assert_eq!(group.iface_is_auto(), left, "{written}");
            for name in ["enp0s31f6", "e0", "{6B29FC40-CA47-1067-B31D-00DD010662DA}"] {
                assert!(group.name_iface(name));
                assert_eq!(group.endpoint(), alloc::format!("{head}{name}{tail}"));
                assert_eq!(group.iface(), Some(name));
                assert!(!group.iface_is_auto());
                assert_eq!(group, read(group.endpoint()), "read as if written so");
            }
            assert!(group.name_iface(IFACE_AUTO));
            assert_eq!(group, read(&written));
        }
        for other in [
            "#iface=auto0",
            "#iface=Auto",
            "#iface=10.0.0.1",
            "#iface=",
            "",
        ] {
            assert!(!read(&alloc::format!("udp/239.1.2.3:7447{other}")).iface_is_auto());
        }
        let mut unnamed = read("udp/239.1.2.3:7447");
        assert!(!unnamed.name_iface("eth0"), "nothing to name");
        assert_eq!(unnamed.endpoint(), "udp/239.1.2.3:7447");
    }

    /// A name an endpoint's text has no room for leaves the endpoint as it was, and one that fills
    /// it to its bound is named. Turned red by a name cut short.
    #[test]
    fn a_chosen_interface_past_the_bound_of_the_text_is_not_named() {
        let written = "udp/239.1.2.3:7447#iface=auto";
        let mut group = parse_group_locator(written, PairRule::OF_THE_BUILD).expect("a group");
        let group = group.udp_mut().expect("a UDP group");
        let room = MAX_GROUP_ENDPOINT_LEN - (written.len() - IFACE_AUTO.len());
        assert!(!group.name_iface(&"x".repeat(room + 1)));
        assert_eq!((group.endpoint(), group.iface()), (written, Some("auto")));
        assert!(group.name_iface(&"x".repeat(room)));
        assert_eq!(group.endpoint().len(), MAX_GROUP_ENDPOINT_LEN);
    }

    /// An endpoint of `MAX_GROUP_ENDPOINT_LEN` bytes is read and one a byte longer is refused by
    /// that name, by either rule; a text no reading takes is no group. Turned red by a bound held to
    /// a part of the text, or not held at all.
    #[test]
    fn an_endpoint_past_the_bound_is_refused_by_it() {
        let head = "udp/239.1.2.3:7447#x=";
        let fill = |len: usize| {
            let mut text = String::from(head);
            while text.len() < len {
                text.push('e');
            }
            text
        };
        for rule in [PairRule::ZENOH, PairRule::PICO] {
            let read = |len| parse_group_locator(&fill(len), rule);
            assert!(read(MAX_GROUP_ENDPOINT_LEN).is_ok(), "{rule:?}");
            assert_eq!(
                read(MAX_GROUP_ENDPOINT_LEN + 1),
                Err(GroupLocatorError::TooLong),
                "{rule:?}"
            );
        }
        assert_eq!(
            zenoh(&"x".repeat(MAX_GROUP_ENDPOINT_LEN + 1)),
            Err(GroupLocatorError::NotAGroup)
        );
    }

    /// The fields are sized for the longest endpoint the bound lets in: an interface name and a
    /// list of the shortest extra groups that fill it are read whole.
    #[test]
    fn the_longest_interface_and_join_list_the_bound_lets_in_fit() {
        let mut endpoint = String::from("udp/[ff00::]:0#iface=");
        while endpoint.len() < MAX_GROUP_ENDPOINT_LEN {
            endpoint.push('e');
        }
        assert_eq!(
            udp(&endpoint).iface().map(str::len),
            Some(MAX_GROUP_ENDPOINT_LEN - "udp/[ff00::]:0#iface=".len())
        );

        let mut endpoint = String::from("udp/[ff00::]:0#join=ff00::");
        while endpoint.len() + SHORTEST_JOIN <= MAX_GROUP_ENDPOINT_LEN {
            endpoint.push_str("|ff00::");
        }
        assert_eq!(udp(&endpoint).joins().len(), GROUP_JOIN_CAPACITY);
    }

    /// The groups joined beside the group are the list the first `join` pair's value is, cut at
    /// each `|`, as zenoh's link reads them
    /// (`commons/zenoh-protocol/src/core/parameters.rs` @
    /// `iter(s).find(|(key, _)| *key == k).map(|(_, value)| value)`, and @
    /// `Some(v) => v.split(VALUE_SEPARATOR),`) and as pico's link cuts the one value its parser
    /// keeps (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
    /// `for (char *ip = strsep(&joins_cursor, "|"); ip != NULL; ip = strsep(&joins_cursor, "|")) {`).
    /// An empty piece is refused: zenoh parses it as no address (@
    /// `g.parse().map_err(|e| zerror!("{}: {}", mcast_addr, e))?;`). Turned red by a list read
    /// from every `join` pair, by a value not cut at `|`, or by an empty piece passed over.
    #[test]
    fn the_joined_groups_are_the_first_join_values_list() {
        let four = IpAddr::V4(Ipv4Addr::new(239, 1, 2, 4));
        let both = [four, IpAddr::V4(Ipv4Addr::new(239, 1, 2, 5))];
        let cases: [(&str, Result<&[IpAddr], GroupLocatorError>); 8] = [
            ("", Ok(&[])),
            ("#join=239.1.2.4|239.1.2.5", Ok(&both)),
            ("#join=239.1.2.4;join=239.1.2.5", Ok(&both[..1])),
            ("#join=239.1.2.4|239.1.2.5;join=10.0.0.1", Ok(&both)),
            ("#join=", Err(GroupLocatorError::BadValue(JOIN_KEY))),
            (
                "#join=239.1.2.4|",
                Err(GroupLocatorError::BadValue(JOIN_KEY)),
            ),
            (
                "#join=|239.1.2.4",
                Err(GroupLocatorError::BadValue(JOIN_KEY)),
            ),
            (
                "#join=239.1.2.4||239.1.2.5",
                Err(GroupLocatorError::BadValue(JOIN_KEY)),
            ),
        ];
        for (tail, expected) in cases {
            let endpoint = alloc::format!("udp/239.1.2.3:7447{tail}");
            let read = zenoh(&endpoint);
            assert_eq!(
                read.as_ref()
                    .map(|group| group.udp().map_or(&[][..], UdpGroup::joins)),
                expected.as_ref().copied(),
                "{endpoint}"
            );
        }
    }

    /// To listen on, a `udp/` endpoint naming an interface in its config span is a group whatever
    /// its address, one naming none is a group with no interface at a group's address and unicast
    /// otherwise; to dial, one is unicast whatever it names. Another scheme opens no `udp/` link.
    /// Turned red by a dialled endpoint naming an interface read as a group, and by an interface
    /// read off the metadata span.
    #[test]
    fn a_udp_endpoint_opens_the_link_its_side_and_its_text_select() {
        use OpenSide::{Connect, Listen};
        use UdpLink::{Group, Unicast, UnpinnedGroup};
        let cases: [(&str, OpenSide, Option<UdpLink>); 19] = [
            ("udp/224.0.0.224:7447#iface=lo", Listen, Some(Group)),
            ("udp/127.0.0.1:7447#iface=lo", Listen, Some(Group)),
            ("udp/[ff02::1]:7447#tout=5;iface=lo", Listen, Some(Group)),
            ("udp/224.0.0.224:7447", Listen, Some(UnpinnedGroup)),
            ("udp/[ff02::1]:7447", Listen, Some(UnpinnedGroup)),
            ("udp/224.0.0.224:7447?iface=lo", Listen, Some(UnpinnedGroup)),
            ("udp/127.0.0.1:7447", Listen, Some(Unicast)),
            ("udp/224.0.0.224:7447#iface=lo", Connect, Some(Unicast)),
            ("udp/127.0.0.1:7447#iface=lo", Connect, Some(Unicast)),
            ("udp/[ff02::1]:7447#tout=5;iface=lo", Connect, Some(Unicast)),
            ("udp/224.0.0.224:7447", Connect, Some(Unicast)),
            ("udp/224.0.0.224:7447?iface=lo", Connect, Some(Unicast)),
            ("tcp/224.0.0.224:7447#iface=lo", Listen, None),
            ("tcp/224.0.0.224:7447#iface=lo", Connect, None),
            ("udp#iface=lo", Listen, None),
            // A key the link does not know is passed over to the interface after it, and a word
            // with no `=` refused, which the unicast reading then refuses.
            ("udp/224.0.0.224:7447#ttl=1;iface=lo", Listen, Some(Group)),
            ("udp/127.0.0.1:7447#n=x;iface=lo", Listen, Some(Group)),
            ("udp/127.0.0.1:7447#;iface=lo", Listen, Some(Group)),
            ("udp/224.0.0.224:7447#iface=lo;bad", Listen, Some(Unicast)),
        ];
        for (endpoint, side, link) in cases {
            assert_eq!(
                udp_link(endpoint, side, PairRule::PICO),
                link,
                "{endpoint} {side:?}"
            );
        }
        // As zenoh's rule does.
        assert_eq!(
            udp_link("udp/224.0.0.224:7447#n=1;iface=lo", Listen, PairRule::ZENOH),
            Some(Group)
        );
    }
}
