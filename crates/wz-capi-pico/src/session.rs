// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `z_open` / `z_close`, the session ownership family, and the `zp_*_task`
//! shims — plus the async-drive bridge that makes a wz `Session` behave like a
//! self-driving pico session.
//!
//! ## The drive bridge
//!
//! wz has no `Session::open` and no self-driving session: a subscriber
//! callback fires only while a drive loop actively pumps the link, dispatching
//! each `IterationEvent` into the observer the subscriber registered on. pico's
//! `z_open`, by contrast, returns and the read/lease work runs in the
//! background (`~/zenoh-pico/src/api/api.c:882-942` starts the background
//! executor inside `z_open`).
//!
//! This crate bridges that by owning one OS thread per session, running a
//! multi-thread tokio runtime that `block_on`s the whole session lifecycle.
//! `block_on` does not require the driven future to be `Send`, which the accept
//! loop's per-face drive futures are not; the runtime is multi-thread so the
//! socket writer tasks and the drive loop make progress while the C thread is
//! between calls.
//!
//! ## The two roles, and what `z_open` blocks on
//!
//! The config's `connect` / `listen` keys pick the role, and each mirrors what
//! real pico does:
//!
//! - **`connect` (dial, client)** — pico performs a synchronous outbound
//!   InitSyn/InitAck/OpenSyn/OpenAck handshake and returns success, or an error
//!   if the peer is unreachable (`src/transport/unicast/transport.c:280-287`).
//!   So `z_open` here blocks until Established and lands exactly one peer
//!   (`DIAL_FACE_ID`) in the registry.
//! - **`listen` (accept, peer)** — pico forces PEER mode, does a non-blocking
//!   `bind()` + `listen()`, spawns an async accept task, and **returns
//!   immediately with zero peers and no error** (`src/net/session.c:87-118`,
//!   `src/transport/manager.c:98-130`); the LISTEN branch runs no handshake at
//!   all (`transport.c:294-311`). So `z_open` here returns as soon as the bind
//!   succeeds, and peers are accepted in the background.
//!
//! Round 1 blocked the `listen` role until its first peer connected, which was
//! both a divergence and an uncancellable hang (no `SessionState` existed yet,
//! so `z_close` could not interrupt it). R2 removes it: the bind is the whole
//! of `z_open(listen)`, and the accept loop races a cancellable shutdown.

use core::ffi::c_void;
use core::hint::cold_path;

use wz_session_core::session_zid::SessionZid;

use crate::abi::{z_moved_config_t, z_owned_config_t};
use crate::config::{
    ConfigState, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY,
    Z_CONFIG_SESSION_ZID_KEY,
};
use crate::config_policy::OpenPolicy;
#[cfg(test)]
use crate::config_policy::PolicyStatements;
use crate::endpoint::Side;
use crate::ffi::guarded;
use crate::open_purpose::OpenOf;
use crate::option_defaults::{defaults, write_defaults, Defaults};
// The list of the groups the config's rows join, the one value of the open the heap holds here.
#[cfg(feature = "session-groups")]
use crate::prelude::*;
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
    Z_ERR_TRANSPORT_NOT_AVAILABLE, Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
#[cfg(not(feature = "multi-thread"))]
use crate::result::{
    Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES, Z_ERR_TRANSPORT_RX_FAILED, Z_NO_DATA_PROCESSED,
};
use wz_capi_coop::open_source::RowText;
use wz_capi_coop::CoopConfig;
#[cfg(not(feature = "multi-thread"))]
use wz_capi_coop::ReadTook;
use wz_capi_port::BatchStep;
#[cfg(feature = "multi-thread")]
use wz_capi_port::ReadTaskStartRefused;
#[cfg(any(
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "transport-link-quic"
))]
use wz_platform::tls_material::SessionTls;
use wz_session_core::endpoint::read_endpoint;
#[cfg(all(feature = "os-host", feature = "multicast-transport"))]
use wz_session_core::group_locator::{parse_group_locator, LEAST_STATED_RECEIVE_BYTES};
use wz_session_core::group_locator::{udp_link_of, OpenSide, PairRule, UdpLink};
use wz_session_core::limits::SessionLimits;
use wz_session_core::placed::{place_within, ValuePlace, ValueWritten};
#[cfg(all(feature = "os-host", feature = "multicast-transport"))]
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::policy::{
    AggregateFilterMatch, HandshakeCookie, Original, SessionPolicy, SnResolution,
    TxExpiryKeepsSession,
};
use wz_session_core::session_init_params::{KeepAliveConf, LinkRxConf, TxQueueConf};
use wz_session_core::WhatAmI;

/// Open-debt item 913 — whether a `listen` endpoint names a multicast group: a `udp/`
/// locator whose metadata names an interface (`#iface=`). That is when pico's listen link
/// for it is the multicast one (`vendor/zenoh-pico/src/link/multicast/udp.c` @
/// `z_result_t _z_endpoint_udp_multicast_valid(`); pico's listen has no unicast UDP link
/// (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_listen_link(`).
///
/// Open-debt item 911 — and, with `raweth-transport`, any `reth/` endpoint: pico's listen of one
/// opens its raweth transport, a multicast session over raw Ethernet
/// (`vendor/zenoh-pico/src/transport/raweth/link.c` @
/// `static z_result_t _z_f_link_listen_raweth(_z_link_t *self) { return _z_f_link_open_raweth(self); }`).
///
/// Read as bytes, through the locator grammar's byte readers: every separator and prefix is
/// ASCII, which no other character's UTF-8 encoding holds, so a byte search finds the places a
/// character search would, and the library carries no character searcher. The open asks it of its
/// listen locator as it reads the config ([`open_config`]); this is the question of a
/// caller with a text alone: a group a row joins, a locator of a document's lists, and a
/// connect locator where the session joins a group it connects to ([`group_opened`]).
// Out of line: each question inlined carried the reading of the config span of its own.
#[cfg(any(
    test,
    feature = "session-groups",
    feature = "connect-joins-group",
    feature = "config-document"
))]
#[inline(never)]
pub(crate) fn is_group_endpoint(endpoint: &str) -> bool {
    listened_link(endpoint) == Some(UdpLink::Group)
}

/// The link pico's listen opens for `endpoint`, where it is a `udp/` one or a group's: a group that
/// names its interface, a `reth/` one among them where the build has the raweth transport, a group
/// that names none, or a unicast endpoint; `None` for a locator of any other scheme.
// Out of line: it reads the endpoint and its config span into values of its own, which the open that
// asks ([`open_config`]) would hold room for under every step after.
#[inline(never)]
pub(crate) fn listened_link(endpoint: &str) -> Option<UdpLink> {
    #[cfg(all(feature = "raweth-transport", target_os = "linux"))]
    if endpoint.starts_with("reth/") {
        return Some(UdpLink::Group);
    }
    #[cfg(not(all(feature = "raweth-transport", target_os = "linux")))]
    let _ = endpoint;
    // The session core's one reader of the link a `udp/` endpoint opens reads it.
    udp_link_of(
        &read_endpoint(endpoint),
        OpenSide::Listen,
        PairRule::OF_THE_BUILD,
    )
}

/// Whether an open of this build may join a group that names no interface: the build listens
/// (`peer`) and allows the policy value that takes one.
///
/// zenoh-pico's listen has no link for such a `udp/` locator. Its multicast link takes a group only
/// with `#iface=` (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `if (iface == NULL) {`) and its
/// listen has no unicast UDP link, so the listen's last arm answers
/// `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` (`vendor/zenoh-pico/src/link/link.c` @
/// `z_result_t _z_listen_link(`). The policy `multicast-link-requires-iface` decides: on,
/// zenoh-pico's own value, the open refuses it ([`read_open`]); off, it is joined on one interface
/// of the host's choosing, as zenoh's link joins it ([`joins`]).
const JOINS_UNPINNED: bool = {
    use wz_session_core::policy::MulticastLinkRequiresIface as Requires;
    use wz_session_core::policy_binding::PolicyValue;
    cfg!(feature = "peer") && Requires::DOMAIN.contains_index(Requires::Off as usize)
};

/// Whether `link`, the link of the locator a config listens on ([`listened_link`]), is a group the
/// open joins: one that names its interface, or one that names none, which an open whose policy
/// requires one refused before it got here ([`JOINS_UNPINNED`]).
fn joins(link: Option<UdpLink>) -> bool {
    match link {
        Some(UdpLink::Group) => true,
        Some(UdpLink::UnpinnedGroup) => JOINS_UNPINNED,
        _ => false,
    }
}

/// The endpoints of an open, each read and judged once: what the open's TLS material, its choice of
/// its one transport and its dials are taken from, so none of them reads a text again. It refuses
/// nothing itself: [`judged_endpoints`] refuses the open for what it holds.
pub(crate) struct ReadEndpoints<'cfg> {
    /// The unicast addresses to listen on the reading takes, in the config's order: the rows the
    /// engine binds. A group the open joins is none of them.
    pub(crate) listens: ListenViews<'cfg>,
    /// The row in the listen list of each of `listens`, which names its entry's share.
    #[cfg(feature = "listen-set")]
    listen_rows: ListenRows,
    /// The connect locators the reading takes, as many as a session holds a row for
    /// (`OPEN_DIALS`), in the order they are dialled.
    pub(crate) dials: DialViews<'cfg>,
    /// The count of every one it takes, those past the region's rows among them, which
    /// [`judged_endpoints`] refuses the open for.
    dialled: wz_capi_coop::open_source::Counted,
    /// How long a read of the program's waits, by the connect locators the reading takes.
    #[cfg(not(feature = "multi-thread"))]
    read_wait: crate::endpoint::ReadWait,
    /// The code of the first endpoint the reading refuses, the addresses to listen on before the
    /// connect locators.
    refused: Option<ZResult>,
    /// Whether the config names an endpoint and every one it names is a `tcp/` one the reading takes,
    /// which the program's transport carries: no locator is then read again to be judged for it.
    #[cfg(feature = "app-transport")]
    all_tcp: bool,
}

impl<'cfg> ReadEndpoints<'cfg> {
    /// The endpoints of `open`, a listened port of 0 taken under `listen-port-zero` on
    /// (`port_zero`). A connect locator is judged as a dial, and beside a listener or a group the
    /// session listens on as a peer of its transport ([`Side::Peer`]). `group`, the one the session
    /// joins ([`group_opened`]), is read where it is joined and is no endpoint dialled.
    // The open reads them where it holds them ([`Self::fill`]): a second reading is the door's that
    // describes the open.
    #[cfg(feature = "device-requires")]
    pub(crate) fn of(open: &OpenConfig<'cfg>, group: Option<&str>, port_zero: bool) -> Self {
        let mut read = Self::unread();
        read.fill(open, group, port_zero);
        read
    }

    /// The endpoints of a config not read yet, which [`Self::fill`] reads where they lie.
    pub(crate) fn unread() -> Self {
        Self {
            listens: ListenViews::new_static(),
            #[cfg(feature = "listen-set")]
            listen_rows: ListenRows::new_static(),
            dials: DialViews::new_static(),
            dialled: Default::default(),
            #[cfg(not(feature = "multi-thread"))]
            read_wait: Default::default(),
            refused: None,
            #[cfg(feature = "app-transport")]
            all_tcp: false,
        }
    }

    /// Read the endpoints of `open` where the caller holds them ([`Self::unread`]), which nothing was
    /// read into yet: no frame of this reading holds the rows a second time.
    // Out of line: the open's reading and the door that describes the open ask it.
    #[inline(never)]
    pub(crate) fn fill(&mut self, open: &OpenConfig<'cfg>, group: Option<&str>, port_zero: bool) {
        #[cfg(feature = "listen-set")]
        let listens = open.listen_each();
        #[cfg(not(feature = "listen-set"))]
        let listens = open.listen.into_iter();
        // An address not read here, a group's or a client build's, is none known to be `tcp/`.
        #[cfg(feature = "app-transport")]
        let mut all_tcp = group.is_none() && (open.listen.is_none() || cfg!(feature = "peer"));
        for (at, endpoint) in listens.enumerate() {
            // A client build links no reading of a listener.
            if !cfg!(feature = "peer") {
                break;
            }
            // The first alone names the session's one transport.
            if at == 0 && open.joins_group() {
                continue;
            }
            match crate::endpoint::checked(endpoint, open.listen_side(port_zero)) {
                Ok(taken) => {
                    #[cfg(feature = "app-transport")]
                    {
                        all_tcp &= taken.tcp;
                    }
                    // An address past the build's rows has no view: `read_open` refuses the list.
                    let _ = self.listens.push(taken.row);
                    #[cfg(feature = "listen-set")]
                    let _ = self.listen_rows.push(at);
                }
                Err(code) => self.refuse(endpoint, code),
            }
        }
        let side = if open.listen.is_some() {
            Side::Peer
        } else {
            Side::Dial
        };
        for endpoint in open
            .connect
            .iter()
            .filter(|endpoint| group != Some(*endpoint))
        {
            match crate::endpoint::checked(endpoint, side) {
                Ok(taken) => {
                    #[cfg(feature = "app-transport")]
                    {
                        all_tcp &= taken.tcp;
                    }
                    // A dial past the region's rows has no view; the count holds it, to be refused.
                    let _ = self.dials.push(taken.row);
                    self.dialled = self.dialled.and([taken.row.written()]);
                    #[cfg(not(feature = "multi-thread"))]
                    self.read_wait.and(taken.timeout_ms);
                }
                Err(code) => self.refuse(endpoint, code),
            }
        }
        #[cfg(feature = "app-transport")]
        {
            self.all_tcp = all_tcp
                && self.refused.is_none()
                && (self.dialled.count != 0 || !self.listens.is_empty());
        }
    }

    /// Keep `code`, which the reading refuses `endpoint` with, where it is the first, and name the
    /// endpoint in the log.
    #[cold]
    fn refuse(&mut self, endpoint: &str, code: ZResult) {
        tell_refused(endpoint, code);
        self.refused = self.refused.or(Some(code));
    }

    /// Leave nothing to listen on or to dial: the group a client joins is the first of its
    /// alternatives, so no locator after it opens anything.
    fn open_nothing(&mut self) {
        self.listens = ListenViews::new_static();
        #[cfg(feature = "listen-set")]
        {
            self.listen_rows = ListenRows::new_static();
        }
        self.dials = DialViews::new_static();
        self.dialled = Default::default();
    }
}

/// Name in the log the endpoint `code` refuses the open for.
#[cold]
fn tell_refused(endpoint: &str, code: ZResult) {
    let shown = wz_session_core::endpoint::ShownEndpoint(endpoint);
    wz_session_core::diag_warn!("open: the endpoint {shown} is refused: {code}");
}

#[cfg(test)]
mod group_endpoint_tests {
    use super::is_group_endpoint;

    /// A group to listen on is a `udp/` locator whose config names an interface, an empty name too,
    /// wherever the pair stands, as zenoh-pico's multicast link asks for the key alone
    /// (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `if (iface == NULL) {`): a pair that only
    /// contains the name is none, as is one in the `?` span. Turned red by a reading that splits at a
    /// later `#`, finds the name inside another pair, ends at a key the link does not know, or asks
    /// more than the key.
    #[test]
    fn a_group_is_a_udp_locator_whose_config_names_an_interface() {
        assert!(is_group_endpoint("udp/224.0.0.224:7447#iface=lo"));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#ttl=1;iface=lo"));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#iface=lo;ttl=1"));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#n=x;iface=lo"));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#;iface=lo"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447#"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447#ttl=1;xiface=lo"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447#ttl=iface=lo"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447#ttl#iface=lo"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447#iface"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447?iface=lo"));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#iface="));
        assert!(is_group_endpoint("udp/127.0.0.1:7447#iface=lo"));
        assert!(is_group_endpoint(
            "udp/224.0.0.224:7447?rel=1#ttl=x;iface=lo"
        ));
        assert!(is_group_endpoint("udp/224.0.0.224:7447?rel=1#iface=lo"));
        assert!(!is_group_endpoint("tcp/127.0.0.1:7447#iface=lo"));
        assert!(!is_group_endpoint("udp#iface=lo"));
        assert!(!is_group_endpoint(""));
    }
}

/// The endpoint of the group a session joins by its config's keys, read once for every reader of an
/// open's locators: the listen locator when it names a group (`joined`, [`joins`]), as pico joins
/// a group only where it listens: its listen opens a link of `_z_listen_link`, the one reading of a
/// locator that has a multicast or raweth link (`vendor/zenoh-pico/src/link/link.c` @
/// `z_result_t _z_listen_link(`), and its connect, a client's or a peer's, opens one of
/// `_z_open_link`, which has neither (`vendor/zenoh-pico/src/link/link.c` @
/// `z_result_t _z_open_link(_z_link_t *zl, const _z_string_t *locator, const _z_config_t *session_cfg) {`),
/// so a group's locator to connect to is dialled as a unicast UDP endpoint, which no member answers.
///
/// Under `policy`'s `connect-joins-group`, which only a build with the capability of that name
/// allows, the first connect locator of a session that listens on nothing is its transport, and one
/// that names a group ([`is_group_endpoint`]) is joined, whichever role connects to it. A connect
/// locator beside a listen locator is a peer pico adds to the transport the listen locator opened
/// (`vendor/zenoh-pico/src/net/session.c` @ `// First, try to open the optional listen locator.`),
/// never a group of its own. What a session dials beside the group is judged by
/// [`judged_endpoints`].
// Out of line, as the questions it asks are: the open reads it at each step that tells a group from
// the endpoints dialled, and each reading inlined carried the walk of its own.
#[inline(never)]
pub(crate) fn group_opened<'a>(
    listen: Option<&'a str>,
    joined: bool,
    connect: crate::config::KeyValues<'a>,
    policy: &SessionPolicy,
) -> Option<&'a str> {
    if joined {
        return listen;
    }
    // A build without the capability links no reading of a group off the connect locators.
    #[cfg(feature = "connect-joins-group")]
    if policy.connect_joins_group() && listen.is_none() {
        return connect.first().filter(|first| is_group_endpoint(first));
    }
    #[cfg(not(feature = "connect-joins-group"))]
    let _ = (connect, policy);
    None
}

/// The batch size a unicast session of this ABI advertises in its InitSyn, on either engine:
/// pico's `BATCH_UNICAST_SIZE` as the open's snapshot `limits` holds it
/// (`PICO_UNICAST_BATCH_BYTES`), pico's CMake default unless the config states another up to the
/// build's bound.
pub(crate) const fn pico_unicast_batch(limits: &SessionLimits) -> u16 {
    pico_batch(limits.pico_unicast_batch_bytes())
}

/// The batch size pico's Join advertises on a group: its `BATCH_MULTICAST_SIZE` as the open's
/// snapshot `limits` holds it (`PICO_MULTICAST_BATCH_BYTES`), pico's CMake default unless the
/// config states another up to the build's capacity.
#[cfg(feature = "multicast-transport")]
const fn pico_multicast_batch(limits: &SessionLimits) -> u16 {
    pico_batch(limits.pico_multicast_batch_bytes())
}

/// A batch size of this ABI as the wire carries it, in two bytes. The domain of both batch limits
/// is `1..=65535`, so a snapshot holds no size the field cannot carry: a batch of 0 would size a
/// session that sends nothing, and one past `u16::MAX` does not fit the field.
const fn pico_batch(bytes: usize) -> u16 {
    if bytes > u16::MAX as usize {
        u16::MAX
    } else {
        bytes as u16
    }
}

/// What a session of this ABI rejoins from fragments, unicast and in a group, on either engine:
/// pico's `FRAG_MAX_SIZE` as the open's snapshot `limits` holds it (`PICO_FRAG_MAX_BYTES`; a
/// snapshot that states no bound leaves the reassembly slot the only one), whose rule is upstream's
/// `transport/link/rx/max_message_size` (a chain a fragment would take past it is dropped,
/// `vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `if ((_z_wbuf_len(dbuf) + msg->_payload.len) > Z_FRAG_MAX_SIZE) {`).
///
/// The read storage a stream link pools is upstream's default, which pools exactly one buffer:
/// pico reads each unicast transport into one buffer of its own
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `ztu->_common._zbuf = _z_zbuf_make(zbuf_size);`).
///
/// A link over TCP is as wide as pico's, the widest batch whatever the connection
/// ([`TcpLinkMtu::Widest`](wz_session_core::session_init_params::TcpLinkMtu::Widest)).
///
/// The handshake's region extensions, which zenoh-pico's transport does not have, are read only
/// under the `handshake-regions` policy of `policy`, the open's snapshot: off, the default, the
/// session passes them over and announces no bound, as pico does. Its peers' extension chains are
/// judged by the rules zenoh-pico's reader does not have only under the `ext-body-rules` policy:
/// off, the default, the session reads a chain as pico reads it.
fn pico_link_rx(policy: &SessionPolicy, limits: &SessionLimits) -> LinkRxConf {
    LinkRxConf {
        buffer_size: wz_session_core::session_init_params::RX_BUFFER_SIZE,
        max_message_size: limits.pico_frag_max_bytes().most().unwrap_or(usize::MAX),
        tcp_mtu: wz_session_core::session_init_params::TcpLinkMtu::Widest,
        handshake_regions: policy.handshake_regions(),
        chain_rules: wz_session_core::ext_admit::ChainRules::under(policy),
    }
}

/// The lease a session of this ABI advertises, unicast in its InitSyn and in a group's Join, on
/// either engine: pico's `Z_TRANSPORT_LEASE` as the open's snapshot `limits` holds it
/// (`PICO_LEASE_MS`).
fn pico_lease_ms(limits: &SessionLimits) -> u64 {
    limits.pico_lease_ms() as u64
}

/// How a session of this ABI under `policy` and `limits`, dialling as `whatami`, dials its
/// endpoints again once its established link was lost: the wait between the rounds of dials and
/// their pace, or `None` for one that goes on without the node, as its reconnect policies state
/// (`Reconnect::of`). After-peer-lease waits the lease this ABI states. zenoh-pico has no
/// connect schedule to grow by, so immediate-backoff waits reconnect-interval-ms each round here.
fn pico_reconnect(
    policy: &SessionPolicy,
    limits: &SessionLimits,
    whatami: WhatAmI,
) -> Option<(core::num::NonZeroU64, wz_capi_coop::Reconnect)> {
    wz_capi_coop::Reconnect::of(
        policy,
        limits,
        whatami == WhatAmI::Client,
        || pico_lease_ms(limits),
        None,
    )
}

/// How often a session of this ABI sends a keepalive on an idle link, on either engine: pico's
/// `Z_TRANSPORT_LEASE_EXPIRE_FACTOR` as the open's snapshot `limits` holds it
/// (`PICO_KEEPALIVES_PER_LEASE`). The limit's domain starts at 1, so
/// no snapshot holds the factor of 0 that would divide by zero in pico's own task, and ends at
/// `u32::MAX`, so the factor always fits.
fn pico_keep_alive(limits: &SessionLimits) -> KeepAliveConf {
    KeepAliveConf::new(u32::try_from(limits.pico_keepalives_per_lease()).unwrap_or(u32::MAX))
}

/// How long one read step of the cooperative engine waits on its links, in milliseconds: pico's
/// `Z_CONFIG_SOCKET_TIMEOUT` as the open's snapshot `limits` holds it
/// (`PICO_SOCKET_TIMEOUT_MS`), whose domain ends at `u32::MAX`, what the wait holds.
fn pico_socket_timeout(limits: &SessionLimits) -> u32 {
    u32::try_from(limits.pico_socket_timeout_ms()).unwrap_or(u32::MAX)
}

/// How long one endpoint is given to complete the handshake: pico's `Z_TRANSPORT_CONNECT_TIMEOUT`
/// (`PICO_CONNECT_TIMEOUT_MS`), one deadline over both of its receives.
fn pico_open_timeout_ms(limits: &SessionLimits) -> u64 {
    limits.pico_connect_timeout_ms() as u64
}

/// How long the cooperative engine's session machine gives a handshake, as the open's snapshot
/// `limits` holds the bound: an inbound link's whole handshake is pico's
/// `Z_TRANSPORT_ACCEPT_TIMEOUT` (`PICO_ACCEPT_TIMEOUT_MS`), as the tokio engine's
/// `pico_accept` reads it. A dialled one's is the open's ([`pico_open_timeout_ms`]). The other
/// windows are the machine's own.
fn pico_session_timeouts(
    limits: &SessionLimits,
) -> wz_session_core::session_timeouts::SessionTimeouts {
    wz_session_core::session_timeouts::SessionTimeouts {
        accepting_inactivity_ms: limits.pico_accept_timeout_ms() as u64,
        ..wz_session_core::session_timeouts::SessionTimeouts::from_build()
    }
}

/// What pico's JOIN advertises on a group (`vendor/zenoh-pico/src/protocol/definitions/transport.c`
/// @ `_z_transport_message_t _z_t_msg_make_join(`): its `Z_TRANSPORT_LEASE`, beaconed every
/// `Z_JOIN_INTERVAL` (2500 ms), its `Z_SN_RESOLUTION` and `Z_REQ_RESOLUTION` (0x02 each), its
/// `Z_BATCH_MULTICAST_SIZE`, and no per-priority conduits. The lease and the batch size are build
/// switches of pico's (`vendor/zenoh-pico/cmake/feature_config.cmake` @
/// `set(BATCH_MULTICAST_SIZE 2048`, and `Z_TRANSPORT_LEASE` beside it), so they are
/// the numbers the open's snapshot `limits` holds for them (`PICO_LEASE_MS`,
/// `PICO_MULTICAST_BATCH_BYTES`), pico's own by default: pico refuses a
/// member whose Join states another batch size, so a session opens at the batch of a pico built
/// with its CMake defaults and a config states another, up to the build's capacity, for a group
/// whose members are built with one. The join interval and the two resolutions are
/// fixed in pico's config template, not switches; the open's `sn-resolution` policy
/// ([`wz_session_core::policy::SnResolution`]) states another width of the sequence number for a
/// group whose members are built with one, as pico refuses a Join that states another than its own.
#[cfg(feature = "multicast-transport")]
fn pico_group(
    sn_resolution: SnResolution,
    limits: &SessionLimits,
) -> wz_capi_port::group::GroupProfile {
    wz_capi_port::group::GroupProfile {
        lease_ms: pico_lease_ms(limits),
        join_interval_ms: 2_500,
        // pico has no cap on a group's members: its list grows while its allocator gives.
        max_sessions: None,
        seq_num_res: sn_resolution,
        req_id_res: 0x02,
        batch_size: pico_multicast_batch(limits),
        is_qos: false,
        compression: false,
    }
}

/// `keyed`, the group the keys name if any, with `rows` after it, each a join of the session's
/// `profile` and `declarations` with what its row states over them: the member cap, the batch
/// its Join advertises and its sockets' loopback, in the slot of its place among the session's
/// groups (`crate::session_groups::slot_of`). No list, and nothing of the heap, where the config
/// names no row: the open then reads `keyed` where it lies. `Z_ERR_SYSTEM_OUT_OF_MEMORY` when the
/// heap has no room for the list.
#[cfg(feature = "session-groups")]
pub(crate) fn session_group_joins<'a>(
    keyed: Option<wz_capi_port::group::GroupJoin<&'a str>>,
    rows: &'a [crate::session_groups::SessionGroup],
    profile: wz_capi_port::group::GroupProfile,
    declarations: wz_capi_port::group::GroupDeclarations,
) -> Result<Vec<wz_capi_port::group::GroupJoin<&'a str>>, ZResult> {
    let mut joins = Vec::new();
    if rows.is_empty() {
        return Ok(joins);
    }
    joins
        .try_reserve_exact(rows.len().saturating_add(1))
        .map_err(|_| crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    joins.extend(keyed);
    for (at, row) in rows.iter().enumerate() {
        joins.push(wz_capi_port::group::GroupJoin {
            endpoint: row.endpoint.as_str(),
            profile: wz_capi_port::group::GroupProfile {
                max_sessions: row.options.members.map(usize::from),
                batch_size: row.options.batch_bytes.unwrap_or(profile.batch_size),
                ..profile
            },
            is_shm: false,
            declarations,
            slot: crate::session_groups::slot_of(keyed.is_some(), at),
            loopback: row.options.loopback,
        });
    }
    Ok(joins)
}

/// What a session tells a group it joins of its own declarations, and what it asks of the group:
/// its entities, as zenoh-pico's default build declares them over whatever transport it holds
/// (MEASURED off the group's wire: `decl_subscriber(1, ..)`); and under the session's
/// `multicast-declarations` policy its keyexprs and write filters as well, as zenoh-pico built
/// with `Z_FEATURE_MULTICAST_DECLARATIONS` does (MEASURED: `decl_kexpr(1, demo/mc/zp)`,
/// `Interest(3, .., 1:)`). Both engines' opens read it. A build without the capability holds
/// the policy off.
#[cfg(feature = "multicast-transport")]
const fn group_declarations(policy: &SessionPolicy) -> wz_capi_port::group::GroupDeclarations {
    #[cfg(feature = "multicast-declarations")]
    if policy.multicast_declarations() {
        return wz_capi_port::group::GroupDeclarations::Mapped;
    }
    #[cfg(not(feature = "multicast-declarations"))]
    let _ = policy;
    wz_capi_port::group::GroupDeclarations::Entities
}

/// The policies and the session limits a session [`z_open`] opens from a config runs under, of which
/// `policies` is what the config's doors stated (`ConfigState::policies`), without what its
/// limits key states over them ([`resolve_limits`]).
#[cfg(test)]
pub(crate) fn resolve_snapshots(policies: &PolicyStatements) -> (SessionPolicy, SessionLimits) {
    let mut limits = opening_limits();
    policies.write_limits(&mut limits);
    (*policies.policy().get(), limits)
}

/// The upstream implementation this ABI stands in for: a session it opens starts from that
/// implementation's own behaviour where the build and the config state nothing
/// ([`SessionPolicy::of_original`]), so a plain build runs as zenoh-pico does.
pub(crate) const STANDS_IN_FOR: Original = Original::ZenohPico;

/// The policies a session of this ABI opens under before its config states any: zenoh-pico's own
/// where the build states none, as no document reaches a build. The base a config's doors compose
/// over (`crate::config_policy`) and the policy every region the build lays out when it is
/// compiled is laid out under (`preset_shapes`), read in this one place so that a session whose
/// config states no policy is of its region's shape.
pub(crate) const fn opening_policy() -> SessionPolicy {
    SessionPolicy::of_original(STANDS_IN_FOR)
}

/// [`opening_policy`] where the image holds it: what an open whose config states no policy reads,
/// so no frame of the open holds a copy.
pub(crate) static OPENING_POLICY: SessionPolicy = opening_policy();

/// [`opening_policy`] with `connect-joins-group` on, which a build with the capability allows:
/// the policy a test opens under where a group it connects to is joined.
#[cfg(all(test, feature = "connect-joins-group"))]
pub(crate) fn joining_policy() -> SessionPolicy {
    let mut policy = opening_policy();
    policy
        .select_connect_joins_group(wz_session_core::policy::ConnectJoinsGroup::On)
        .expect("a build with the capability allows the policy on");
    policy
}

// A session that states nothing opens at zenoh-pico's own value of each policy zenoh-pico gives
// one, in every build of this ABI and so in one that keeps only its defaults (the session core's
// `original-zenoh-pico`, which this crate names on its dependency), unless the build's environment
// states the policy or the value's allowance. Asserted in the library, not in a test: a test
// build's dev-dependency on `policy-selection` widens every domain and would hide a narrow one.
const _: () = assert!(
    TxExpiryKeepsSession::STATED
        || TxExpiryKeepsSession::own_allowance_stated(STANDS_IN_FOR)
        || opening_policy().tx_expiry_keeps_session(),
    "a session of the pico ABI opens at zenoh-pico's own tx-expiry-keeps-session, `on`"
);
// zenoh-pico's own value here is a defect: cell `z_open 0 scene-foreign-cookie`.
const _: () = assert!(
    HandshakeCookie::STATED
        || HandshakeCookie::own_allowance_stated(STANDS_IN_FOR)
        || matches!(opening_policy().handshake_cookie(), HandshakeCookie::Drawn),
    "a session of the pico ABI compares the cookie it drew for the link, `drawn`"
);
const _: () = assert!(
    AggregateFilterMatch::STATED
        || AggregateFilterMatch::own_allowance_stated(STANDS_IN_FOR)
        || matches!(
            opening_policy().aggregate_filter_match(),
            AggregateFilterMatch::Equals
        ),
    "a session of the pico ABI opens at zenoh-pico's own aggregate-filter-match, `equals`"
);
const _: () = assert!(
    wz_session_core::policy::RetractionNaming::STATED
        || wz_session_core::policy::RetractionNaming::own_allowance_stated(STANDS_IN_FOR)
        || matches!(
            opening_policy().retraction_naming(),
            wz_session_core::policy::RetractionNaming::Declared
        ),
    "a session of the pico ABI opens at zenoh-pico's own retraction-naming, `declared`"
);
const _: () = assert!(
    wz_session_core::policy::EntityKeyDeclaration::STATED
        || wz_session_core::policy::EntityKeyDeclaration::own_allowance_stated(STANDS_IN_FOR)
        || matches!(
            opening_policy().entity_key_declaration(),
            wz_session_core::policy::EntityKeyDeclaration::ZenohPico
        ),
    "a session of the pico ABI opens at zenoh-pico's own entity-key-declaration, `zenoh-pico`"
);

/// The limits `z_open` opens `cfg` under, written over
/// `stated`, which an open hands as [`Stated::OPENING`]: those its doors state and over them the
/// counts its [`ZEXT_CONFIG_LIMITS_KEY`] states, which a build with `config-limits` reads, the
/// held values an open is judged against the process pools by among them;
/// `Z_ERR_CONFIG_INVALID_VALUE` when the build refuses any of those counts, and then what was
/// written is no resolution, which the caller drops.
///
/// Read by the open's reading ([`read_open`]), which holds it inline. The limits are written in
/// place where the caller holds them, not returned and moved through each layer.
///
/// [`Stated::OPENING`]: crate::config_limits::Stated::OPENING
/// [`ZEXT_CONFIG_LIMITS_KEY`]: crate::config_limits::ZEXT_CONFIG_LIMITS_KEY
pub(crate) fn resolve_limits(
    cfg: &ConfigState,
    stated: crate::config_limits::StatedAt<'_>,
) -> Result<(), ZResult> {
    cfg.policies.write_limits(stated.limits);
    #[cfg(feature = "config-limits")]
    crate::config_limits::state_over(
        cfg.get(crate::config_limits::ZEXT_CONFIG_LIMITS_KEY),
        stated,
    )?;
    Ok(())
}

/// The limits a session of this ABI opens under before its config states any: the build's own
/// values (`SessionLimits::BUILD`), the bound its Kconfig states and the most it reserves memory
/// for. Each table holds what that value admits, as zenoh-pico grows its lists until its heap has
/// no room, so an unmodified zenoh-pico program that declares a second subscriber, or more keys
/// than zenoh-pico's examples, runs as it is, and one past the bound is refused as zenoh-pico's
/// allocation fails. What zenoh-pico itself bounds, such as the ten peers of
/// `Z_LISTEN_MAX_CONNECTION_NB`, is that bound (`[limit.pico_preset]` of deploy/wz-config.toml). A
/// build that needs fewer, an MCU's, states fewer in its Kconfig. A config only lowers them
/// (`crate::config_limits`).
/// A parameter with an opening is the one a session opens under the build's value, its capacity
/// (the group batch, `PICO_MULTICAST_BATCH_BYTES`): its build value is that opening.
/// The process pools are sized by the same (`crate::process_pool`).
///
/// The bound is what a table holds, not what the open writes: a table opens empty over the rows the
/// open reserved for it, and a row is first written as an entity takes it.
pub(crate) const fn opening_limits() -> SessionLimits {
    SessionLimits::BUILD
}

#[cfg(test)]
mod opening_limits_tests {
    use super::opening_limits;
    use wz_session_core::limits::SessionLimits;

    /// A session whose config states nothing opens every table at the build's value, so an
    /// unmodified zenoh-pico program that declares a second subscriber, or more keys than
    /// zenoh-pico's examples, runs as it is. Turned red by an opening below the build's value,
    /// such as the counts zenoh-pico's example programs declare (one subscriber, two keys), or a
    /// preset table the build's Kconfig does not state.
    #[test]
    fn a_session_that_states_nothing_opens_at_the_builds_values() {
        assert_eq!(opening_limits(), SessionLimits::BUILD);
    }
}

/// What the doors of a config state of its session's policies and limits, with where each value came
/// from, which no door of this ABI reports: what the tests read the doors and the open against.
#[cfg(test)]
pub(crate) fn resolve_policy(
    policies: &PolicyStatements,
) -> Result<wz_session_core::policy_document::Resolved, ZResult> {
    policies.compose()
}

/// The wire this ABI's sessions write where zenoh and zenoh-pico write an act apart: zenoh-pico's,
/// which no configuration moves.
const PICO_WIRE_DIALECT: wz_session_core::wire_dialect::WireDialect =
    wz_session_core::wire_dialect::WireDialect::Pico;

/// pico's transmit model and the width of the sequence numbers its handshake advertises, under
/// `policy` and `limits`, the two snapshots of the open: what both engines' opens are given.
fn pico_link_policy(policy: &SessionPolicy, limits: &SessionLimits) -> (TxQueueConf, SnResolution) {
    (
        TxQueueConf::pico_of_snapshot(policy, limits),
        policy.sn_resolution(),
    )
}

/// The waits of a congested queue a config's document states, in microseconds, each none where it
/// states none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatedWaits {
    /// `transport/link/tx/queue/congestion_control/drop/wait_before_drop`.
    pub(crate) before_drop_us: Option<u64>,
    /// `transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments`.
    pub(crate) drop_fragments_us: Option<u64>,
    /// `transport/link/tx/queue/congestion_control/block/wait_before_close`.
    pub(crate) before_close_us: Option<u64>,
}

/// The window of `tx-no-progress-deadline` a session under `policy` and `limits` states, apart from
/// the one its build has: none where the policy is off, or where both are the build's.
fn stated_window_us(policy: &SessionPolicy, limits: &SessionLimits) -> Option<u64> {
    let window_us = limits.tx_no_progress_window_us();
    let built = opening_policy().tx_no_progress_deadline()
        && window_us == opening_limits().tx_no_progress_window_us();
    (policy.tx_no_progress_deadline() && !built).then_some(window_us as u64)
}

impl StatedWaits {
    /// The waits stated here, and those of `held` for each that is not: a document over the one the
    /// config was handed before it.
    #[cfg(feature = "config-document")]
    pub(crate) fn else_held(self, held: Self) -> Self {
        Self {
            before_drop_us: self.before_drop_us.or(held.before_drop_us),
            drop_fragments_us: self.drop_fragments_us.or(held.drop_fragments_us),
            before_close_us: self.before_close_us.or(held.before_close_us),
        }
    }

    /// `queue`, that of a session under `limits`, with each wait the document states in the place of
    /// its own, the wait before a drop that of `limits` where it states none: the document is before
    /// the profile, whose limits `limits` holds, and that before the build, and a link that states
    /// its own (`send_ms`) before all. A `wait_before_close` of the document is in the place of the
    /// window the build has too, and beside the one the session states (`stated_window_us`), the
    /// shorter ending the wait.
    fn over(
        self,
        queue: TxQueueConf,
        limits: &SessionLimits,
        stated_window_us: Option<u64>,
    ) -> TxQueueConf {
        TxQueueConf {
            wait_before_drop_us: self
                .before_drop_us
                .unwrap_or(limits.wait_before_drop_us() as u64),
            max_wait_before_drop_fragments_us: self
                .drop_fragments_us
                .unwrap_or(queue.max_wait_before_drop_fragments_us),
            wait_before_close_us: self.before_close_us.unwrap_or(queue.wait_before_close_us),
            no_progress_us: match self.before_close_us {
                None => queue.no_progress_us,
                Some(_) => stated_window_us,
            },
            ..queue
        }
    }
}

// --- ABI structs (session owned = pico rc `{ void* _val; void* _cnt }`) ----

/// Owned session (pico `z_owned_session_t`, 16 B rc). `_val` carries the place of our
/// `PicoSessionHandle`: on the tokio engine an object of its own, on the cooperative engine a
/// place in the session's arena (`crate::session_place`); `_cnt` is unused.
#[repr(C)]
pub struct z_owned_session_t {
    pub(crate) _val: *mut c_void,
    pub(crate) _cnt: *mut c_void,
}

/// Loaned session (pico `z_loaned_session_t`), same 16 B layout.
#[repr(C)]
pub struct z_loaned_session_t {
    pub(crate) _val: *mut c_void,
    pub(crate) _cnt: *mut c_void,
}

/// Moved session (pico `z_moved_session_t`).
#[repr(C)]
pub struct z_moved_session_t {
    pub(crate) _this: z_owned_session_t,
}

impl z_owned_session_t {
    #[inline]
    fn null_value() -> Self {
        Self {
            _val: core::ptr::null_mut(),
            _cnt: core::ptr::null_mut(),
        }
    }
}

pub(crate) type HeldDrive = wz_capi_coop::CoopDrive<PicoLinks, SessionClockOf, Callbacks>;

/// The callbacks a session's rows hold of the program: this ABI's own set on the cooperative
/// engine (`crate::callbacks`), the one set that engine is built with in this library, and the
/// port's on the tokio engine, whose engine is the port's object.
pub(crate) type Callbacks = crate::callbacks::PicoCallbacks;

/// A subscriber's callback as a row of the session holds it.
pub(crate) type Sample = <Callbacks as wz_session_core::callbacks::AbiCallbacks>::Sample;

/// A liveliness subscriber's callback as a row of the session holds it.
#[cfg(feature = "liveliness")]
pub(crate) type Liveliness = <Callbacks as wz_session_core::callbacks::AbiCallbacks>::Liveliness;

/// A matching listener's callback as a row of the session holds it.
pub(crate) type Matching = <Callbacks as wz_session_core::callbacks::AbiCallbacks>::Matching;

/// A queryable's callback as a row of the session holds it.
#[cfg(feature = "queryable")]
pub(crate) type Queryable = <Callbacks as wz_session_core::callbacks::AbiCallbacks>::Queryable;

/// A get's callback as a row of the session holds it.
#[cfg(feature = "query")]
pub(crate) type Reply = <Callbacks as wz_session_core::callbacks::AbiCallbacks>::Reply;

/// A declaration listener's callback as a row of the session holds it.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
pub(crate) type DeclWatch = <Callbacks as wz_session_core::callbacks::AbiCallbacks>::DeclWatch;

/// The callback of the program's an entity's row keeps, by the entity's kind.
pub(crate) type RowCallback = wz_capi_coop::BuiltCallback<Callbacks>;

/// An order of an entity of the session's engine whose row keeps a callback.
pub(crate) type Order = wz_session_core::session_tables::ListenerAsk<RowCallback>;

/// What the session's one declaration is asked of an entity past its key.
pub(crate) type RowAsk<'k, 's> =
    wz_session_core::session_tables::own_key::RowAsk<'k, 's, RowCallback>;

/// The clock a cooperative session runs on: the program's time base where its open hands one,
/// else the host's, as the one opener makes it (`wz_capi_coop::session_time`).
pub(crate) type SessionClockOf = wz_capi_coop::session_time::SessionClock<crate::coop_host::Clock>;

/// The host's links, over a secure channel where the build has one.
#[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
type SecuredLinks = <crate::coop_host::Links as wz_capi_coop::ComposedLinks>::WithTls<
    wz_capi_coop::tls::HostTls<crate::coop_host::TcpDial, SessionClockOf>,
>;
#[cfg(not(any(feature = "tls-mbedtls", feature = "transport-link-tls")))]
type SecuredLinks = crate::coop_host::Links;

/// The joiner of the groups a cooperative session joins on the host: its UDP groups, and its
/// `reth/` groups beside them where the build has the raweth transport (`raweth-transport`).
#[cfg(all(feature = "multicast-transport", not(feature = "raweth-transport")))]
type HostGroupJoiner = wz_capi_coop::host_group::HostGroups<crate::coop_host::Multicast>;
#[cfg(feature = "raweth-transport")]
type HostGroupJoiner =
    crate::coop_host::WithRaweth<wz_capi_coop::host_group::HostGroups<crate::coop_host::Multicast>>;

/// The links a cooperative session opens over the host's sockets, as [`session_links`] composes
/// them: the host's, over a secure channel and joining groups where the build does either.
#[cfg(feature = "multicast-transport")]
type SocketLinks = <SecuredLinks as wz_capi_coop::ComposedLinks>::WithGroups<HostGroupJoiner>;
#[cfg(not(feature = "multicast-transport"))]
type SocketLinks = SecuredLinks;

/// [`SocketLinks`] as the session reads them: the one type every link of the build is, the
/// host's sockets' and those the stacks wrapping them add ([`NetLinks`], [`TtyLinks`],
/// [`HostLinks`]) as its stream variant (a `ws/`, `serial/` or `unixpipe/` link), with no
/// table between a read and its link ([`session_links`]).
type ReadSocketLinks =
    <<SocketLinks as wz_capi_coop::ComposedLinks>::Closed as wz_capi_coop::ComposedLinks>::PlacedIn<
        BuildPlace,
    >;

/// The place every link of the build holds its socket in ([`wz_capi_coop::OneOf`]): the host's
/// sockets' and the streams the stacks wrapping them place ([`WrappedPlace`]), and with
/// `app-transport` the program's transport's beside them, so a stream link and a datagram link
/// are each one body whichever stack opened it.
#[cfg(feature = "app-transport")]
type BuildPlace = wz_capi_coop::OneOf<WrappedPlace, wz_capi_coop::app_link::AppSockets>;
#[cfg(not(feature = "app-transport"))]
type BuildPlace = WrappedPlace;

/// The place of the host's sockets ([`SocketLinks`]), and of the line a `serial/` link holds
/// beside them where the build has serial links. A `ws/` link runs over the host's own TCP
/// stream, which that place holds already.
#[cfg(feature = "transport-link-serial")]
type TtyPlace = wz_capi_coop::OneOf<
    GroupsPlace,
    wz_capi_coop::host_serial::OneLine<crate::coop_host::SerialStream>,
>;
#[cfg(not(feature = "transport-link-serial"))]
type TtyPlace = GroupsPlace;

/// The place of the host's sockets, and of the raw packet socket a `reth/` group sends by beside
/// them where the build joins such groups (`coop_host::with_raweth`).
#[cfg(all(feature = "raweth-transport", not(windows)))]
type GroupsPlace = wz_capi_coop::OneOf<
    <SocketLinks as wz_capi_coop::ComposedLinks>::Place,
    wz_capi_coop::OneDatagram<crate::coop_host::RawethSocket>,
>;
#[cfg(not(all(feature = "raweth-transport", not(windows))))]
type GroupsPlace = <SocketLinks as wz_capi_coop::ComposedLinks>::Place;

/// [`TtyPlace`], and the two FIFOs a `unixpipe/` link holds beside it where the build opens
/// them ([`PipeLinks`]).
#[cfg(all(feature = "transport-link-unixpipe", unix))]
type PipePlace =
    wz_capi_coop::OneOf<TtyPlace, wz_capi_coop::OneStream<crate::coop_host::PipeStream>>;
#[cfg(not(all(feature = "transport-link-unixpipe", unix)))]
type PipePlace = TtyPlace;

/// [`PipePlace`], and the connection a `quic/` link holds beside it where the build has QUIC
/// links ([`HostLinks`]).
#[cfg(feature = "transport-link-quic")]
type QuicPlace =
    wz_capi_coop::OneOf<PipePlace, wz_capi_coop::OneStream<crate::coop_host::QuicStream>>;
#[cfg(not(feature = "transport-link-quic"))]
type QuicPlace = PipePlace;

/// [`QuicPlace`], and the sockets a `dtls/` link holds beside it where the build has DTLS links
/// ([`SealedLinks`]): every socket the stacks wrapping the host's sockets place.
#[cfg(feature = "link-dtls")]
type WrappedPlace = wz_capi_coop::OneOf<QuicPlace, crate::coop_host::DtlsSockets<SessionClockOf>>;
#[cfg(not(feature = "link-dtls"))]
type WrappedPlace = QuicPlace;

/// The links a cooperative session opens over the host's sockets as it reads them, and its
/// `dtls/` links beside them where the build has DTLS links (`link-dtls`): datagram links of
/// the host's stack, placed and listened over by it.
#[cfg(feature = "link-dtls")]
type SealedLinks = crate::coop_host::WithDtls<ReadSocketLinks, SessionClockOf>;
#[cfg(not(feature = "link-dtls"))]
type SealedLinks = ReadSocketLinks;

/// The links a cooperative session opens over the host's network: its sockets', and WebSocket
/// links over its TCP beside them where the build has them (`transport-link-ws`).
#[cfg(feature = "transport-link-ws")]
type NetLinks = crate::coop_host::WithWs<SealedLinks>;
#[cfg(not(feature = "transport-link-ws"))]
type NetLinks = SealedLinks;

/// The links a cooperative session opens over the host's network and lines: its network's, and
/// its ttys' beside them where the build has serial links (`transport-link-serial`).
#[cfg(feature = "transport-link-serial")]
type TtyLinks = crate::coop_host::WithSerial<NetLinks>;
#[cfg(not(feature = "transport-link-serial"))]
type TtyLinks = NetLinks;

/// The links a cooperative session opens over the host's sockets, ttys and FIFOs: its sockets'
/// and ttys', and its named FIFOs' beside them where the build has unixpipe links
/// (`transport-link-unixpipe`) on a host that opens them (`coop_host::WithUnixpipe`). On a host
/// with no named FIFO (Windows) the feature is inert, so the fallback is negated with the feature
/// AND its hosts together.
#[cfg(all(feature = "transport-link-unixpipe", unix))]
type PipeLinks = crate::coop_host::WithUnixpipe<TtyLinks>;
#[cfg(not(all(feature = "transport-link-unixpipe", unix)))]
type PipeLinks = TtyLinks;

/// The links a cooperative session opens over the host: [`PipeLinks`], and its QUIC connections
/// over its UDP sockets beside them where the build has QUIC links (`transport-link-quic`,
/// `coop_host::WithQuic`).
#[cfg(feature = "transport-link-quic")]
pub(crate) type HostLinks = crate::coop_host::WithQuic<PipeLinks>;
#[cfg(not(feature = "transport-link-quic"))]
pub(crate) type HostLinks = PipeLinks;

/// The links a cooperative session opens over: the host's, or with `app-transport` whichever of
/// the host's and the program's transport the config chose. One type either way, so the engine
/// over them is built once and reached as its own type, with no table of its functions.
/// The program's transport as a cooperative session's links: counted as the engine's sessions
/// count a link's parts, and each held by one owner, its session's sink, as the engine's form holds
/// a link, and as the host's links beside them are.
#[cfg(feature = "app-transport")]
pub(crate) type AppLinks = wz_capi_coop::app_link::AppLinks<
    wz_capi_coop::LinkCount,
    BuildPlace,
    crate::coop_host::SessionSource,
>;

#[cfg(feature = "app-transport")]
pub(crate) type PicoLinks = wz_capi_coop::either_links::EitherLinks<HostLinks, AppLinks>;
#[cfg(not(feature = "app-transport"))]
pub(crate) type PicoLinks = HostLinks;

/// What a C session handle points at: the engine's session, behind the port, and what this ABI
/// keeps per session itself (`docs/capi-pico-on-coop-engine.md`, decision D7). Laid out as declared
/// (`repr(C)`): every call of the program's reads the drive, which lies in one line with the word
/// that says whether the handle stands (`SessionPlace`).
#[repr(C)]
pub(crate) struct PicoSessionHandle {
    /// The session as the engine runs it, made by the engine (`into_drive`).
    pub(crate) drive: HeldDrive,
    /// The drive thread of a session the application drives (`zext_config_set_drive`); `None` for
    /// one the library drives. After `drive`, so the session is closed before the transport's
    /// binding goes.
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    pub(crate) drive_thread: Option<crate::drive_mode::DriveThread>,
    /// The session's role, clock, connectivity listeners and admin space.
    pub(crate) ext: crate::session_ext::PicoSessionExt,
    /// Whether the start of a prepared session starts the library's read task, as its open would
    /// have (`zext_session_start`): written by the open before the session is handed out.
    #[cfg(all(feature = "open-declared", feature = "multi-thread"))]
    start_task_at_start: core::sync::atomic::AtomicBool,
}

impl PicoSessionHandle {
    /// The code a call that steps the session answers with where it finds the session closed: what
    /// `z_open` would have answered, where the open returned before the links
    /// (`link-activation` `at-first-run`) and they did not come up; `closed` for any other close.
    #[cfg(any(
        feature = "session-step",
        feature = "send-wait",
        not(feature = "multi-thread")
    ))]
    #[cold]
    pub(crate) fn closed_code(&self, closed: ZResult) -> ZResult {
        self.drive
            .opening_failed()
            .map_or(closed, |refused| coop_open_refusal(&refused))
    }

    /// Make the handle of the session `drive` runs where it lies, at `at`, the handle written
    /// field by field so no part of it is a value on the open's stack: its pico-side state made
    /// there first from `ext` (`PicoSessionExt::make_in`), and then the drive moved in. A
    /// door that declares on it borrows the drive's engine and the role from here
    /// (`crate::write_filter::PicoSession::of`), so the handle holds the engine once. Nothing of it
    /// is refused: its place and all its state keeps were taken with the session's memory.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it.
    unsafe fn make_in(
        at: core::ptr::NonNull<Self>,
        drive: HeldDrive,
        ext: crate::session_ext::ExtParts<'_>,
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))] drive_thread: Option<
            crate::drive_mode::DriveThread,
        >,
        #[cfg(all(feature = "open-declared", feature = "multi-thread"))] start_task_at_start: bool,
    ) {
        // Every field named, so a field added to the handle and not written here does not compile.
        let _every_field = |handle: &Self| {
            let Self {
                drive: _,
                ext: _,
                #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                    drive_thread: _,
                #[cfg(all(feature = "open-declared", feature = "multi-thread"))]
                    start_task_at_start: _,
            } = handle;
        };
        let at = at.as_ptr();
        // SAFETY: the caller's: the state is made at its field's pointer, then each other field is
        // written once through a pointer to it.
        unsafe {
            crate::session_ext::PicoSessionExt::make_in(
                core::ptr::NonNull::new_unchecked(core::ptr::addr_of_mut!((*at).ext)),
                ext,
            );
            core::ptr::addr_of_mut!((*at).drive).write(drive);
            #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
            core::ptr::addr_of_mut!((*at).drive_thread).write(drive_thread);
            #[cfg(all(feature = "open-declared", feature = "multi-thread"))]
            core::ptr::addr_of_mut!((*at).start_task_at_start)
                .write(core::sync::atomic::AtomicBool::new(start_task_at_start));
        }
    }
}

/// Read the [`PicoSessionHandle`] behind a loaned session, or `None` if the pointer or its
/// handle slot is null.
///
/// # Safety
/// `zs` must be null, or a valid `z_loaned_session_t` whose `_val` slot is a live
/// `PicoSessionHandle` handle (what [`z_open`] installs).
pub(crate) unsafe fn session_handle<'a>(
    zs: *const z_loaned_session_t,
) -> Option<&'a PicoSessionHandle> {
    if zs.is_null() {
        return None;
    }
    let val = (*zs)._val;
    if val.is_null() {
        return None;
    }
    held_at(val)
}

/// The session a door is handed, or the code the door refuses it with: `Z_ERR_NULL` for a null
/// pointer and `Z_EINVAL` for a value that holds no session.
///
/// # Safety
/// As [`session_handle`].
pub(crate) unsafe fn session_of<'a>(
    zs: *const z_loaned_session_t,
) -> Result<&'a PicoSessionHandle, ZResult> {
    // SAFETY: the caller's.
    unsafe { session_handle(zs) }.ok_or_else(|| crate::abi::vacant_code(zs, Z_EINVAL))
}

/// What a door that declares an entity does with a session that is closed.
#[derive(Clone, Copy)]
pub(crate) enum OnClosed {
    /// Refused with `_Z_ERR_SESSION_CLOSED` before the key is read.
    Refuse,
    /// Read as an open session: the declaration meets the close and answers there what zenoh-pico's
    /// declaration of the kind answers (the write filter of a publisher on a key the session
    /// declared refuses it with `Z_ERR_GENERIC`).
    Declare,
}

/// What a declaration tells its session's links first, which decides what zenoh-pico's client
/// answers it once its link is lost and its transport cleared
/// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_transport_clear(&zs->_tp);`): every
/// send then fails (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `ret = _Z_ERR_TRANSPORT_NOT_AVAILABLE;`), and the first send the declaration makes is the one
/// whose failure it answers. A key the session declared whole is sent no more
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `_z_declared_keyexpr_is_fully_optimized(keyexpr, _Z_RC_IN_VAL(zs))`); any other key is
/// declared first, and its declaration's failure answered as it is
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _z_send_declare(zn, &n_msg);`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// A key declaration (`z_declare_keyexpr`): nothing more is sent for a key declared whole.
    Key,
    /// A publisher or a querier, whose write filter's Interest is sent next, its failure answered
    /// as the generic error (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_Z_ERROR_RETURN(_Z_ERR_GENERIC);`).
    Filter,
    /// A subscriber, a queryable or a token, whose own declaration is sent next and its failure
    /// answered as it is (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `z_result_t res = _z_send_declare(_Z_RC_IN_VAL(zn), &n_msg);`).
    Declaration,
    /// A liveliness subscriber, whose Interest is sent next, its failure answered as the failed
    /// send (`vendor/zenoh-pico/src/net/liveliness.c` @ `res = _Z_ERR_TRANSPORT_TX_FAILED;`).
    Interest,
}

impl Told {
    /// What an entity of the `keyed` kind tells first.
    pub(crate) const fn of_keyed(keyed: crate::door::KeyedKind) -> Self {
        match keyed {
            crate::door::KeyedKind::LivelinessSubscriber => Self::Interest,
            crate::door::KeyedKind::Publisher | crate::door::KeyedKind::Querier => Self::Filter,
            _ => Self::Declaration,
        }
    }

    /// The code the declaration of this kind on the key `declared` keeps (`None` for a view)
    /// answers where nothing can be sent on the session of `engine`: `None` for a send it does not
    /// make.
    pub(crate) fn unsent(
        self,
        declared: Option<&crate::keyexpr::DeclaredKeyexpr>,
        engine: &Engine,
    ) -> Option<ZResult> {
        let whole = declared.is_some_and(|declared| declared.declared_whole_on(engine));
        let code = match (self, whole) {
            (Self::Key, true) => return None,
            (Self::Filter, true) => Z_ERR_GENERIC,
            (Self::Interest, true) => Z_ERR_TRANSPORT_TX_FAILED,
            _ => Z_ERR_TRANSPORT_NOT_AVAILABLE,
        };
        #[cfg(feature = "call-cause")]
        {
            use crate::call_cause::{because, Why};
            // The link of a session that has not read its end yet lies there still, and says it.
            engine.note_refusing_links();
            if let Some(ended) = wz_session_core::write_failure::take() {
                because(code, Why::of_links(ended));
            }
        }
        Some(code)
    }
}

/// The session and the key a door that declares an entity reads before it takes the entity's
/// place, in that order: the session as [`session_of`] reads it, a closed one refused as
/// `on_closed` says, then the key as [`crate::keyexpr::key_of`] reads it, then a declaration the
/// session cannot tell its links
/// (`wz_capi_coop::Session::declaration_unlinked`) refused as `told` says, `None` where the
/// session asks it under the declaration's own take (`KeyStated::needs_link`); and, in a build
/// whose closed key set names an entity's set (`entity-link-table`), the set the entity is
/// declared on: `entity` holds its kind (`None` for one the key set declares no row of) and the
/// set its door stated, which a door that stated none finds replaced by the set its own row names
/// ([`crate::link_table::LinkSets::entity_set`]). One body out of line every such door calls
/// once, so the reads, their order and their codes are not copied into each door, and an entity's
/// set is read by this one way whatever door declares it.
///
/// # Safety
/// As [`session_of`] and [`crate::keyexpr::key_of`].
#[inline(never)]
pub(crate) unsafe fn declaration_prologue<'a, 'k>(
    zs: *const z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    on_closed: OnClosed,
    told: Option<Told>,
    #[cfg(feature = "entity-link-table")] entity: (
        Option<wz_session_core::key_gate::EntityKind>,
        &mut wz_session_core::link_restriction::LinkRestriction,
    ),
) -> Result<(&'a PicoSessionHandle, &'k str), ZResult> {
    let handle = session_of(zs)?;
    match shut_code(engine_held(handle)) {
        // The engine's refusal of a closed session answers such a door.
        Some(Z_ERR_SESSION_CLOSED) if matches!(on_closed, OnClosed::Declare) => {}
        Some(code) => {
            cold_path();
            return Err(code);
        }
        None => {}
    }
    let key = crate::keyexpr::key_of(keyexpr)?;
    if let Some(told) = told {
        let engine: &Engine = engine_held(handle);
        if engine.declaration_unlinked() {
            if let Some(code) = told.unsent(crate::keyexpr::declared_of(keyexpr), engine) {
                return Err(code);
            }
        }
    }
    #[cfg(feature = "entity-link-table")]
    {
        let (kind, set) = entity;
        *set = handle
            .ext
            .link_sets
            .entity_set(*set, || engine_held(handle).named_link_set(kind?, key));
    }
    Ok((handle, key))
}

/// The code a door answers where its session on `engine` takes nothing of the calling thread's
/// ([`wz_capi_coop::Shut`]): `Z_ERR_SESSION_CLOSED` for a closed one, and
/// `Z_ERR_TRANSPORT_TX_FAILED` on a thread inside a call the session's own transport makes into the
/// program. `None` where the session takes what it is asked.
#[inline(always)]
pub(crate) fn shut_code(engine: &Engine) -> Option<ZResult> {
    Some(match engine.shut()? {
        wz_capi_coop::Shut::Closed => Z_ERR_SESSION_CLOSED,
        wz_capi_coop::Shut::InCall => refused_in_call(),
    })
}

/// `Z_ERR_TRANSPORT_TX_FAILED`, the answer of a door on a thread inside a call the session's own
/// transport makes into the program, told as the state the session is in.
#[cfg(feature = "call-cause")]
#[cold]
#[inline(never)]
pub(crate) fn refused_in_call() -> ZResult {
    crate::call_cause::because(
        Z_ERR_TRANSPORT_TX_FAILED,
        crate::call_cause::Why::of(wz_session_core::link::LinkCauseKind::WrongState),
    )
}

/// `Z_ERR_TRANSPORT_TX_FAILED`, the answer of a door on a thread inside a call the session's own
/// transport makes into the program.
#[cfg(not(feature = "call-cause"))]
#[inline(always)]
pub(crate) const fn refused_in_call() -> ZResult {
    Z_ERR_TRANSPORT_TX_FAILED
}

/// `Z_ERR_TRANSPORT_TX_FAILED`, the answer of a flush whose link did not write what it was handed:
/// told as that link ended, or as one with no room where it stands.
#[cfg(feature = "call-cause")]
#[cold]
#[inline(never)]
fn unwritten(engine: &Engine) -> ZResult {
    use crate::call_cause::{because, Why};
    engine.note_refusing_links();
    let room = Why::of(wz_session_core::link::LinkCauseKind::SendRoom);
    let why = wz_session_core::write_failure::take().map_or(room, Why::of_links);
    because(Z_ERR_TRANSPORT_TX_FAILED, why)
}

/// `Z_ERR_TRANSPORT_TX_FAILED`, the answer of a flush whose link did not write what it was handed.
#[cfg(not(feature = "call-cause"))]
#[inline(always)]
const fn unwritten(_engine: &Engine) -> ZResult {
    Z_ERR_TRANSPORT_TX_FAILED
}

/// `code`, what the undeclaration of an entity or a key on `engine` answers. One whose retraction
/// went on no link is told why: as [`refused_in_call`] where the thread is inside such a call, which
/// leaves the row to the session's next step, else as its links ended.
#[inline(always)]
pub(crate) fn undeclared(engine: &Engine, code: ZResult) -> ZResult {
    #[cfg(feature = "call-cause")]
    if code == Z_ERR_TRANSPORT_TX_FAILED {
        core::hint::cold_path();
        if engine.is_in_program_call() {
            return refused_in_call();
        }
        engine.note_refusing_links();
    }
    #[cfg(not(feature = "call-cause"))]
    let _ = engine;
    code
}

/// `code`, what the engine's refusal of a door reads as, or `Z_ERR_TRANSPORT_TX_FAILED` where the
/// engine refused the door as closed because its thread is inside a call of the session's own
/// transport ([`shut_code`]).
// Each door that asks it is a feature's, which a small client leaves off.
#[allow(dead_code)]
#[inline(always)]
pub(crate) fn shut_or(engine: &Engine, code: ZResult) -> ZResult {
    if engine.is_in_program_call() && code == Z_ERR_SESSION_CLOSED {
        refused_in_call()
    } else {
        code
    }
}

/// The place a session's handle lies in: a span of the session's arena, lent while the engine
/// stands. A closure the session answers for after the handle is let go of (a get's, a background
/// entity's) holds the engine itself (`wz_capi_coop::EngineHold::into_let_go`), as zenoh-pico's
/// callbacks in flight hold the session's count, so nothing stays in the place but the handle.
pub(crate) type SessionPlace = crate::session_place::HeldPlace<PicoSessionHandle>;

const _: () = assert!(
    SessionPlace::LAYOUT.align() <= wz_session_core::bounded::ARENA_ALIGN,
    "the handle's place starts where a span of the arena does"
);

/// The handle at `val`, while its place still holds it: a copy of the owned session kept past
/// `z_session_drop`, while the place stands, finds it vacant.
///
/// # Safety
/// `val` is the `_val` of an owned session [`z_open`] made, whose memory still stands.
unsafe fn held_at<'a>(val: *mut c_void) -> Option<&'a PicoSessionHandle> {
    SessionPlace::held(val as *const SessionPlace)
}

/// Let go of the handle at `val`, which closes its session. The place is vacant to every reader
/// from before, and goes back with the engine's last holder, which may be the handle's own. A
/// place already vacant (a copy dropped twice while the place stands) lets go of nothing.
///
/// # Safety
/// `val` is the `_val` of an owned session [`z_open`] made, given up by its owner, and the
/// session's memory still stands.
unsafe fn release_handle(val: *mut c_void) {
    let Some(handle) = held_at(val) else {
        return;
    };
    // The handle is dropped where it lies, in the engine's arena, so the engine is held past it.
    let engine = engine_held(handle).clone();
    let time = handle.ext.time;
    SessionPlace::let_go(val as *mut SessionPlace);
    let_go_at_close(&engine, time);
    drop(engine);
}

/// Let go of the closures of the program's that end with the session of `engine`, closed or about to
/// go: its connectivity listeners', which pico clears in `z_close` as a closed session delivers
/// nothing, and its history clock, as it stamps no sample more. Each `drop(context)` runs here, or in
/// the last call of its closure where one runs still. The clock is reached through `time`, as the
/// session's handle holds it, and not through the session's places: their lock may be in the hands of
/// a thread that is stopped, which the engine's close did not wait for.
// Out of line: the frame of a close, which lies under all the close sends, holds none of this.
#[cfg_attr(any(feature = "connectivity", feature = "advanced"), inline(never))]
#[cfg_attr(
    not(any(feature = "connectivity", feature = "advanced")),
    inline(always)
)]
fn let_go_at_close(
    #[allow(unused_variables)] engine: &EngineHold,
    #[allow(unused_variables)] time: crate::session_value::TimeHold,
) {
    #[cfg(feature = "connectivity")]
    EngineHold::as_ref(engine).close_face_watchers();
    #[cfg(feature = "advanced")]
    time.let_go_of_history_clock();
}

crate::abi::impl_type_facts!(
    z_owned_session_t,
    Some(release_handle as unsafe fn(*mut c_void))
);

/// The cooperative engine is reached as its own type, every call to it resolved when the build is
/// made: no table of its functions is made, so the operations the build never calls are not linked.
pub(crate) type Engine = wz_capi_coop::Session<PicoLinks, SessionClockOf, Callbacks>;

// What the engine asserts of its own types, read here so that a check of this crate reads it too
// (`wz_capi_coop::Session::BUILD_HOLDS`).
const _: () = Engine::BUILD_HOLDS;

/// The cooperative engine lies in its session's arena, counted there by its holders.
pub(crate) type EngineHold = wz_capi_coop::EngineHold<Engine>;

/// A holder of the engine that keeps it standing no longer than its session's other holders do:
/// what an entity's block holds of its session ([`crate::entity_handle::EntityHandle`]).
pub(crate) type EngineWeak = wz_capi_coop::EngineWeak<Engine>;

/// What lies in the session's own places reaches its engine by, counting nothing
/// (`wz_own::Under`): the engine's last holder retires each such child before the engine goes
/// (`wz_own::RetiresFirst`, `crate::session_places::PicoPlaces`'s orphans), so the place keeps
/// no cycle with the engine that would hold it for ever.
pub(crate) type EngineUnder = wz_own::Under<Engine>;

/// The reach a child of `engine`'s session's own places holds the engine by.
///
/// # Safety
/// What holds the reach, and every copy of it, lies in the session's own places and is retired by
/// the engine's last holder before the engine goes, or before it by its owner: invariant I12 of
/// docs/design/own-kernel.md.
#[cfg(any(
    feature = "advanced",
    all(test, feature = "peer", feature = "query", feature = "link-tcp")
))]
pub(crate) unsafe fn under(engine: &EngineHold) -> EngineUnder {
    // SAFETY: the caller's: the engine is live, read shared alone, and outlives the holders.
    unsafe { wz_own::Under::of(EngineHold::address(engine)) }
}

/// A write filter's row of the engine, lent under one hold of its session
/// (`wz_capi_coop::Session::change_write_filter`).
#[cfg(feature = "publisher-settings")]
pub(crate) type HeldFilter<'a> =
    wz_capi_coop::HeldWriteFilter<'a, PicoLinks, SessionClockOf, Callbacks>;

/// The cooperative engine is reached through its row of the process's table, which its session's
/// close vacates: a handle kept past the close reaches nothing. Only a queryable's query keeps one
/// there (`advanced` and `admin-space` bring `queryable`), and a link value its texts' unused
/// words (`link-accessors`).
#[cfg(any(feature = "queryable", feature = "link-accessors"))]
pub(crate) type EngineHandle = wz_capi_coop::EngineHandle<Engine>;

/// The engine behind a session handle as the session holds it, for the length of one call: a door
/// that only passes it on, or keeps it in an object that clones it, takes no count of its own, and
/// so has none to let go of on each of its ways out.
pub(crate) fn engine_held(handle: &PicoSessionHandle) -> &EngineHold {
    handle.drive.engine_hold()
}

/// The engine behind a session handle, for the length of one call: a put or a delete reaches the
/// engine without touching its reference count.
pub(crate) fn engine_ref(handle: &PicoSessionHandle) -> &Engine {
    handle.drive.engine_ref()
}

// --- z_open / z_close ------------------------------------------------------

/// Open a session, consuming the moved config (pico `z_open`). A `connect`
/// config blocks until Established; a `listen` config returns as soon as the
/// bind succeeds. A config naming neither looks up the first node that answers
/// its scouting and connects to its locators, as pico's `_z_open` does (see
/// `crate::scout::look_ask`); nobody answering, or a build without `scout`, is
/// `Z_ERR_SCOUT_NO_RESULTS`.
///
/// `options->auto_start_read_task` decides whether the session's read task runs
/// from the open, as pico starts its executor only if it is set (default true);
/// without it the session is connected or bound and reads nothing until
/// `zp_start_read_task`. Under `link-activation` `at-first-run` the open returns
/// before the session's links, which the first step made of it begins: the read
/// task's, or the program's. With `admin-space`, `options->auto_start_admin_space`
/// starts the admin space once the session is open, and a start that fails
/// drops the session and returns its error, as pico's `z_open` does
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (opts.auto_start_admin_space) {`).
/// The rest of the options have no effect here: the lease flag is never read by
/// pico either, and the thread attributes have nothing to apply to.
///
/// Without `multi-thread` the options carry no read-task flag, and the session reads
/// from the open: pico's single-threaded program advances its session with `zp_read`
/// and `zp_spin_once`, which a wz session does on its own runtime.
#[no_mangle]
pub unsafe extern "C" fn z_open(
    zs: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
) -> ZResult {
    // Every behaviour: pico's open names none of them.
    crate::config::ConfigState::state_every(config);
    open_stated(zs, config, options)
}

/// [`z_open`] of a config that already states what its open carries (`crate::carried`).
///
/// # Safety
/// As [`z_open`]'s.
pub(crate) unsafe fn open_stated(
    zs: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
) -> ZResult {
    guarded(|| {
        let _told = crate::ffi::HandsOn;
        match taken_config(zs, config) {
            Ok(cfg) => open_of(
                zs,
                OpenOf::Session(cfg),
                options,
                #[cfg(feature = "open-declared")]
                None,
            ),
            Err(code) => code,
        }
    })
}

/// What an open does with its session between the session's making and the opening of its links
/// (`zext_open`): the declarations each link's first replay then carries, and their
/// undoing when the open fails after them. The cooperative engine's alone: the tokio engine opens
/// no session held back (`docs/c-abi-engine-and-memory.md`, P5: its path of the C library goes).
#[cfg(feature = "open-declared")]
pub(crate) trait BeforeLinks {
    /// Declare into the session of `handle`, which is prepared and whose engine the open makes once
    /// this has answered. Anything but `Z_OK` ends the open, and what was declared before it stands
    /// for [`Self::undo`].
    ///
    /// # Safety
    /// The engine `handle` names is prepared and not made, and nothing else reaches the session.
    unsafe fn declare(&mut self, handle: &PicoSessionHandle) -> ZResult;

    /// Undo what [`Self::declare`] declared, the last first, before the open drops the session.
    ///
    /// # Safety
    /// The session [`Self::declare`] declared into is still live, its engine made.
    unsafe fn undo(&mut self);

    /// Whether the session's links and read task wait for the program's start
    /// (`zext_open`'s `ZEXT_OPEN_START_LATER`).
    fn starts_later(&self) -> bool;
}

/// The one call every door that opens a session makes: the session placed in `zs` in a frame of
/// its own ([`place_session`]), which reads the config `of` lends once and has returned, the
/// config's place given back, before the steps past the place (`open_placed`), which open its links.
/// What `before` declares is in the session by then, so each link's first replay carries it. A plan (`zs` null) ends at the session's memory, which gives none and refuses it.
///
/// The session is dialled over the sockets of the system the build runs on (`crate::coop_host`),
/// and with `peer` it listens on the endpoint of its `listen` key as well, opened on this thread
/// before the door returns. A listener is open once its port is bound, as pico's `z_open(listen)`
/// returns, and takes each inbound link as a face of the session (`wz-capi-coop`'s `listen`).
/// With `multicast-transport` a group (a `udp/` endpoint with an interface) is joined, on the
/// host's sockets or over the program's transport, beside what the config dials where the build
/// holds the two ([`GROUP_HOLDS_LINKS`]); a build without it refuses that endpoint. The session
/// advertises what zenoh-pico's client does: pico's batch size (`BATCH_UNICAST_SIZE`), pico's lease
/// (`Z_TRANSPORT_LEASE`) and pico's transmit model ([`TxQueueConf::pico_of_snapshot`]). A lost link
/// is dialled again, and the session declares again over it what it holds, as zenoh-pico's client
/// reopens by default (`Z_FEATURE_AUTO_RECONNECT`).
///
/// # Safety
/// As [`z_open`]'s for `zs` and `options`; the config `of` lends is live and unchanged for the
/// call.
unsafe fn open_of(
    zs: *mut z_owned_session_t,
    of: OpenOf,
    options: *const z_open_options_t,
    #[cfg(feature = "open-declared")] mut before: Option<&mut dyn BeforeLinks>,
) -> ZResult {
    match place_session(
        zs,
        of,
        options,
        #[cfg(feature = "open-declared")]
        &mut before,
    ) {
        Ok(opening) => open_placed(
            zs,
            opening,
            #[cfg(feature = "open-declared")]
            before,
        ),
        Err(code) => code,
    }
}

/// Run [`z_open`]'s path for the measure `of` states, as far as its session's memory, which gives
/// none and refuses it (`crate::open_measure`): the code it answered.
///
/// # Safety
/// The config `of` lends is live and unchanged for the call.
#[cfg(wz_open_measured)]
pub(crate) unsafe fn measure_open(of: OpenOf) -> ZResult {
    // An open refused its memory writes no session, so none is handed to write.
    open_of(
        core::ptr::null_mut(),
        of,
        core::ptr::null(),
        #[cfg(feature = "open-declared")]
        None,
    )
}

/// [`z_open`] with `before` run on the session before its engine is made, its links to wait for the
/// program's start where it says so ([`BeforeLinks::starts_later`]).
///
/// # Safety
/// As [`z_open`]'s.
#[cfg(feature = "open-declared")]
pub(crate) unsafe fn open_before_links(
    zs: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
    before: &mut dyn BeforeLinks,
) -> ZResult {
    match taken_config(zs, config) {
        Ok(cfg) => open_of(zs, OpenOf::Session(cfg), options, Some(before)),
        Err(code) => code,
    }
}

/// The config [`z_open`] is moved, taken out of the caller's place, or the code `z_open` answers
/// when it is handed none: `*zs` is written null before anything fallible, and a config handed is
/// consumed whatever the open does with it. A null `config` answers zenoh-pico's own refusal
/// (`vendor/zenoh-pico/src/api/api.c` @ `_Z_ERROR("A valid config is missing.");`), and one that
/// holds nothing `Z_EINVAL` (cell `z_open 2 gravestone`).
///
/// # Safety
/// As [`z_open`]'s: `zs` and `config` are each null or valid.
unsafe fn taken_config(
    zs: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
) -> Result<crate::object_slot::Placed<ConfigState>, ZResult> {
    if zs.is_null() {
        crate::z_config_drop(config);
        return Err(Z_ERR_NULL);
    }
    // Always-initialize the out-param (pico contract) before any fallible
    // work, so a caller reading `*zs` on an error path sees a null session.
    *zs = z_owned_session_t::null_value();
    if config.is_null() {
        return Err(Z_ERR_GENERIC);
    }
    // z_open consumes the config: take ownership and null the source so a
    // defensive later `z_config_drop` is a safe no-op. Its slot is given back when it drops.
    let taken = core::mem::replace(&mut (*config)._this, z_owned_config_t::null_value());
    crate::object_slot::Placed::from_raw(taken.handle as *mut ConfigState).ok_or(Z_EINVAL)
}

/// The code [`z_open`] refuses `cfg` with when its document asks for the program's transport
/// (`zext/transport` = `application`) and the config is handed none (`zext_config_set_transport`):
/// the open would otherwise open its links on the system's sockets, which the document refused.
/// `None` when the config may open.
#[cfg(feature = "app-transport")]
pub(crate) fn transport_refused(cfg: &ConfigState) -> Option<ZResult> {
    cfg.policies
        .document_transport()
        .and_then(|transport| transport.refusal(cfg.transport.is_some()))
        .map(|_| crate::result::Z_ERR_CONFIG_INVALID_VALUE)
}

/// Whether `locator` is one the program's transport `cfg` is handed is asked to carry: every one but
/// those a statement of the config moves to the system's sockets (`crate::link_settings`).
#[cfg(feature = "app-transport")]
fn rides_transport(cfg: &ConfigState, locator: &str) -> bool {
    #[cfg(feature = "link-settings")]
    return crate::link_settings::rides_program(cfg, locator);
    #[cfg(not(feature = "link-settings"))]
    {
        let _ = (cfg, locator);
        true
    }
}

/// Whether the link of `locator` is the program's: `cfg` is handed a transport, and the link rides
/// it.
#[cfg(any(feature = "multicast-transport", all(unix, feature = "link-udp")))]
fn is_programs(cfg: &ConfigState, locator: &str) -> bool {
    #[cfg(feature = "app-transport")]
    return cfg.transport.is_some() && rides_transport(cfg, locator);
    #[cfg(not(feature = "app-transport"))]
    {
        let _ = (cfg, locator);
        false
    }
}

/// The code `z_open` refuses the group `endpoint` with where its link is opened on the host's own
/// sockets, for what those sockets could not carry out: a receive buffer stated too small for a
/// burst of the group's members, and `loopback` off where the socket option is the receiver's
/// (Windows). `loopback` is the group's own, its row's or the session's. `None` where the open goes
/// on, and for a text that names no group, which the open's reading of it refuses. A group that
/// rides the program's transport is not asked: its sockets are the program's.
#[cfg(all(feature = "os-host", feature = "multicast-transport"))]
fn host_group_refused(endpoint: &str, loopback: MulticastLoopback) -> Option<ZResult> {
    let group = parse_group_locator(endpoint, PairRule::OF_THE_BUILD).ok()?;
    let udp = group.udp()?;
    let shown = wz_session_core::endpoint::ShownEndpoint(endpoint);
    if let Some(bytes) = udp.receive_stated_too_small() {
        wz_session_core::diag_warn!(
            "z_open: the endpoint {shown} is refused: its so_rcvbuf of {bytes} bytes is under \
             {LEAST_STATED_RECEIVE_BYTES}, the least that holds what a group's members send while \
             its reader comes late"
        );
        return Some(crate::result::Z_ERR_CONFIG_INVALID_VALUE);
    }
    #[cfg(all(windows, feature = "multicast-loopback"))]
    if loopback == MulticastLoopback::Off {
        wz_session_core::diag_warn!(
            "z_open: the endpoint {shown} is refused: multicast-loopback is off, and this system's \
             socket option is the receiver's, so it cannot keep what this node sends from the \
             members on its host"
        );
        return Some(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    let _ = loopback;
    None
}

/// Whether the address of `group`, the one the config's keys name to join, is one the stack that
/// carries it joins ([`crate::endpoint::group_judged`]), or the code the open is refused with. The
/// address of a group a row names is read by the row's door, which takes numbers alone
/// (`crate::session_groups::GroupRow::judged`).
#[cfg(feature = "multicast-transport")]
fn judged_group(cfg: &ConfigState, group: &str) -> Result<(), ZResult> {
    crate::endpoint::group_judged(group, is_programs(cfg, group))
        .inspect_err(|code| tell_refused(group, *code))
}

/// Why the open refuses a config whose zid is derived from an address it does not give, in the
/// words of the open's log and of the door that describes the open, each of which writes it after
/// its own opening.
pub(crate) const NO_OWNED_ADDRESS: &str = "its zid is derived from \
     the node's own address (zid-derivation = address-ports) and it states no zext/owned-address, \
     no listener and no zid";

/// Whether `cfg` asks for a zid derived from the node's address (`zid-derivation` =
/// `address-ports`) and gives the open no address at all: no zid stated (`zid_stated`), no
/// `zext/owned-address` and no listener. Judged here, before an engine is asked, so the program is
/// told what is missing by name rather than by the failed open each engine would answer; a
/// listener whose address names no node is still the engine's to refuse.
fn lacks_owned_address(
    cfg: &ConfigState,
    open: &OpenConfig<'_>,
    zid_stated: bool,
    policy: &SessionPolicy,
) -> bool {
    !zid_stated
        && policy.zid_derivation() == wz_session_core::policy::ZidDerivation::AddressPorts
        && cfg.policies.document_owned_address().is_none()
        && open.listen.is_none()
}

/// Whether `cfg`, read as `open`, names no link for the session to open: neither locator, and no
/// group row (`crate::session_groups`). pico's open then scouts for a node
/// (`vendor/zenoh-pico/src/net/session.c` @ `ret = _z_locators_by_scout(config, zid, &connect_locators);`).
pub(crate) fn names_no_link(cfg: &ConfigState, open: &OpenConfig<'_>) -> bool {
    #[cfg(feature = "session-groups")]
    let rows = crate::session_groups::states_groups(cfg);
    #[cfg(not(feature = "session-groups"))]
    let rows = {
        let _ = cfg;
        false
    };
    open.dials() == 0 && open.listen.is_none() && !rows
}

/// What [`read_open`] reads off a config: what `z_open` acts on once nothing in the config is
/// refused. The locators are the config's own texts, read where it holds them.
pub(crate) struct OpenReading<'r, 'cfg> {
    /// The locators and the role, as the open reads them ([`open_config`]).
    pub(crate) open: &'r OpenConfig<'cfg>,
    /// What the open listens on and dials, the locators as their rows hold them
    /// ([`judged_endpoints`]).
    pub(crate) endpoints: &'r mut ReadEndpoints<'cfg>,
    /// The locator of the group the session joins by its keys ([`group_opened`]).
    pub(crate) group: Option<&'cfg str>,
    /// How the open goes on past an endpoint it could not open ([`open_persistence`]).
    pub(crate) persistence: OpenPersistence,
    /// The id the session opens on ([`session_zid`]).
    zid: Option<SessionZid>,
    /// Whether the config names no link for the session to open ([`names_no_link`]), read once
    /// for every step of the open that asks it: the open scouts for a node, which a build without
    /// scouting refused, unless the config turns scouting off.
    pub(crate) scouts: bool,
    /// Whether a write that states no time carries the session's ([`SessionFlags::stamps`]).
    stamps: bool,
    /// The TLS material the config's keys and its `tls/` locators name, resolved to PEM bytes
    /// (`crate::tls_config::resolve_session_tls`).
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))]
    tls: SessionTls,
    /// The policies the session runs under, composed where every later step reads them
    /// (`crate::config_policy`).
    pub(crate) policy: OpenPolicy,
    /// What the config's tables state, or none where it states no table
    /// (`ConfigState::states_tables`).
    #[cfg(any(feature = "key-wire-forms", feature = "session-groups"))]
    tables: Option<TablesAtOpen>,
    /// How the session gossips, resolved for its role (`crate::gossip::policy_at_open`); `None`
    /// for one that does not.
    #[cfg(feature = "gossip")]
    gossip: Option<wz_router_core::gossip::GossipPolicy>,
}

/// What an open runs on, its config judged: all that the opening of a session, from its statement
/// ([`state_open`]) on, reads of what was stated for it. It is made once ([`JudgedOpen::of`]) and
/// nothing changes it after. No step of the opening is handed the config itself, so none can read a
/// setting apart from this or judge one again.
pub(crate) struct JudgedOpen<'t, 'cfg> {
    /// What the reading of the config answered.
    reading: &'t OpenReading<'t, 'cfg>,
    /// What the lookup of a session that names no locator asks; none for one that names one.
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    look: Option<crate::scout::ScoutConfig<'t>>,
    /// The node's own address, which heads a zid the session derives
    /// (`zid-derivation = address-ports`).
    owned_address: Option<[u8; 4]>,
    /// The waits of a congested queue, over the build's.
    waits: StatedWaits,
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    drive: crate::drive_mode::Drive,
    /// The program's transport, none where every link of the session is the system's.
    #[cfg(feature = "app-transport")]
    transport: Option<&'t wz_session_core::app_transport::TransportHold>,
    /// Which stacks the session's links ride.
    #[cfg(all(feature = "app-transport", feature = "link-settings"))]
    stacks: crate::link_settings::SessionStacks,
    #[cfg(feature = "time-base")]
    time_base: Option<&'t wz_node_time::time_base::TimeBaseHold>,
    #[cfg(feature = "entropy-source")]
    entropy: Option<&'t crate::entropy::EntropyHold>,
    /// The program's memory the session lies in.
    #[cfg(feature = "object-pool-region")]
    region: Option<crate::session_region::SessionRegion>,
    #[cfg(feature = "key-set-closed")]
    key_set: Option<&'t wz_session_core::key_catalogue::KeyCatalogue<'static>>,
    /// The sets of links the session numbers, taken by the open.
    #[cfg(feature = "entity-link-table")]
    link_sets: core::cell::Cell<crate::link_table::LinkSets>,
    #[cfg(feature = "peer-slots")]
    peer_slots: &'static [wz_session_core::link_restriction::PeerSlotRow],
    /// The behaviours the session is opened without (`crate::behaviours`).
    #[cfg(feature = "open-named")]
    unnamed: u32,
    /// What carries out the behaviours the open states (`crate::carried`).
    #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
    carried: crate::carried::Carried,
    /// The share of each listen address stated, whether the open kept it or not.
    #[cfg(feature = "listen-set")]
    listen_shares: &'t wz_session_core::listen_shares::ListenShares,
    #[cfg(feature = "link-settings")]
    link_settings: Option<&'t wz_session_core::link_settings::LinkStatements>,
    #[cfg(feature = "config-e2e")]
    e2e: Option<&'t crate::config_e2e::E2eStatement>,
    /// Where the keys of the session's TLS material are named, for the log of a channel that
    /// refuses it.
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))]
    material: crate::tls_config::MaterialKeys<'t>,
}

impl<'t, 'cfg> JudgedOpen<'t, 'cfg> {
    /// What the open of `cfg` runs on, whose `reading` admitted it, written at `place`, or the code of
    /// what is refused before anything is: a lookup asked by a number that is none, and a heap with
    /// no room for the sets of links.
    #[inline(always)]
    fn of<'a>(
        cfg: &'t ConfigState,
        reading: &'t OpenReading<'t, 'cfg>,
        place: ValuePlace<'a, Self>,
    ) -> Result<ValueWritten<'a, Self>, ZResult> {
        #[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
        let _ = reading.scouts;
        #[cfg(all(feature = "app-transport", feature = "link-settings"))]
        let stacks = crate::link_settings::session_stacks(cfg, reading.open, reading.group);
        #[cfg(feature = "app-transport")]
        let transport = cfg.transport.as_ref();
        // A session whose statements move its links to the system's sockets opens over those, the
        // transport it is handed left unused; one whose links ride both opens over both, each link
        // on the one its endpoint states (`crate::link_settings::SessionStacks`).
        #[cfg(all(feature = "app-transport", feature = "link-settings"))]
        let transport = transport.filter(|_| stacks != crate::link_settings::SessionStacks::System);
        // What may be refused, made first: the rest is written where it stays, over no copy of it.
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        let look = if reading.scouts {
            Some(crate::scout::look_stated(cfg)?)
        } else {
            None
        };
        #[cfg(feature = "entity-link-table")]
        let link_sets = crate::link_table::LinkSets::of_config(
            cfg,
            #[cfg(feature = "named-link-sets")]
            reading.group,
        )
        .ok_or(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        Ok(place.write(Self {
            reading,
            #[cfg(any(feature = "scout", feature = "scout-mcu"))]
            look,
            owned_address: cfg.policies.document_owned_address(),
            waits: cfg.policies.document_waits(),
            #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
            drive: cfg.drive,
            #[cfg(feature = "app-transport")]
            transport,
            #[cfg(all(feature = "app-transport", feature = "link-settings"))]
            stacks,
            #[cfg(feature = "time-base")]
            time_base: cfg.time_base.as_ref(),
            #[cfg(feature = "entropy-source")]
            entropy: cfg.entropy.as_ref(),
            #[cfg(feature = "object-pool-region")]
            region: cfg.region,
            #[cfg(feature = "key-set-closed")]
            key_set: cfg.key_set.as_ref(),
            #[cfg(feature = "entity-link-table")]
            link_sets: core::cell::Cell::new(link_sets),
            #[cfg(feature = "peer-slots")]
            peer_slots: cfg.peer_slots,
            #[cfg(feature = "open-named")]
            unnamed: cfg.unnamed,
            #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
            carried: cfg.carried,
            #[cfg(feature = "listen-set")]
            listen_shares: &cfg.listen_shares,
            #[cfg(feature = "link-settings")]
            link_settings: cfg.beside().map(|beside| &beside.link_settings),
            #[cfg(feature = "config-e2e")]
            e2e: cfg.policies.document_e2e(),
            #[cfg(any(
                feature = "tls-mbedtls",
                feature = "transport-link-tls",
                feature = "transport-link-quic"
            ))]
            material: crate::tls_config::MaterialKeys::of(cfg),
        }))
    }
}

/// The last of a config's judgement, once the process holds what the config asks held: what the
/// channel of the session's TLS material would leave unsaid, refused by its keys' names. A plan
/// keeps none of the material.
#[cfg(any(
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "transport-link-quic"
))]
#[inline(always)]
fn judge_material(
    cfg: &ConfigState,
    purpose: crate::open_purpose::OpenPurpose,
    reading: &mut OpenReading<'_, '_>,
) -> Result<(), ZResult> {
    if purpose.opens() {
        return crate::tls_config::judge_unsaid::<wz_capi_coop::tls::DefaultChannel>(
            cfg,
            reading.open,
            reading.endpoints,
            &mut reading.tls,
        );
    }
    // A plan makes its links' channel without the material the reading judged: made with it, the
    // channel starts the TLS library, which takes its memory for the process. Written over where
    // the reading's lies, which the write lets go of, so the open's frame holds one material.
    #[cfg(feature = "tls-mbedtls")]
    {
        reading.tls = SessionTls::default();
    }
    Ok(())
}

/// The config of an open judged, what it runs on written at `place`: its last judgement
/// ([`judge_material`]) and then what the opening reads of it ([`JudgedOpen::of`]). A frame of its
/// own where the values lie in the open's room, so the open's deepest step runs over neither what
/// was judged in nor a second [`JudgedOpen`].
#[cfg_attr(wz_open_ahead, inline(never))]
#[cfg_attr(not(wz_open_ahead), inline(always))]
fn judge<'a, 't, 'r: 't, 'cfg>(
    cfg: &'t ConfigState,
    purpose: crate::open_purpose::OpenPurpose,
    reading: &'t mut OpenReading<'r, 'cfg>,
    place: ValuePlace<'a, JudgedOpen<'t, 'cfg>>,
) -> Result<ValueWritten<'a, JudgedOpen<'t, 'cfg>>, ZResult> {
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))]
    judge_material(cfg, purpose, reading)?;
    #[cfg(not(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    )))]
    let _ = purpose;
    JudgedOpen::of(cfg, reading, place)
}

/// What the tables of a config state for its open, each admitted for the config's endpoints, its
/// policies and its limits.
#[cfg(any(feature = "key-wire-forms", feature = "session-groups"))]
pub(crate) struct TablesAtOpen {
    /// The key ids every node shares that the config states, admitted for the key-wire form. Taken
    /// by the open, which hands them to the engine.
    #[cfg(feature = "key-wire-forms")]
    key_ids: core::cell::Cell<wz_session_core::shared_key_ids::KeyIdsAtOpen>,
    /// The groups the session joins beyond the one its keys name, in the order of their slots
    /// (`crate::session_groups::admit_at_open`), which the reading admits last.
    #[cfg(feature = "session-groups")]
    groups: Vec<crate::session_groups::SessionGroup>,
}

/// The tables of `cfg`, but for the groups they join, admitted into `reading`, and what `cfg`
/// states of its links judged. Never inlined: the open of a config that states no table reads none
/// of this.
#[cfg(any(
    feature = "key-wire-forms",
    feature = "link-settings",
    feature = "session-groups"
))]
#[inline(never)]
fn admit_stated_tables(
    cfg: &ConfigState,
    reading: &mut OpenReading<'_, '_>,
    limits: &SessionLimits,
) -> Result<(), OpenRefused> {
    // Read by the tables, which a build may not have.
    let _ = (cfg, limits);
    #[cfg(any(feature = "key-wire-forms", feature = "session-groups"))]
    {
        reading.tables = Some(TablesAtOpen {
            #[cfg(feature = "key-wire-forms")]
            key_ids: core::cell::Cell::new(
                crate::key_ids::admit_at_open(cfg, reading.policy.get(), limits)
                    .map_err(OpenRefused::KeyIds)?,
            ),
            #[cfg(feature = "session-groups")]
            groups: Vec::new(),
        });
    }
    #[cfg(feature = "link-settings")]
    crate::link_settings::admit_at_open(cfg, reading.open).map_err(OpenRefused::LinkSettings)?;
    Ok(())
}

/// Judge the key-wire form of the session `cfg` opens, and admit the tables the config states, but
/// for the groups they join, into `reading`, which holds none where it states none.
#[inline(always)]
fn admit_tables(
    cfg: &ConfigState,
    reading: &mut OpenReading<'_, '_>,
    limits: &SessionLimits,
) -> Result<(), OpenRefused> {
    // Read by the tables, which a build may not have.
    let _ = limits;
    #[cfg(not(feature = "key-wire-forms"))]
    crate::key_ids::admit_at_open(cfg, reading.policy.get()).map_err(OpenRefused::KeyIds)?;
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    if cfg.states_tables() {
        return admit_stated_tables(cfg, reading, limits);
    }
    #[cfg(feature = "key-wire-forms")]
    crate::key_ids::admit_none(reading.policy.get()).map_err(OpenRefused::KeyIds)?;
    Ok(())
}

/// What the tables hand the open, each empty where the config states no table.
impl OpenReading<'_, '_> {
    /// The key ids, taken.
    #[cfg(feature = "key-wire-forms")]
    fn take_key_ids(&self) -> wz_session_core::shared_key_ids::KeyIdsAtOpen {
        match &self.tables {
            Some(tables) => tables.key_ids.take(),
            None => Default::default(),
        }
    }

    /// The groups the rows join.
    #[cfg(feature = "session-groups")]
    fn groups(&self) -> &[crate::session_groups::SessionGroup] {
        match &self.tables {
            Some(tables) => &tables.groups,
            None => &[],
        }
    }
}

/// The step of [`read_open`] that refused a config, with the code `z_open` answers. `z_open`
/// answers the code ([`Self::code`]); the door that describes the open
/// (`zext_config_get_device_requires`) names the step in its reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenRefused {
    /// A mode pico has no role for ([`open_config`]).
    Mode(ZResult),
    /// A stated id pico's reader cannot take ([`session_zid`]).
    Zid(ZResult),
    /// The program's transport the config is handed carries a locator it names no link of, or it
    /// names none and would scout on the system's sockets (`crate::app_transport::carries`).
    #[cfg(feature = "app-transport")]
    NotCarried(ZResult),
    /// The document asks for the program's transport and the config is handed none
    /// ([`transport_refused`]).
    #[cfg(feature = "app-transport")]
    NoTransport(ZResult),
    /// A TLS key whose material cannot be read or decoded
    /// (`crate::tls_config::resolve_session_tls`).
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))]
    TlsMaterial(ZResult),
    /// A limit the build refuses ([`resolve_limits`]).
    Resolution(ZResult),
    /// A zid to derive from the node's own address and no address to derive it from
    /// ([`NO_OWNED_ADDRESS`]).
    NoOwnedAddress,
    /// Key ids or a key-wire form the build refuses (`crate::key_ids::admit_at_open`).
    KeyIds(ZResult),
    /// What a link states apart from the session's, refused for the config's endpoints or stacks
    /// (`crate::link_settings::admit_at_open`).
    #[cfg(feature = "link-settings")]
    LinkSettings(ZResult),
    /// No locator in a build that does not scout, or in a config that turns multicast scouting off
    /// ([`SessionFlags::scouting`]): pico's `_Z_ERR_SCOUT_NO_RESULTS`.
    NoLocator,
    /// A flag of the session's the open cannot read ([`SessionFlags::of`]).
    Flags(ZResult),
    /// A key of wz's this library does not read ([`ConfigState::unread_key`]), which a library
    /// that went on would hold in silence.
    UnreadKey,
    /// A protection the session would go without (`crate::protections`): a session opened over it
    /// would carry what its config says it must not.
    Unkept,
    /// A listener or the peer mode in a client build.
    #[cfg(not(feature = "peer"))]
    Role,
    /// A group in a build without the multicast transport, refused as pico's build without it
    /// refuses the locator.
    #[cfg(not(feature = "multicast-transport"))]
    Group,
    /// An endpoint the reading refuses (`crate::endpoint::checked`), or more to dial than the
    /// region holds rows for ([`judged_endpoints`]).
    Endpoint(ZResult),
    /// An endpoint whose link would be opened out of an interface of a name none may have
    /// ([`judged_interfaces`]), with the slot its links would have.
    #[cfg(all(unix, feature = "link-udp"))]
    NoInterface(Option<wz_session_core::link_restriction::LinkSlot>),
    /// More listen locators than the open takes ([`OpenConfig::listens`]): a second, or in a build
    /// with `listen-set` more than the build's `MAX_LISTENS`.
    Listens,
    /// A value of the keys of how pico's open goes on past an endpoint it could not open that
    /// pico's reading refuses ([`open_persistence`]).
    Persistence(ZResult),
    /// Sets of links the session could not give its entities (`crate::link_table::refused_at_open`):
    /// a table of sets (`zext_config_set_link_sets`, or `zext/link-sets` of the config's
    /// document) or an entity of the closed key set that names one on a session whose
    /// `entity-link-restriction` is off, which would limit no entity; an entity that names a set
    /// past the table; a table with no closed key set, whose entities could name none; and a set
    /// of the document that names a group row the session has not
    /// (`crate::link_table::names_a_row_not_joined`).
    #[cfg(feature = "entity-link-table")]
    LinkSets,
    /// A table of peers (`zext_config_set_peer_slots`) on a session whose
    /// `entity-link-restriction` is off, which no set would read.
    #[cfg(feature = "peer-slots")]
    PeerSlots,
    /// A closed key set this session would not ask ([`key_set_refused`]): a set stated
    /// (`zext_config_set_key_set`) on a session whose `key-set` is open, or a `closed` this build or
    /// its engine does not install.
    KeySet(ZResult),
    /// A listen locator of a group that names no interface ([`JOINS_UNPINNED`]),
    /// refused as pico's listen refuses it.
    UnpinnedGroup,
    /// A locator to dial or to listen on beside the group the session joins, in a build whose
    /// session holds a group alone ([`GROUP_HOLDS_LINKS`]).
    BesideGroup,
    /// A gossip target, for the session's role, that names `client`
    /// (`crate::gossip::policy_at_open`), which zenoh refuses to open.
    #[cfg(feature = "gossip")]
    GossipTarget,
    /// The groups the config's rows join (`crate::session_groups::admit_at_open`): more than the
    /// session admits, one joined twice, or an option the session or its stack cannot carry out.
    #[cfg(feature = "session-groups")]
    Groups(ZResult),
    /// A group whose sockets on the host could not carry out what it states
    /// ([`host_group_refused`]).
    #[cfg(all(feature = "os-host", feature = "multicast-transport"))]
    GroupSockets(ZResult),
    /// A session the application drives asked for what waits or for a task of the library's
    /// ([`judge_drive`]).
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    Drive(ZResult),
}

impl OpenRefused {
    /// The code `z_open` answers the refusal with.
    pub(crate) fn code(self) -> ZResult {
        match self {
            Self::Mode(code)
            | Self::Zid(code)
            | Self::Resolution(code)
            | Self::KeyIds(code)
            | Self::KeySet(code) => code,
            Self::Persistence(code) => code,
            Self::Listens => crate::result::Z_ERR_CONFIG_LOCATOR_INVALID,
            #[cfg(feature = "app-transport")]
            Self::NotCarried(code) | Self::NoTransport(code) => code,
            #[cfg(feature = "link-settings")]
            Self::LinkSettings(code) => code,
            #[cfg(feature = "session-groups")]
            Self::Groups(code) => code,
            #[cfg(all(feature = "os-host", feature = "multicast-transport"))]
            Self::GroupSockets(code) => code,
            #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
            Self::Drive(code) => code,
            #[cfg(any(
                feature = "tls-mbedtls",
                feature = "transport-link-tls",
                feature = "transport-link-quic"
            ))]
            Self::TlsMaterial(code) => code,
            Self::NoOwnedAddress => crate::result::ZEXT_ERR_NO_OWNED_ADDRESS,
            Self::NoLocator => crate::result::Z_ERR_SCOUT_NO_RESULTS,
            Self::Flags(code) => code,
            Self::UnreadKey | Self::Unkept => crate::result::ZEXT_ERR_UNSUPPORTED,
            #[cfg(not(feature = "peer"))]
            Self::Role => crate::result::Z_EINVAL,
            #[cfg(not(feature = "multicast-transport"))]
            Self::Group => crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            Self::Endpoint(code) => code,
            #[cfg(all(unix, feature = "link-udp"))]
            Self::NoInterface(_) => crate::result::Z_ERR_TRANSPORT_OPEN_FAILED,
            #[cfg(feature = "entity-link-table")]
            Self::LinkSets => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
            #[cfg(feature = "peer-slots")]
            Self::PeerSlots => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
            Self::UnpinnedGroup => crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            Self::BesideGroup => crate::result::ZEXT_ERR_UNSUPPORTED,
            #[cfg(feature = "gossip")]
            Self::GossipTarget => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        }
    }

    /// [`Self::code`] as `z_open` answers it, the endpoint that names no interface told beside it:
    /// its code says a link did not open, and the open leaves no session to ask which.
    fn answered(self) -> ZResult {
        #[cfg(feature = "call-cause")]
        {
            use crate::call_cause::{because, Why};
            use wz_session_core::link::LinkCauseKind;
            use wz_session_core::link_restriction::LinkSlot;
            let slot = match self {
                #[cfg(all(unix, feature = "link-udp"))]
                Self::NoInterface(slot) => slot,
                // The one group the session's keys name.
                Self::UnpinnedGroup => LinkSlot::group(0),
                _ => return self.code(),
            };
            let mut why = Why::of(LinkCauseKind::Endpoint);
            why.slot = slot.map(LinkSlot::get);
            because(self.code(), why)
        }
        #[cfg(not(feature = "call-cause"))]
        self.code()
    }
}

/// The code `z_open` refuses a session's closed key set with, `None` for one it installs: a set
/// stated (`states_key_set`) on a session whose `key-set` resolves open is
/// `Z_ERR_CONFIG_INVALID_VALUE`, as it would ask nothing; `closed` in a build without the closed
/// key set (`key-set-closed`) is `ZEXT_ERR_UNSUPPORTED`, as nothing would ask it; and the tokio
/// engine, whose tables hold the gate a session opens under ([`opening_policy`]), refuses a stated
/// set and a `key-set` other than that one the same way.
fn key_set_refused(states_key_set: bool, policy: &SessionPolicy) -> Option<ZResult> {
    use wz_session_core::policy::KeySet;
    let closed = policy.key_set() == KeySet::Closed;
    if states_key_set && !closed {
        return Some(crate::result::Z_ERR_CONFIG_INVALID_VALUE);
    }
    if closed && !cfg!(feature = "key-set-closed") {
        return Some(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    None
}

/// What `$read` answers, or the refusal `$refuse` makes of its error, returned. The refusal's arm is
/// said cold, so that it lies behind the body: an open judges its config once, and a branch taken
/// past a refusal in its way is one no predictor has seen.
macro_rules! or_refuse {
    ($read:expr, $refuse:expr $(,)?) => {
        match $read {
            Ok(read) => read,
            Err(why) => {
                cold_path();
                return Err($refuse(why));
            }
        }
    };
}

impl<'r, 'cfg> OpenReading<'r, 'cfg> {
    /// The reading of a config whose zid is read and which opens under `policy`, as
    /// it stands before anything else is asked of it: the answers of a config that states nothing
    /// [`read_asked`] has a question about ([`asks_at_open`]). It is made where it is to lie, and
    /// what is asked after it is answered there, so no answer lies in a frame of the reading.
    #[inline(always)]
    pub(crate) fn unasked(
        open: &'r OpenConfig<'cfg>,
        endpoints: &'r mut ReadEndpoints<'cfg>,
        zid: Option<SessionZid>,
        policy: OpenPolicy,
    ) -> Self {
        let group = group_opened(open.listen, open.joins_group(), open.connect, policy.get());
        Self {
            open,
            endpoints,
            group,
            persistence: OpenPersistence::UNREAD,
            zid,
            scouts: false,
            stamps: false,
            #[cfg(any(
                feature = "tls-mbedtls",
                feature = "transport-link-tls",
                feature = "transport-link-quic"
            ))]
            tls: crate::tls_config::unstated(policy.get().tls_empty_roots_refused()),
            policy,
            #[cfg(any(feature = "key-wire-forms", feature = "session-groups"))]
            tables: None,
            #[cfg(feature = "gossip")]
            gossip: None,
        }
    }
}

/// How many addresses the open listens on at most: the one pico's open takes, or in a build with
/// `listen-set` the rows a session's list is laid out in, which the document door held it to.
#[cfg(not(feature = "listen-set"))]
const LISTENS_TAKEN: usize = 1;
/// As above.
#[cfg(feature = "listen-set")]
const LISTENS_TAKEN: usize = wz_session_core::caps::MAX_LISTENS;

/// Whether `cfg` states anything the open has a question about past its mode, its zid and its
/// endpoints' own texts: everything [`read_asked`] could refuse, or answer other than
/// [`OpenReading::unasked`] does. A session that dials and listens on `tcp/` endpoints and states
/// no set, no group, no material and no policy those questions read has none; how its role gossips
/// and the key ids it states are judged either way ([`judge_open`]). Each is a word the config or
/// the policy already holds, joined without a branch, so the open of such a config runs none of the
/// questions.
///
/// A question added to [`read_asked`] is named here too:
/// `tests::a_config_the_open_asks_nothing_of_is_answered_as_the_asking_body_answers_it` holds the
/// two to one answer.
#[cfg(feature = "app-transport")]
#[inline(always)]
fn asks_at_open(
    cfg: &ConfigState,
    open: &OpenConfig<'_>,
    endpoints: &ReadEndpoints<'_>,
    policy: &SessionPolicy,
) -> bool {
    // A client build has neither a listener nor another role, and refuses each.
    let role =
        !cfg!(feature = "peer") && (open.listen.is_some() || open.dial_whatami != WhatAmI::Client);
    !endpoints.all_tcp
        | role
        | (open.listens > LISTENS_TAKEN)
        | cfg.states_beside_its_keys()
        | asks_of_policy(policy)
}

/// A build without the program's transport asks every config: it reads no endpoint's scheme apart
/// from its row.
#[cfg(not(feature = "app-transport"))]
#[inline(always)]
fn asks_at_open(
    _cfg: &ConfigState,
    _open: &OpenConfig<'_>,
    _endpoints: &ReadEndpoints<'_>,
    _policy: &SessionPolicy,
) -> bool {
    true
}

/// Whether `policy` selects a value a question of [`read_asked`] reads of a config that states
/// nothing else.
#[cfg(feature = "app-transport")]
#[inline(always)]
const fn asks_of_policy(policy: &SessionPolicy) -> bool {
    use wz_session_core::policy::{KeySet, ZidDerivation};
    matches!(policy.key_set(), KeySet::Closed)
        | matches!(policy.zid_derivation(), ZidDerivation::AddressPorts)
}

/// The questions [`read_open_in`] asks of a config between its endpoints and its persistence, in
/// `z_open`'s order: what it refuses, and what its tables, its material and its role answer, written
/// in `reading`, which holds the answers of a config that asks nothing ([`OpenReading::unasked`]).
/// `resolved` is the resolution of its limits. Apart from the plain way, which a
/// config that asks none of them ([`asks_at_open`]) takes past them.
#[cfg_attr(feature = "app-transport", cold, inline(never))]
#[cfg_attr(not(feature = "app-transport"), inline(always))]
fn read_asked<'cfg>(
    cfg: &'cfg ConfigState,
    reading: &mut OpenReading<'_, 'cfg>,
    resolved: Result<(), ZResult>,
    limits: &SessionLimits,
    scouting: bool,
) -> Result<(), OpenRefused> {
    let (open, policy) = (reading.open, reading.policy.get());
    let unlinked = names_no_link(cfg, open);
    let scouts = unlinked && scouting;
    reading.scouts = scouts;
    // A config that carries the program's transport opens on it every link no statement moves to
    // the system's sockets (`crate::link_settings`), so a locator of those the transport does not
    // carry, and an open that would scout on the system's sockets, are refused before anything
    // else the reading refuses, the policies it has composed by now among it.
    #[cfg(feature = "app-transport")]
    if cfg.transport.is_some() && !reading.endpoints.all_tcp {
        let left = |locator: &str, listen: bool| {
            rides_transport(cfg, locator) && !crate::app_transport::carries(locator, listen)
        };
        // Every address of a listen list is one the transport carries or is refused.
        #[cfg(feature = "listen-set")]
        let mut listens = open.listen_each();
        #[cfg(not(feature = "listen-set"))]
        let mut listens = open.listen.into_iter();
        let code = if scouts {
            Some(crate::result::ZEXT_ERR_UNSUPPORTED)
        } else if listens.any(|locator| left(locator, true))
            || open.connect.iter().any(|locator| left(locator, false))
        {
            Some(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        } else {
            None
        };
        if let Some(code) = code {
            cold_path();
            return Err(OpenRefused::NotCarried(code));
        }
    }
    #[cfg(feature = "app-transport")]
    if let Some(code) = transport_refused(cfg) {
        cold_path();
        return Err(OpenRefused::NoTransport(code));
    }
    // R311y406 / R311y534 — the TLS material, RESOLVED here (path or inline
    // base64 -> PEM bytes) because the key numbers are this ABI's knowledge.
    // A malformed value fails the open rather than degrading to a plaintext
    // or trust-free session: a caller that asked for TLS and silently got
    // something else is the one outcome worse than a failed z_open.
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))]
    if let Err(code) =
        crate::tls_config::resolve_session_tls(cfg, open, reading.endpoints, &mut reading.tls)
    {
        cold_path();
        return Err(OpenRefused::TlsMaterial(code));
    }
    or_refuse!(resolved, OpenRefused::Resolution);
    // Whether a dial refuses roots that hold no certificate is the session's policy, on in
    // zenoh-pico's own reading.
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))]
    reading
        .tls
        .refuse_empty_roots(policy.tls_empty_roots_refused());
    // Every set an entity names is one the session can give it, under the policy that lets an
    // entity have one.
    #[cfg(feature = "entity-link-table")]
    if crate::link_table::refused_at_open(cfg, policy.entity_link_restriction()) {
        cold_path();
        return Err(OpenRefused::LinkSets);
    }
    // A table of peers names slots only a set reads, which the policy that lets an entity have
    // one admits.
    #[cfg(feature = "peer-slots")]
    if !cfg.peer_slots.is_empty() && !policy.entity_link_restriction() {
        cold_path();
        return Err(OpenRefused::PeerSlots);
    }
    #[cfg(feature = "key-set-closed")]
    let states_key_set = cfg.key_set.is_some();
    #[cfg(not(feature = "key-set-closed"))]
    let states_key_set = false;
    if let Some(code) = key_set_refused(states_key_set, policy) {
        cold_path();
        return Err(OpenRefused::KeySet(code));
    }
    if lacks_owned_address(cfg, open, reading.zid.is_some(), policy) {
        cold_path();
        // A local, since a `const` lent to the format is a constant holding an address.
        let why = NO_OWNED_ADDRESS;
        wz_session_core::diag_warn!("z_open: the open refuses this config: {why}");
        return Err(OpenRefused::NoOwnedAddress);
    }
    #[cfg(feature = "gossip")]
    if let Err(refused) = answer_gossip(cfg, reading) {
        cold_path();
        return Err(refused);
    }
    // The key-wire form, judged for the engine the session opens on, and the key ids every
    // node shares that the config states (`crate::key_ids`). What each link states apart from the
    // session's, judged against the config's endpoints and stacks (`crate::link_settings`); the
    // engine judges each against its link's layer.
    or_refuse!(admit_tables(cfg, reading, limits), |refused| refused);
    let policy = reading.policy.get();
    // With neither locator pico scouts for a node (`vendor/zenoh-pico/src/net/session.c` @
    // `ret = _z_locators_by_scout(config, zid, &connect_locators);`), which a build without
    // scouting answers `_Z_ERR_SCOUT_NO_RESULTS`.
    #[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
    if scouts {
        cold_path();
        return Err(OpenRefused::NoLocator);
    }
    // Nor does a config that turns scouting off have a node to go to. A peer whose policy starts it
    // before what it could open starts all the same, as zenoh's peer does
    // (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_peer(&self) -> ZResult<()> {`),
    // whose client is refused (there, `bail!("No peer specified and multicast scouting deactivated!")`).
    if unlinked
        && !scouting
        && (open.dial_whatami == WhatAmI::Client || !policy.listen_in_background())
    {
        cold_path();
        wz_session_core::diag_warn!(
            "z_open: the config names no locator and turns multicast scouting off"
        );
        return Err(OpenRefused::NoLocator);
    }
    // A build without the `peer` feature is a client build: it opens to the endpoint it is
    // given, and a listener or `mode=peer` is a role it does not have. (zenoh-pico's own
    // `Z_FEATURE_UNICAST_PEER` gates less: a build without it still takes a lone listener,
    // refusing only the combined listen and connect and a second connect locator. This
    // feature is the stronger cut, for a device that only ever dials out.)
    #[cfg(not(feature = "peer"))]
    let open = &client_open(open)?;
    // A group that names no interface is none the session joins where its policy requires one, as
    // zenoh-pico's listen has no link for it.
    if policy.multicast_link_requires_iface() && open.link == Some(UdpLink::UnpinnedGroup) {
        cold_path();
        let shown = wz_session_core::endpoint::ShownEndpoint(open.listen.unwrap_or_default());
        wz_session_core::diag_warn!(
            "z_open: the endpoint {shown} is refused: a group to listen on names its interface \
             (iface)"
        );
        return Err(OpenRefused::UnpinnedGroup);
    }
    // What the host's sockets of the group the keys name could not carry out.
    #[cfg(all(feature = "os-host", feature = "multicast-transport"))]
    if let Some(code) = reading
        .group
        .filter(|group| !is_programs(cfg, group))
        .and_then(|group| host_group_refused(group, policy.multicast_loopback()))
    {
        cold_path();
        return Err(OpenRefused::GroupSockets(code));
    }
    // A build without the multicast transport has no link for a group.
    #[cfg(not(feature = "multicast-transport"))]
    if reading.group.is_some() {
        cold_path();
        return Err(OpenRefused::Group);
    }
    // pico's open takes one locator to listen on, and refuses a second.
    if open.listens > LISTENS_TAKEN {
        cold_path();
        return Err(OpenRefused::Listens);
    }
    // The groups the config's rows join beside the group the keys name, judged against it and the
    // session's limits (`crate::session_groups`).
    #[cfg(feature = "session-groups")]
    if let (Some(tables), Some(admit)) = (
        reading.tables.as_mut(),
        crate::session_groups::admission(cfg),
    ) {
        tables.groups = or_refuse!(admit(cfg, reading.group, limits), OpenRefused::Groups);
        // The rows' groups, as the keys' group above.
        #[cfg(all(feature = "os-host", feature = "multicast-transport"))]
        if let Some(code) = tables
            .groups
            .iter()
            .filter(|row| !is_programs(cfg, &row.endpoint))
            .find_map(|row| {
                let loopback = row.options.loopback;
                host_group_refused(
                    &row.endpoint,
                    loopback.unwrap_or_else(|| policy.multicast_loopback()),
                )
            })
        {
            cold_path();
            return Err(OpenRefused::GroupSockets(code));
        }
    }
    // A group row a set names by id is read as the slot the session gives that row's group, so the
    // rows are composed before the sets are judged: a row the session has not refuses the set.
    #[cfg(feature = "named-link-sets")]
    if crate::link_table::names_a_row_not_joined(cfg, reading.group) {
        cold_path();
        return Err(OpenRefused::LinkSets);
    }
    Ok(())
}

/// How the session gossips, from the keys its document states for its role, into `reading`, which
/// holds a client's answer: none.
#[cfg(feature = "gossip")]
fn answer_gossip(cfg: &ConfigState, reading: &mut OpenReading<'_, '_>) -> Result<(), OpenRefused> {
    let role = reading.open.dial_whatami;
    if role != WhatAmI::Client {
        reading.gossip = or_refuse!(
            crate::gossip::policy_at_open(&cfg.policies.document_gossip(), role),
            |_| OpenRefused::GossipTarget
        );
    }
    Ok(())
}

/// What the open asks of `cfg` past its zid and its endpoints, each answer in its place in
/// `reading`, which holds those of a config that asks nothing: [`read_asked`]'s questions where the
/// config asks one, and its role's gossip and its tables alone, in the same order, where it asks
/// none; and then how the open goes on past an endpoint it could not open.
#[inline(always)]
fn judge_open<'cfg>(
    cfg: &'cfg ConfigState,
    reading: &mut OpenReading<'_, 'cfg>,
    resolved: Result<(), ZResult>,
    limits: &SessionLimits,
) -> Result<(), OpenRefused> {
    if let Some(key) = cfg.unread_key() {
        cold_path();
        wz_session_core::diag_warn!(
            "z_open: this library does not read {key}, which its config states"
        );
        return Err(OpenRefused::UnreadKey);
    }
    if let Some(unkept) = crate::protections::Unkept::of(cfg, reading.open) {
        cold_path();
        unkept.tell();
        return Err(OpenRefused::Unkept);
    }
    let flags = or_refuse!(SessionFlags::of(cfg), OpenRefused::Flags);
    reading.stamps = flags.stamps;
    // A config that states nothing the open would have to judge past its role's gossip and its key
    // ids has its other answers in the build.
    let judged = if resolved.is_ok()
        && !asks_at_open(cfg, reading.open, reading.endpoints, reading.policy.get())
    {
        #[cfg(feature = "gossip")]
        if let Err(refused) = answer_gossip(cfg, reading) {
            cold_path();
            return Err(refused);
        }
        admit_tables(cfg, reading, limits)
    } else {
        read_asked(cfg, reading, resolved, limits, flags.scouting)
    };
    or_refuse!(judged, |refused| refused);
    // How the open goes on past an endpoint it could not open, read after the listen locators are
    // counted, as pico reads it.
    // The tokio engine's runtime opens every endpoint it is handed as it reads it, and reads none
    // of these keys.
    reading.persistence = or_refuse!(
        open_persistence(cfg, reading.open.dial_whatami, reading.policy.get()),
        OpenRefused::Persistence
    );
    #[cfg(feature = "multicast-transport")]
    if let Some(group) = reading.group {
        or_refuse!(judged_group(cfg, group), OpenRefused::Endpoint);
    }
    or_refuse!(
        judged_endpoints(reading.group, reading.open.dial_whatami, reading.endpoints),
        |refused| refused
    );
    #[cfg(all(unix, feature = "link-udp"))]
    or_refuse!(judged_interfaces(cfg, reading), |refused| refused);
    Ok(())
}

/// Refuse the open for an endpoint, whichever the config lists beside it, whose link is to be opened
/// out of an interface (`#iface=`) of a name none may have
/// ([`wz_session_core::address_text::may_be_an_interface`]), an empty one among them: no later try
/// finds such an interface, so neither whether the open goes on past an endpoint it could not open
/// nor another endpoint of the config changes the answer, as for an endpoint whose text is none
/// ([`judged_endpoints`]). The code is the one zenoh-pico's open answers as it binds the socket
/// (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_TRANSPORT_OPEN_FAILED;`). A name no interface
/// has now is the link's to wait for. A link the program's transport carries is named one of the
/// program's interfaces, which have names of its own.
#[cfg(all(unix, feature = "link-udp"))]
#[inline(never)]
fn judged_interfaces(cfg: &ConfigState, reading: &OpenReading<'_, '_>) -> Result<(), OpenRefused> {
    use wz_session_core::address_text::{may_be_an_interface, read_ip_addr};
    use wz_session_core::endpoint::{Scheme, ShownEndpoint};
    use wz_session_core::group_locator::IFACE_KEY;
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::locator_grammar::{config_value, endpoint_config, last_config_value};
    let on_sockets = |endpoint: &str| {
        !is_programs(cfg, endpoint)
            && matches!(read_endpoint(endpoint).scheme, Scheme::Udp | Scheme::Reth)
    };
    let of_none = |endpoint: &str, group: bool| {
        let config = endpoint_config(endpoint);
        let stated = if PairRule::OF_THE_BUILD.is_pico() {
            last_config_value(config, IFACE_KEY)
        } else {
            config_value(config, IFACE_KEY)
        };
        stated.is_some_and(|name| {
            let name = name.as_bytes();
            // A group's interface may be named by an address of its own.
            !may_be_an_interface(name) && !(group && read_ip_addr(name).is_some())
        }) && on_sockets(endpoint)
    };
    let refuse = |slot: Option<LinkSlot>, endpoint: &str| {
        cold_path();
        let shown = ShownEndpoint(endpoint);
        wz_session_core::diag_warn!(
            "z_open: the endpoint {shown} is refused: no interface may have the name it gives"
        );
        Err(OpenRefused::NoInterface(slot))
    };
    let endpoints = &*reading.endpoints;
    for (row, dial) in endpoints.dials.iter().enumerate() {
        if of_none(dial.written(), false) {
            return refuse(LinkSlot::dial(row), dial.written());
        }
    }
    if let Some(group) = reading.group.filter(|group| of_none(group, true)) {
        return refuse(LinkSlot::group(0), group);
    }
    #[cfg(feature = "session-groups")]
    for (at, row) in reading.groups().iter().enumerate() {
        if of_none(&row.endpoint, true) {
            let slot = crate::session_groups::slot_of(reading.group.is_some(), at);
            return refuse(slot, &row.endpoint);
        }
    }
    Ok(())
}

/// The open's reading of `cfg`: everything `z_open` refuses a config for, judged in the order
/// `z_open` judges it, with nothing acted on (no pool reserved, no scout, no place taken, no link
/// opened), and what the open acts on once the config is admitted. The limits are written over
/// `stated` where the caller holds them ([`resolve_limits`]), and the locators read into `endpoints`,
/// which nothing was read into yet. `z_open` and the door that describes
/// the open (`zext_config_get_device_requires`) read a config by this one body, so the door refuses
/// what `z_open` refuses, with its code, in its order. Its answer lies at `place`, where the open
/// keeps it, from before the first question past the endpoints is asked, and is dropped there by a
/// question that refuses. Never inlined: its frame, the reading's iterators among it, has returned
/// before the open's assembly runs under `place_session`'s.
#[inline(never)]
fn read_open_in<'a, 'r, 'cfg>(
    cfg: &'cfg ConfigState,
    open: &'r Result<OpenConfig<'cfg>, ZResult>,
    endpoints: &'r mut ReadEndpoints<'cfg>,
    mut stated: crate::config_limits::StatedAt<'_>,
    place: ValuePlace<'a, OpenReading<'r, 'cfg>>,
) -> Result<ValueWritten<'a, OpenReading<'r, 'cfg>>, OpenRefused> {
    let open = match open {
        Ok(open) => open,
        Err(code) => {
            cold_path();
            return Err(OpenRefused::Mode(*code));
        }
    };
    let zid = or_refuse!(session_zid(open), OpenRefused::Zid);
    // The policies are composed where the reading holds them, whatever its limits' resolution is; one
    // the build refuses is answered in its turn.
    let mut reading = place.write(OpenReading::unasked(
        open,
        endpoints,
        zid,
        cfg.policies.policy(),
    ));
    let resolved = resolve_limits(cfg, stated.again());
    // Each endpoint is read here, once, whatever the resolution was: the rows of the dials beside a
    // listener follow the listener the policy takes, and a material the reading refuses is
    // answered before a resolution the build refuses, either way.
    let port_zero = resolved.is_ok() && reading.policy.get().listen_port_zero();
    let group = reading.group;
    reading.endpoints.fill(open, group, port_zero);
    or_refuse!(
        judge_open(cfg, &mut reading, resolved, stated.limits),
        |refused| refused
    );
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    or_refuse!(judge_drive(cfg, &mut reading), |refused| refused);
    Ok(reading)
}

/// What a session the application drives may not be asked for, judged of a config the rest of the
/// reading admits, and the policy such a session runs under left in `reading`.
#[cfg(any(feature = "multi-thread", feature = "config-drive"))]
#[inline(always)]
fn judge_drive(cfg: &ConfigState, reading: &mut OpenReading<'_, '_>) -> Result<(), OpenRefused> {
    if cfg.drive != crate::drive_mode::Drive::Application {
        return Ok(());
    }
    // A config that names no locator is opened on what a scout finds, and a scout waits for its
    // answers, which a session the application drives may not: nothing of its open waits.
    if reading.scouts {
        cold_path();
        return Err(OpenRefused::Drive(crate::result::ZEXT_ERR_UNSUPPORTED));
    }
    // A session the application drives has one reader, the program's steps on its drive thread,
    // and starts no read task: what its config states of `concurrent-reads` has nothing to hear,
    // so the engine is handed the policy off, its reads and writes take no reader's seat, and a
    // path that asks a receive task, which nothing would start, is refused at the open.
    #[cfg(all(feature = "concurrent-reads", feature = "config-drive"))]
    {
        let mut off = *reading.policy.get();
        or_refuse!(
            off.select_concurrent_reads(wz_session_core::policy::ConcurrentReads::Off),
            |_| OpenRefused::Drive(crate::result::Z_ERR_CONFIG_INVALID_VALUE)
        );
        reading.policy = OpenPolicy::Composed(off);
    }
    // Nor does it start a path's lease task, which runs beside the read task alone: a path that
    // asks one is refused at the open rather than never run.
    #[cfg(all(feature = "link-tasks", feature = "config-drive"))]
    if cfg.beside().is_some_and(|beside| {
        beside
            .link_settings
            .paths()
            .any(|path| path.tasks().lease_apart)
    }) {
        cold_path();
        return Err(OpenRefused::Drive(
            crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        ));
    }
    Ok(())
}

/// [`read_open_in`] for a caller that opens nothing of its answer.
#[cfg(any(test, feature = "device-requires", feature = "open-table-tool"))]
pub(crate) fn read_open<'r, 'cfg>(
    cfg: &'cfg ConfigState,
    open: &'r Result<OpenConfig<'cfg>, ZResult>,
    endpoints: &'r mut ReadEndpoints<'cfg>,
    stated: crate::config_limits::StatedAt<'_>,
) -> Result<OpenReading<'r, 'cfg>, OpenRefused> {
    let mut place = core::mem::MaybeUninit::uninit();
    let reading = read_open_in(cfg, open, endpoints, stated, ValuePlace::new(&mut place))?;
    Ok(ValueWritten::into_value(reading))
}

/// Every locator a config states to listen on, in the order the session binds them: the listen
/// key's values, `listen` the first of them.
#[cfg(feature = "listen-set")]
impl<'cfg> OpenConfig<'cfg> {
    pub(crate) fn listen_each(&self) -> impl Iterator<Item = &'cfg str> + Clone + 'cfg {
        self.listen_list.iter()
    }
}

/// `open` as a build without the `peer` feature opens it: a client's, which listens on nothing, so
/// what follows reads no listen locator and the build links no reading of one; a listener or
/// another role is refused.
#[cfg(not(feature = "peer"))]
fn client_open<'cfg>(open: &OpenConfig<'cfg>) -> Result<OpenConfig<'cfg>, OpenRefused> {
    if open.listen.is_some() || open.dial_whatami != WhatAmI::Client {
        return Err(OpenRefused::Role);
    }
    Ok(OpenConfig {
        listen: None,
        link: None,
        dial_whatami: WhatAmI::Client,
        ..*open
    })
}

/// What a config tells pico's open, read once by [`open_config`] and lent to every step that asks it:
/// the count of the session's links ([`CountedOpen`]) and the open's reading ([`read_open`]), which
/// [`z_open`] and the door that describes the open (`zext_config_get_device_requires`) share, so no
/// two read a config differently: the locators it dials, the one it listens on, and the
/// role it dials as. The texts are the config's own, read where it holds them.
pub(crate) struct OpenConfig<'cfg> {
    /// Every connect locator the config states, in the order pico's open reads them, the last
    /// inserted first ([`crate::config::KeyValues`]); none for a config that states none.
    pub(crate) connect: crate::config::KeyValues<'cfg>,
    /// How many `connect` holds ([`Self::dials`]).
    #[cfg(feature = "peer")]
    dials: usize,
    pub(crate) listen: Option<&'cfg str>,
    /// The link of the listen locator, a list's first, where it is a `udp/` one or a group's
    /// ([`listened_link`]); `None` in a client build, which refuses one.
    link: Option<UdpLink>,
    /// How many listen locators the config states, the first of them `listen`. None in a client
    /// build, which refuses the first.
    pub(crate) listens: usize,
    /// The listen key's values, the listen list of a build with `listen-set`
    /// ([`Self::listen_each`]).
    #[cfg(feature = "listen-set")]
    pub(crate) listen_list: crate::config::KeyValues<'cfg>,
    pub(crate) dial_whatami: WhatAmI,
    /// The text of `Z_CONFIG_SESSION_ZID_KEY`, if the config states one: the id the session opens
    /// on. Read by [`session_zid`], which says whether pico's reader could take it.
    pub(crate) zid: Option<&'cfg str>,
    /// Whether the program's transport carries the unicast `udp/` endpoint the open listens on, as
    /// its datagram listener; of a listen list, whether it carries every such address: the open
    /// judges them by one word, and no other address is one it listens on. Only a build with
    /// the transport and no udp listener of wz's has it: wz's udp listener binds every such
    /// endpoint, and with neither the open refuses one, as zenoh-pico's listen does
    /// ([`Side::Listen`]).
    #[cfg(all(feature = "app-transport", not(feature = "udp-listen")))]
    pub(crate) udp_carried: bool,
}

impl OpenConfig<'_> {
    /// How many connect locators the config states. A client build, whose session is of one kind
    /// however many it dials, answers one for any, and asks where the answer is read.
    pub(crate) fn dials(&self) -> usize {
        #[cfg(feature = "peer")]
        let dials = self.dials;
        #[cfg(not(feature = "peer"))]
        let dials = usize::from(!self.connect.is_empty());
        dials
    }

    /// Whether the open joins the group its listen locator names ([`joins`]); a client build joins
    /// none, whatever the locator it refuses says.
    fn joins_group(&self) -> bool {
        cfg!(feature = "peer") && joins(self.link)
    }

    /// How the open's listen locator is judged, a port of 0 taken under `listen-port-zero` on
    /// (`port_zero`).
    pub(crate) const fn listen_side(&self, port_zero: bool) -> Side {
        #[cfg(all(feature = "app-transport", not(feature = "udp-listen")))]
        let udp = self.udp_carried;
        #[cfg(not(all(feature = "app-transport", not(feature = "udp-listen"))))]
        let udp = cfg!(feature = "udp-listen");
        Side::Listen { port_zero, udp }
    }
}

/// The id the session opens on: the one `Z_CONFIG_SESSION_ZID_KEY` names, and `None` when the
/// config states none, which is the session minting its own as pico's does
/// (`vendor/zenoh-pico/src/api/api.c` @ `_z_session_generate_zid(&zid, Z_ZID_LENGTH);`).
///
/// The id is returned as the bytes an INIT carries (the sixteen of the UUID, up to the last
/// non-zero one). A key whose text pico's reader (`_z_uuid_to_bytes`) cannot take is an `Err`:
/// pico reads whatever its fixed indexes land on, so what it opens as is not an id the caller
/// named, and a caller that stated an id and silently got another is worse off than one whose
/// open failed, as with the TLS keys.
pub(crate) fn session_zid(open: &OpenConfig<'_>) -> Result<Option<SessionZid>, ZResult> {
    stated_zid(open.zid)
}

/// The id the text of `Z_CONFIG_SESSION_ZID_KEY` names, `None` when the config states none, and
/// `Z_EINVAL` for text pico's reader cannot take, as [`session_zid`] reads it. `z_scout`
/// reads the key through this too, so a Scout names the node a later open stands on and is
/// refused the id the open is refused.
///
/// Out of line: the open and the scout each read the key, and the reader inlined into each was a
/// copy of it.
#[inline(never)]
pub(crate) fn stated_zid(text: Option<&str>) -> Result<Option<SessionZid>, ZResult> {
    text.map(|text| pico_uuid_wire(text).ok_or(crate::result::Z_EINVAL))
        .transpose()
}

/// The wire form of the id zenoh-pico's `Z_CONFIG_SESSION_ZID_KEY` names, or `None` for text it
/// cannot take.
///
/// pico reads the key with `_z_uuid_to_bytes` (`vendor/zenoh-pico/src/utils/uuid.c` @
/// `void _z_uuid_to_bytes(`): a UUID, `8-4-4-4-12` hex digits, whose sixteen bytes become the id
/// IN THE ORDER WRITTEN, and not the `u128` text zenoh's own `id` key and `z_id_to_string` use.
/// Text of any other shape is read by pico as whatever its fixed indexes land on past the end of
/// the string, so what it makes of it is not an id anyone named: this takes the one shape the
/// reader was written for and refuses the rest, and an id of sixteen zero bytes, which zenoh
/// refuses.
fn pico_uuid_wire(text: &str) -> Option<SessionZid> {
    let text: &[u8; 36] = text.as_bytes().try_into().ok()?;
    // The dashes part the digits into groups of 8, 4, 4, 4 and 12.
    if [text[8], text[13], text[18], text[23]] != *b"----" {
        return None;
    }
    // Four bytes of the id at a time, each from the two places its eight digits lie at.
    let digits = |at: usize| text.get(at..)?.first_chunk::<4>().copied();
    let mut bytes = [0u8; 16];
    let (fours, _) = bytes.as_chunks_mut::<4>();
    for (four, &(high, low)) in fours.iter_mut().zip(&[(0, 4), (9, 14), (19, 24), (28, 32)]) {
        let eight = u64::from(u32::from_le_bytes(digits(high)?))
            | u64::from(u32::from_le_bytes(digits(low)?)) << 32;
        four.copy_from_slice(&hex_bytes(eight)?.to_le_bytes());
    }
    // The id of zero bytes is refused.
    SessionZid::new(&bytes).ok()
}

/// The four bytes the eight hex digits `text` holds name, the first digit in the lowest byte of
/// `text` and the first byte in the lowest of the answer; `None` where one of the eight is no hex
/// digit of either case. The eight are read together, each in its own byte.
#[inline]
fn hex_bytes(text: u64) -> Option<u32> {
    const EACH: u64 = u64::from_le_bytes([1; 8]);
    // A letter has the bit 0x40 and a digit has not; a letter's low four bits count from 1.
    let letters = (text >> 6) & EACH;
    let values = (text & EACH.wrapping_mul(0x0f)).wrapping_add(letters.wrapping_mul(9))
        & EACH.wrapping_mul(0x0f);
    // Written back as lower-case digits and compared with the text in lower case: any other byte
    // is written back as a digit it is not.
    let past_nine = (values.wrapping_add(EACH.wrapping_mul(6)) >> 4) & EACH;
    let written = values
        .wrapping_add(EACH.wrapping_mul(u64::from(b'0')))
        .wrapping_add(past_nine.wrapping_mul(u64::from(b'a' - b'0' - 10)));
    if written != text | (letters << 5) {
        return None;
    }
    let bytes = ((values << 4) | (values >> 8)) & 0x00ff_00ff_00ff_00ff;
    let pairs = (bytes | (bytes >> 8)) & 0x0000_ffff_0000_ffff;
    Some((pairs | (pairs >> 16)) as u32)
}

/// [`declaration_prologue`] of a door that declares no entity a row of the closed key set names a
/// set for.
#[cfg(test)]
unsafe fn prologue_of_no_entity<'a, 'k>(
    zs: *const z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    on_closed: OnClosed,
) -> Result<(&'a PicoSessionHandle, &'k str), ZResult> {
    // SAFETY: the caller's.
    unsafe {
        declaration_prologue(
            zs,
            keyexpr,
            on_closed,
            Some(Told::Declaration),
            #[cfg(feature = "entity-link-table")]
            (
                None,
                &mut wz_session_core::link_restriction::LinkRestriction::Any,
            ),
        )
    }
}

#[cfg(test)]
mod zid_tests {
    use super::{hex_bytes, pico_uuid_wire};

    /// Each byte at each of the eight places is taken exactly where it is a hex digit, as that
    /// digit's value, whatever its neighbours are. Turned red by a range that takes a byte beside
    /// it (`/`, `:`, `@`, `G`, `\``, `g`, one with the high bit) or a carry into the next place.
    #[test]
    fn eight_digits_are_read_as_each_alone_is() {
        for around in *b"09aF" {
            let beside = char::from(around).to_digit(16).expect("a digit") as u8;
            for place in 0..8 {
                for byte in 0..=u8::MAX {
                    let mut text = [around; 8];
                    text[place] = byte;
                    let expected = char::from(byte).to_digit(16).map(|value| {
                        let mut values = [beside; 8];
                        values[place] = value as u8;
                        [0, 2, 4, 6].map(|at| values[at] << 4 | values[at + 1])
                    });
                    assert_eq!(
                        hex_bytes(u64::from_le_bytes(text)).map(u32::to_le_bytes),
                        expected,
                        "{text:?}"
                    );
                }
            }
        }
    }

    /// What zenoh-pico's `Z_CONFIG_SESSION_ZID_KEY` names: a UUID whose sixteen bytes are the id in
    /// the order written (`_z_uuid_to_bytes`), the first byte first, so `ff...` is a HIGH id and
    /// `01...` a low one, which `z_id_to_string` would print the other way round.
    #[test]
    fn a_uuid_names_the_id_in_the_order_written() {
        let high = pico_uuid_wire("ff000000-0000-0000-0000-000000000001").expect("sixteen bytes");
        assert_eq!(high[0], 0xff, "the first byte written is the first byte");
        assert_eq!(
            high.len(),
            16,
            "the last byte is not zero, so none is trimmed"
        );
        assert_eq!(
            pico_uuid_wire("01020304-0506-0708-090a-0b0c0d0e0f10").expect("sixteen bytes"),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
        );
        // Trailing zero bytes are trimmed from the wire form, as zenoh writes an id.
        assert_eq!(
            pico_uuid_wire("aabbccdd-eeff-0000-0000-000000000000").expect("six bytes and zeros"),
            [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]
        );
        // A zero byte before the last non-zero one is the id's own.
        assert_eq!(
            pico_uuid_wire("aa00cc00-0000-0000-0000-000000000000").expect("three bytes and zeros"),
            [0xaa, 0x00, 0xcc]
        );
    }

    /// Text that is not the UUID shape pico's reader indexes is refused, where pico reads whatever
    /// its fixed indexes land on, and so is an id of zero bytes, which zenoh refuses.
    #[test]
    fn text_that_is_not_a_uuid_names_no_id() {
        for text in [
            "",
            "ff000000000000000000000000000001",
            "ff000000-0000-0000-0000-00000000000",
            "ff000000-0000-0000-0000-0000000000011",
            "ff000000_0000-0000-0000-000000000001",
            "ff00000-00000-0000-0000-000000000001",
            "gf000000-0000-0000-0000-000000000001",
            "00000000-0000-0000-0000-000000000000",
            "ff000000-0000-0000-0000-000000000001-",
            "ff000000-0000-0000-0000-0000000000\u{e9}",
            "+f000000-0000-0000-0000-000000000001",
        ] {
            assert!(
                pico_uuid_wire(text).is_none(),
                "`{text}` is not an id pico's reader was written for"
            );
        }
    }
}

/// How pico's open goes on past an endpoint it could not open, as its config states it: how long
/// it tries the locator it listens on and those it connects to again, in milliseconds (`0` once,
/// `-1` without end), and whether it fails when one is not opened by then
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `z_result_t _z_open_locators(_z_session_rc_t *zn, const _z_string_svec_t *listen_locators,`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OpenPersistence {
    pub(crate) listen_timeout_ms: i32,
    pub(crate) listen_exit_on_failure: bool,
    pub(crate) connect_timeout_ms: i32,
    pub(crate) connect_exit_on_failure: bool,
}

#[cfg(feature = "device-requires")]
impl OpenPersistence {
    /// Whether an open that listens (`listens`) and dials (`dials`) under these fails when it
    /// reaches none of the locators it dials, and when it cannot listen: told to, or where the
    /// other opened no transport either (`vendor/zenoh-pico/src/net/session.c` @
    /// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`).
    pub(crate) fn must_succeed(&self, listens: bool, dials: bool) -> (bool, bool) {
        (
            !listens || self.connect_exit_on_failure,
            !dials || self.listen_exit_on_failure,
        )
    }
}

impl OpenPersistence {
    /// These before the config was asked of them ([`open_persistence`]).
    const UNREAD: Self = Self {
        listen_timeout_ms: 0,
        listen_exit_on_failure: true,
        connect_timeout_ms: 0,
        connect_exit_on_failure: true,
    };

    /// The cooperative engine's reading of these: each timeout a retry, `0` once and `-1`
    /// without end, each flag whether the open fails.
    pub(crate) fn engine(&self) -> wz_capi_coop::OpenPersistence {
        wz_capi_coop::OpenPersistence {
            connect: open_retry(self.connect_timeout_ms),
            connect_required: self.connect_exit_on_failure,
            listen: open_retry(self.listen_timeout_ms),
            listen_required: self.listen_exit_on_failure,
            // pico paces both by its own backoff, which no key of its config moves.
            connect_pace: wz_capi_coop::PaceRule::PICO,
            listen_pace: wz_capi_coop::PaceRule::PICO,
        }
    }
}

/// The retry a timeout of pico's open stands for: `0` once, a positive one for that many
/// milliseconds, `-1` (the only negative one the reading admits) without end.
fn open_retry(timeout_ms: i32) -> wz_capi_coop::OpenRetry {
    match u64::try_from(timeout_ms) {
        Ok(0) => wz_capi_coop::OpenRetry::Once,
        Ok(ms) => wz_capi_coop::OpenRetry::For { ms },
        Err(_) => wz_capi_coop::OpenRetry::Endless,
    }
}

/// Read [`OpenPersistence`] off `cfg` for a session of `whatami` under `policy`, refusing a value
/// pico's reading refuses with `_Z_ERR_CONFIG_INVALID_VALUE`: a timeout that is not a 32-bit
/// integer or is below `-1`, a flag that is neither `true` nor `false`. The keys are read with
/// the unstable API alone, as pico reads them only with `Z_FEATURE_UNSTABLE_API`. A key the config
/// does not state is what [`UnstatedKeys`] says, the listen keys and the connect keys alike.
fn open_persistence(
    cfg: &ConfigState,
    whatami: WhatAmI,
    policy: &SessionPolicy,
) -> Result<OpenPersistence, ZResult> {
    let unstated = UnstatedKeys::of(whatami, policy, waits_for_links(cfg, policy));
    #[cfg(feature = "unstable-api")]
    {
        use crate::config::{
            Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY,
            Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, Z_CONFIG_LISTEN_TIMEOUT_KEY,
        };
        const FIRST: u8 = Z_CONFIG_CONNECT_TIMEOUT_KEY;
        const LAST: u8 = Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY;
        const {
            assert!(FIRST < Z_CONFIG_LISTEN_TIMEOUT_KEY);
            assert!(Z_CONFIG_LISTEN_TIMEOUT_KEY < LAST);
            assert!(FIRST < Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY);
            assert!(Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY < LAST);
        }
        // Most configs state none of the four, which follow one another, and one question tells it.
        if cfg.entries.holds_any::<FIRST, LAST>() {
            let listen_exit_on_failure = open_flag(
                cfg.get(Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY),
                unstated.listen_exit_on_failure,
            )?;
            let connect_exit_on_failure = open_flag(
                cfg.get(Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY),
                unstated.connect_exit_on_failure,
            )?;
            return Ok(OpenPersistence {
                listen_timeout_ms: open_timeout(
                    cfg.get(Z_CONFIG_LISTEN_TIMEOUT_KEY),
                    unstated.listen_timeout_ms(listen_exit_on_failure),
                )?,
                listen_exit_on_failure,
                connect_timeout_ms: open_timeout(
                    cfg.get(Z_CONFIG_CONNECT_TIMEOUT_KEY),
                    unstated.connect_timeout_ms(connect_exit_on_failure),
                )?,
                connect_exit_on_failure,
            });
        }
    }
    #[cfg(not(feature = "unstable-api"))]
    let _ = cfg;
    Ok(OpenPersistence {
        listen_timeout_ms: unstated.listen_timeout_ms(unstated.listen_exit_on_failure),
        listen_exit_on_failure: unstated.listen_exit_on_failure,
        connect_timeout_ms: unstated.connect_timeout_ms(unstated.connect_exit_on_failure),
        connect_exit_on_failure: unstated.connect_exit_on_failure,
    })
}

/// Whether the open of `cfg` under `policy` returns only once its links are up or refused. One that
/// leaves its dials to the first step (`link-activation`) does not, nor one of a session the
/// application drives, whose steps complete the handshake.
fn waits_for_links(cfg: &ConfigState, policy: &SessionPolicy) -> bool {
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    if cfg.drive == crate::drive_mode::Drive::Application {
        return false;
    }
    #[cfg(not(any(feature = "multi-thread", feature = "config-drive")))]
    let _ = cfg;
    policy.link_activation() == wz_session_core::policy::LinkActivation::AtOpen
}

/// What a session's open keys mean where its config does not state them: the one reading of the
/// listen keys and the connect keys.
///
/// zenoh-pico's open tries each locator once and fails on a listener it could not open and, a
/// client's, on a node it did not reach (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_CONNECT_TIMEOUT_DEFAULT "0"`, `#define Z_CONFIG_CONNECT_EXIT_ON_FAILURE_CLIENT_DEFAULT "true"`).
/// A peer or a router under `listen-in-background` starts with what it could open and goes on with the
/// rest behind its open, so it requires neither. An open that does not wait for its links
/// ([`waits_for_links`]) has returned before a dial could fail it: no session requires them there, a
/// client no more than a peer, and one started before the node it dials reaches it once it is there.
struct UnstatedKeys {
    /// Whether the open goes on without a listener it could not open.
    listen_behind: bool,
    /// Whether the open goes on without a node it did not reach.
    connect_behind: bool,
    listen_exit_on_failure: bool,
    connect_exit_on_failure: bool,
}

impl UnstatedKeys {
    fn of(whatami: WhatAmI, policy: &SessionPolicy, waits: bool) -> Self {
        let client = whatami == WhatAmI::Client;
        let listen_behind = !client && policy.listen_in_background();
        let connect_behind = listen_behind || !waits;
        Self {
            listen_behind,
            connect_behind,
            listen_exit_on_failure: !listen_behind,
            connect_exit_on_failure: client && !connect_behind,
        }
    }

    /// The timeout of the locators the open fails on where `required`. One the session goes on
    /// without is tried again behind the open for good, as zenoh's peer dials
    /// (`commons/zenoh-config/src/defaults.rs` @ `peer: Some(-1),`,
    /// `zenoh/src/net/runtime/orchestrator.rs` @
    /// `if let Err(e) = self.spawn_peer_connector(endpoint.clone()).await {`): tried once, it would
    /// never be opened. One the open fails on is tried once, or the open would never fail.
    fn timeout_ms(behind: bool, required: bool) -> i32 {
        if behind && !required {
            -1
        } else {
            0
        }
    }

    fn listen_timeout_ms(&self, required: bool) -> i32 {
        Self::timeout_ms(self.listen_behind, required)
    }

    fn connect_timeout_ms(&self, required: bool) -> i32 {
        Self::timeout_ms(self.connect_behind, required)
    }
}

/// A timeout of the open as pico reads it: none stated is `unstated`; one stated is a decimal
/// 32-bit integer, a sign before it or none, as `_z_str_parse_i32` reads it
/// (`vendor/zenoh-pico/src/utils/string.c` @ `bool _z_str_parse_i32(const char *s, int32_t *out) {`),
/// and at least `-1` (`vendor/zenoh-pico/src/net/session.c` @
/// `return (timeout_ms >= -1) ? _Z_RES_OK : _Z_ERR_CONFIG_INVALID_VALUE;`).
#[cfg(any(test, feature = "unstable-api"))]
fn open_timeout(stated: Option<&str>, unstated: i32) -> Result<i32, ZResult> {
    match stated.map_or(Some(unstated), |text| {
        wz_session_core::integer_text::read_i32(text)
    }) {
        Some(ms) if ms >= -1 => Ok(ms),
        _ => Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE),
    }
}

/// What two flags of a config state of its session, which zenoh-pico's config carries and no open of
/// it reads: a program that states one is given what it states.
struct SessionFlags {
    /// Whether an open with no locator scouts for a node (`Z_CONFIG_MULTICAST_SCOUTING_KEY`).
    /// `z_scout` is a program's own ask and scouts either way.
    scouting: bool,
    /// Whether a put or a delete that states no time carries the session's
    /// (`Z_CONFIG_ADD_TIMESTAMP_KEY`), as zenoh's session stamps it (`zenoh/src/api/session.rs` @
    /// `let timestamp = timestamp.or_else(|| self.0.runtime.new_timestamp());`). A reply carries
    /// the time its queryable states alone, as zenoh's does.
    stamps: bool,
}

impl SessionFlags {
    /// The flags of `cfg`, zenoh-pico's defaults where it states none; refused where one is
    /// neither `true` nor `false`.
    fn of(cfg: &ConfigState) -> Result<Self, ZResult> {
        use crate::config::{ADD_TIMESTAMP_KEY, MULTICAST_SCOUTING_KEY};
        const { assert!(MULTICAST_SCOUTING_KEY < ADD_TIMESTAMP_KEY) };
        // Most configs state neither, and one question tells it.
        if !cfg
            .entries
            .holds_any::<MULTICAST_SCOUTING_KEY, ADD_TIMESTAMP_KEY>()
        {
            return Ok(Self {
                scouting: true,
                stamps: false,
            });
        }
        cold_path();
        Ok(Self {
            scouting: open_flag(cfg.get(MULTICAST_SCOUTING_KEY), true)?,
            stamps: open_flag(cfg.get(ADD_TIMESTAMP_KEY), false)?,
        })
    }
}

/// A flag of the open as pico reads it: none stated is `default`, and a stated one is `true` or
/// `false` exactly (`vendor/zenoh-pico/src/utils/string.c` @
/// `bool _z_str_parse_bool(const char *s, bool *out) {`).
pub(crate) fn open_flag(stated: Option<&str>, default: bool) -> Result<bool, ZResult> {
    match stated {
        None => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(_) => Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE),
    }
}

/// Refuse the open for an endpoint its reading refuses ([`ReadEndpoints::refused`]), whatever else
/// the config lists and whether the open goes on past an endpoint it could not open: no try makes
/// that text an endpoint this build opens. zenoh-pico passes over it while another is left
/// (`vendor/zenoh-pico/src/net/session.c` @ `peer->_state = _Z_PENDING_PEER_STATE_FAILED;`), so its
/// program never learns that its config names a link the session does not have: the cell
/// `z_open 0 scene-an-endpoint-that-is-no-address-among-others`. A config that names that endpoint
/// alone is answered with zenoh-pico's code, and with that code still where zenoh-pico is told to go on
/// past a listener: the cell `z_open 0 scene-an-endpoint-no-link-opens-told-to-go-on`. An endpoint read and not reached is the engine's to go
/// on past ([`OpenPersistence`]).
///
/// A config that states more to dial than the region holds rows for is refused here, as a value of
/// the config the build does not take, before the open drops one.
///
/// What a peer states beside the `group` it joins ([`group_opened`]) is opened beside it, as zenoh's
/// peer opens each of its endpoints (`zenoh/src/net/runtime/orchestrator.rs` @
/// `async fn start_peer(&self) -> ZResult<()> {`), and refuses the open of a build whose session
/// holds a group alone. zenoh-pico answers success and dials none of it: a session of a group takes
/// no other peer (`vendor/zenoh-pico/src/transport/manager.c` @
/// `z_result_t _z_new_peer(_z_transport_t *zt, const _z_id_t *session_id, const _z_string_t *locator,`).
/// A client's connect locators are alternatives, the first of them the group it joins, so nothing
/// is opened after it.
fn judged_endpoints(
    group: Option<&str>,
    whatami: WhatAmI,
    endpoints: &mut ReadEndpoints<'_>,
) -> Result<(), OpenRefused> {
    if let Some(code) = endpoints.refused {
        cold_path();
        return Err(OpenRefused::Endpoint(code));
    }
    if group.is_some() {
        // Only under `connect-joins-group` does a client join one: a config that listens is a
        // peer's.
        if cfg!(feature = "connect-joins-group") && whatami == WhatAmI::Client {
            endpoints.open_nothing();
        } else if !GROUP_HOLDS_LINKS
            && (endpoints.dialled.count != 0 || !endpoints.listens.is_empty())
        {
            cold_path();
            wz_session_core::diag_warn!(
                "z_open: the config names a locator beside the group it joins, \
                 and this build opens a group alone"
            );
            return Err(OpenRefused::BesideGroup);
        }
    }
    if endpoints.dialled.count > OPEN_DIALS {
        cold_path();
        return Err(OpenRefused::Endpoint(
            crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        ));
    }
    Ok(())
}

/// Whether a session of this build holds the links it dials and listens on beside the group its
/// keys name: the engine holds the two (`multicast-beside-unicast`), and the open lays the session
/// out from its config, as no region the build lays out ahead is of both.
pub(crate) const GROUP_HOLDS_LINKS: bool = cfg!(all(
    feature = "multicast-beside-unicast",
    wz_config_lays_out
));

/// Read [`OpenConfig`] off `cfg`, refusing a mode pico refuses.
///
/// The dial role's whatami is the config's mode, as pico's `_z_config_get_mode` reads it: none or
/// `client` opens a client, `peer` a peer, and any other value, `router` among them, is refused
/// with `_Z_ERR_CONFIG_INVALID_MODE` (`vendor/zenoh-pico/src/net/session.c` @
/// `ret = _Z_ERR_CONFIG_INVALID_MODE;`): pico has no router role. A config with a listen locator
/// is a peer whatever its mode said, because pico writes `peer` over the mode before it reads it
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `_zp_config_insert(config, Z_CONFIG_MODE_KEY, Z_CONFIG_MODE_PEER);`), so its mode is never
/// refused.
pub(crate) fn open_config(cfg: &ConfigState) -> Result<OpenConfig<'_>, ZResult> {
    // Every connect locator, in the order pico's open reads them
    // (`vendor/zenoh-pico/src/net/session.c` @
    // `_Z_RETURN_IF_ERR(_z_config_get_all(config, connect_locators, Z_CONFIG_CONNECT_KEY));`),
    // then the listen locator, the order the engine is handed them in: the one reading of them,
    // which the open hands the engine where the config holds them.
    let connect = cfg.values(Z_CONFIG_CONNECT_KEY);
    let listen = cfg.values(Z_CONFIG_LISTEN_KEY).first();
    let dial_whatami = match cfg.get(Z_CONFIG_MODE_KEY) {
        _ if listen.is_some() => WhatAmI::Peer,
        None | Some("client") => WhatAmI::Client,
        Some("peer") => WhatAmI::Peer,
        Some(_) => return Err(crate::result::Z_ERR_CONFIG_INVALID_MODE),
    };
    // A client build links no reading of a listener.
    let link = if cfg!(feature = "peer") {
        listen.and_then(listened_link)
    } else {
        None
    };
    #[cfg(all(feature = "app-transport", not(feature = "udp-listen")))]
    let udp_carried = cfg.transport.is_some() && {
        #[cfg(not(feature = "listen-set"))]
        let carried = listen.is_some_and(|listen| rides_transport(cfg, listen));
        #[cfg(feature = "listen-set")]
        let carried = cfg
            .values(Z_CONFIG_LISTEN_KEY)
            .iter()
            .filter(|listen| read_endpoint(listen).scheme == wz_session_core::endpoint::Scheme::Udp)
            .all(|listen| rides_transport(cfg, listen));
        carried
    };
    Ok(OpenConfig {
        connect,
        #[cfg(feature = "peer")]
        dials: connect.count(),
        listen,
        link,
        listens: if cfg!(feature = "peer") {
            cfg.values(Z_CONFIG_LISTEN_KEY).count()
        } else {
            0
        },
        #[cfg(feature = "listen-set")]
        listen_list: cfg.values(Z_CONFIG_LISTEN_KEY),
        dial_whatami,
        zid: cfg.get(Z_CONFIG_SESSION_ZID_KEY),
        #[cfg(all(feature = "app-transport", not(feature = "udp-listen")))]
        udp_carried,
    })
}

#[cfg(test)]
mod open_persistence_tests {
    use super::{
        open_flag, open_persistence, open_timeout, opening_policy, ConfigState, OpenPersistence,
        WhatAmI,
    };
    use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
    // The locators' tests read `tcp/` locators, which only a build with the link takes.
    #[cfg(feature = "link-tcp")]
    use super::{
        group_opened, joins, judged_endpoints, listened_link, open_config, OpenConfig, OpenRefused,
        ReadEndpoints, ZResult, GROUP_HOLDS_LINKS, OPEN_DIALS, Z_CONFIG_CONNECT_KEY,
        Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY,
    };
    #[cfg(feature = "link-tcp")]
    use crate::endpoint::checked_endpoint;

    #[cfg(feature = "link-tcp")]
    const GOOD: &str = "tcp/127.0.0.1:7447";
    #[cfg(all(feature = "link-tcp", feature = "peer"))]
    const ALSO_GOOD: &str = "tcp/127.0.0.1:7448";
    /// A scheme no build has a link for.
    #[cfg(feature = "link-tcp")]
    const UNKNOWN: &str = "vsock/2:7447";
    /// A config pair pico's reading refuses.
    #[cfg(feature = "link-tcp")]
    const UNREAD: &str = "tcp/127.0.0.1:7447#tout";
    #[cfg(feature = "link-tcp")]
    const GROUP: &str = "udp/224.0.0.224:7447#iface=lo";

    /// An open told to go on past every locator it cannot open.
    const PASSING: OpenPersistence = OpenPersistence {
        listen_timeout_ms: 0,
        listen_exit_on_failure: false,
        connect_timeout_ms: 0,
        connect_exit_on_failure: false,
    };
    /// An open told to fail on each.
    #[cfg(feature = "device-requires")]
    const EXITING: OpenPersistence = OpenPersistence {
        listen_exit_on_failure: true,
        connect_exit_on_failure: true,
        ..PASSING
    };

    /// The engine reads each timeout as a retry, `0` once, a positive one for that long and `-1`
    /// without end, and each flag as whether the open fails. Turned red by a timeout read as
    /// another retry (`open_retry`) or a flag moved to the other kind of endpoint.
    #[test]
    fn the_engine_reads_each_timeout_as_a_retry_and_each_flag_as_a_requirement() {
        use wz_capi_coop::OpenRetry;
        let read = OpenPersistence {
            listen_timeout_ms: -1,
            listen_exit_on_failure: false,
            connect_timeout_ms: 2_500,
            connect_exit_on_failure: true,
        }
        .engine();
        assert_eq!(
            read,
            wz_capi_coop::OpenPersistence {
                connect: OpenRetry::For { ms: 2_500 },
                connect_required: true,
                listen: OpenRetry::Endless,
                listen_required: false,
                connect_pace: wz_capi_coop::PaceRule::PICO,
                listen_pace: wz_capi_coop::PaceRule::PICO,
            }
        );
        let once = PASSING.engine();
        assert_eq!(
            (once.connect, once.listen),
            (OpenRetry::Once, OpenRetry::Once)
        );
        assert!(!once.connect_required && !once.listen_required);
        assert_eq!(
            open_persistence(&ConfigState::default(), WhatAmI::Peer, &opening_policy())
                .map(|read| read.engine()),
            Ok(wz_capi_coop::OpenPersistence::default()),
            "pico's defaults for a peer are the engine's"
        );
    }

    fn config(entries: &[(u8, &str)]) -> ConfigState {
        let mut cfg = ConfigState::default();
        for (key, value) in entries {
            assert_eq!(cfg.insert(*key, value), crate::result::Z_OK);
        }
        cfg
    }

    /// The endpoints of `open`, read as the open reads them where it joins no group it connects to.
    #[cfg(feature = "link-tcp")]
    pub(super) fn endpoints_of<'a>(open: &OpenConfig<'a>, port_zero: bool) -> ReadEndpoints<'a> {
        let group = opened_group(open.listen, open.connect, &opening_policy());
        let mut read = ReadEndpoints::unread();
        read.fill(open, group, port_zero);
        read
    }

    /// [`group_opened`] of a listen locator read here.
    #[cfg(feature = "link-tcp")]
    fn opened_group<'a>(
        listen: Option<&'a str>,
        connect: crate::config::KeyValues<'a>,
        policy: &super::SessionPolicy,
    ) -> Option<&'a str> {
        let joined = listen.is_some_and(|endpoint| joins(listened_link(endpoint)));
        group_opened(listen, joined, connect, policy)
    }

    #[cfg(feature = "link-tcp")]
    fn code(endpoint: &str) -> ZResult {
        checked_endpoint(endpoint).expect_err("the reading refuses it")
    }

    /// What the open answers of the endpoints `entries` list, before it opens one.
    #[cfg(feature = "link-tcp")]
    fn judged(entries: &[(u8, &str)]) -> Result<(), ZResult> {
        left_to_dial(&config(entries)).map(|_| ())
    }

    /// The connect locators of `cfg` the judgement leaves to dial, as the open hands them to the
    /// engine, and the count it hands beside them, or the code it refuses them with.
    #[cfg(feature = "link-tcp")]
    fn left_to_dial(
        cfg: &ConfigState,
    ) -> Result<(Vec<&str>, wz_capi_coop::open_source::Counted), ZResult> {
        let open = open_config(cfg).expect("a mode pico takes");
        let mut read = endpoints_of(&open, false);
        judged_endpoints(
            opened_group(open.listen, open.connect, &opening_policy()),
            open.dial_whatami,
            &mut read,
        )
        .map_err(OpenRefused::code)?;
        Ok((texts(&read), read.dialled))
    }

    /// The connect locators `read` took, in the order they are dialled, as their rows hold them.
    #[cfg(feature = "link-tcp")]
    fn texts<'a>(read: &ReadEndpoints<'a>) -> Vec<&'a str> {
        read.dials.iter().map(|row| row.written()).collect()
    }

    /// The connect locators `cfg` leaves its open, read beside the listener it states or none.
    #[cfg(feature = "link-tcp")]
    fn dialled(cfg: &ConfigState) -> Vec<&str> {
        let open = open_config(cfg).expect("a mode pico takes");
        texts(&endpoints_of(&open, false))
    }

    /// The open writes a view of each connect locator in the order it dials them; as many as the
    /// region holds rows for are taken, and one more refuses the open. Turned red by an order other
    /// than the config's, or a locator past the rows dropped.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_open_views_the_locators_it_dials_and_refuses_one_past_the_rows() {
        let texts: Vec<String> = (0..=OPEN_DIALS)
            .map(|at| format!("tcp/10.0.0.{at}:7447"))
            .collect();
        let entries: Vec<(u8, &str)> = texts
            .iter()
            .map(|text| (Z_CONFIG_CONNECT_KEY, text.as_str()))
            .collect();
        let cfg = config(&entries[..OPEN_DIALS]);
        let (views, dials) = left_to_dial(&cfg).expect("a row for each");
        let dialled: Vec<&str> = texts[..OPEN_DIALS]
            .iter()
            .rev()
            .map(String::as_str)
            .collect();
        assert_eq!(views, dialled);
        assert_eq!((dials.count, dials.udp), (OPEN_DIALS, 0));
        assert_eq!(
            left_to_dial(&config(&entries)),
            Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE),
            "one past the rows"
        );
    }

    /// What a config states to dial beside the group it listens on is left to dial where the build's
    /// session holds the two, and refuses the open by its own code where it holds a group alone. The
    /// CONTROLS are the group alone, and the group stated to connect to as well, which is joined and
    /// no endpoint dialled. Turned red by an open that answers success and dials none of it, as
    /// zenoh-pico's does.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn what_is_dialled_beside_a_listened_group_is_opened_or_refused() {
        let listens = (Z_CONFIG_LISTEN_KEY, GROUP);
        for entries in [&[listens][..], &[listens, (Z_CONFIG_CONNECT_KEY, GROUP)]] {
            let cfg = config(entries);
            let (views, dials) = left_to_dial(&cfg).expect("CONTROL: the group opens");
            assert_eq!((views.len(), dials.count), (0, 0), "{entries:?}");
        }
        let cfg = config(&[listens, (Z_CONFIG_CONNECT_KEY, GOOD)]);
        let left = left_to_dial(&cfg).map(|(views, dials)| (views, dials.count));
        if GROUP_HOLDS_LINKS {
            assert_eq!(left, Ok((vec![GOOD], 1)));
        } else {
            assert_eq!(left, Err(crate::result::ZEXT_ERR_UNSUPPORTED));
        }
    }

    /// A timeout is a 32-bit integer, a sign before it or not, and at least `-1`; none stated is
    /// the default it is read with, which a stated one replaces. Turned red by a reading that takes
    /// another form or a value below `-1`, or a default read past a stated value.
    #[test]
    fn a_timeout_is_read_as_pico_reads_it() {
        assert_eq!(open_timeout(None, 0), Ok(0));
        assert_eq!(open_timeout(None, -1), Ok(-1));
        for (text, ms) in [("-1", -1), ("0", 0), ("+5", 5), ("2147483647", i32::MAX)] {
            assert_eq!(open_timeout(Some(text), -1), Ok(ms), "{text}");
        }
        for text in ["-2", "", "x", "1.5", " 5", "2147483648"] {
            assert_eq!(
                open_timeout(Some(text), 0),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{text}"
            );
        }
    }

    /// A flag is `true` or `false` exactly; none stated is its default. Turned red by a reading
    /// that takes another spelling.
    #[test]
    fn a_flag_is_read_as_pico_reads_it() {
        assert_eq!(open_flag(None, true), Ok(true));
        assert_eq!(open_flag(None, false), Ok(false));
        assert_eq!(open_flag(Some("true"), false), Ok(true));
        assert_eq!(open_flag(Some("false"), true), Ok(false));
        for text in ["True", "1", "", "yes"] {
            assert_eq!(
                open_flag(Some(text), true),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{text}"
            );
        }
    }

    /// With nothing stated a session tries each locator once, fails on a listener it cannot
    /// open, and a client fails on a dial a peer goes on past. Turned red by a default of another
    /// role's, or by a timeout other than `0`.
    #[test]
    fn nothing_stated_is_the_roles_defaults() {
        let client = open_persistence(&ConfigState::default(), WhatAmI::Client, &opening_policy());
        assert_eq!(
            client,
            Ok(OpenPersistence {
                listen_exit_on_failure: true,
                connect_exit_on_failure: true,
                ..PASSING
            })
        );
        let peer = open_persistence(&ConfigState::default(), WhatAmI::Peer, &opening_policy());
        assert_eq!(
            peer,
            Ok(OpenPersistence {
                listen_exit_on_failure: true,
                ..PASSING
            })
        );
    }

    /// A peer under `listen-in-background` that states no open key requires neither its listeners
    /// nor its endpoints and tries both again without end, where under pico's policy it tries each
    /// once and requires its listeners; a client's keys mean the same under both. A stated key is
    /// read as stated, the one beside it keeping its meaning: one stated required is tried once
    /// where no timeout is. Turned red by the listen keys or the connect keys read past the policy
    /// (`UnstatedKeys`), by a client given the peer's meaning, by a default read over a stated `0`,
    /// or by a required locator tried without end.
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_peer_starting_alone_tries_all_it_names_without_end_where_nothing_is_stated() {
        use super::SessionPolicy;
        use wz_session_core::policy::ListenInBackground;
        let pico = opening_policy();
        const BEHIND: OpenPersistence = OpenPersistence {
            listen_timeout_ms: -1,
            listen_exit_on_failure: false,
            connect_timeout_ms: -1,
            connect_exit_on_failure: false,
        };
        let mut alone = opening_policy();
        alone
            .select_listen_in_background(ListenInBackground::On)
            .expect("a build with the policy holds on");
        let connect = |cfg: &ConfigState, whatami, policy: &SessionPolicy| {
            open_persistence(cfg, whatami, policy).map(|read| read.connect_timeout_ms)
        };
        let nothing = ConfigState::default();
        assert_eq!(
            connect(&nothing, WhatAmI::Peer, &pico),
            Ok(0),
            "CONTROL: pico's peer"
        );
        assert_eq!(connect(&nothing, WhatAmI::Peer, &alone), Ok(-1));
        assert_eq!(
            open_persistence(&nothing, WhatAmI::Peer, &alone).map(|read| read.engine().connect),
            Ok(wz_capi_coop::OpenRetry::Endless)
        );
        assert_eq!(connect(&nothing, WhatAmI::Client, &alone), Ok(0));
        let read = |cfg: &ConfigState, whatami, policy: &SessionPolicy| {
            open_persistence(cfg, whatami, policy)
        };
        assert_eq!(read(&nothing, WhatAmI::Peer, &alone), Ok(BEHIND));
        assert_eq!(
            read(&nothing, WhatAmI::Client, &alone),
            read(&nothing, WhatAmI::Client, &pico),
            "a client's keys mean what they do under pico's policy"
        );
        #[cfg(feature = "unstable-api")]
        {
            use crate::config::{
                Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY,
                Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, Z_CONFIG_LISTEN_TIMEOUT_KEY,
            };
            for (stated, expected) in [
                (
                    (Z_CONFIG_CONNECT_TIMEOUT_KEY, "0"),
                    OpenPersistence {
                        connect_timeout_ms: 0,
                        ..BEHIND
                    },
                ),
                (
                    (Z_CONFIG_LISTEN_TIMEOUT_KEY, "0"),
                    OpenPersistence {
                        listen_timeout_ms: 0,
                        ..BEHIND
                    },
                ),
                (
                    (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, "true"),
                    OpenPersistence {
                        connect_timeout_ms: 0,
                        connect_exit_on_failure: true,
                        ..BEHIND
                    },
                ),
                (
                    (Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, "true"),
                    OpenPersistence {
                        listen_timeout_ms: 0,
                        listen_exit_on_failure: true,
                        ..BEHIND
                    },
                ),
            ] {
                assert_eq!(
                    read(&config(&[stated]), WhatAmI::Peer, &alone),
                    Ok(expected),
                    "{stated:?}"
                );
            }
        }
    }

    /// A session whose open leaves its dials to its first step (`link-activation`) and that states no
    /// connect key dials without end and requires no node, a client as a peer, its listen keys
    /// meaning what they do under pico's policy. A stated key is read as stated: a time as that
    /// time, and a node stated required is dialled once where no time is. The CONTROL is the open
    /// that waits, whose client dials once and fails. Turned red by the connect keys read past the
    /// policy (`UnstatedKeys`), or by a required node dialled without end.
    #[cfg(feature = "config-policy")]
    #[test]
    fn a_session_whose_open_leaves_its_dials_dials_without_end_where_nothing_is_stated() {
        use wz_session_core::policy::LinkActivation;

        let nothing = ConfigState::default();
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            let waits = open_persistence(&nothing, whatami, &opening_policy())
                .expect("nothing stated is read");
            assert_eq!(waits.connect_timeout_ms, 0, "CONTROL: {whatami:?}");
            assert_eq!(
                waits.connect_exit_on_failure,
                whatami == WhatAmI::Client,
                "CONTROL: {whatami:?}"
            );
            for activation in [LinkActivation::AtFirstRun, LinkActivation::DialsAtFirstRun] {
                let mut policy = opening_policy();
                policy
                    .select_link_activation(activation)
                    .expect("the test build's domain holds every value");
                let unstated = OpenPersistence {
                    connect_timeout_ms: -1,
                    connect_exit_on_failure: false,
                    ..waits
                };
                let read = |cfg: &ConfigState| open_persistence(cfg, whatami, &policy);
                assert_eq!(read(&nothing), Ok(unstated), "{whatami:?} {activation:?}");
                #[cfg(feature = "unstable-api")]
                {
                    use crate::config::{
                        Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY,
                    };
                    for (stated, connect_timeout_ms, connect_exit_on_failure) in [
                        ((Z_CONFIG_CONNECT_TIMEOUT_KEY, "0"), 0, false),
                        ((Z_CONFIG_CONNECT_TIMEOUT_KEY, "250"), 250, false),
                        ((Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, "true"), 0, true),
                        ((Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, "false"), -1, false),
                    ] {
                        assert_eq!(
                            read(&config(&[stated])),
                            Ok(OpenPersistence {
                                connect_timeout_ms,
                                connect_exit_on_failure,
                                ..waits
                            }),
                            "{whatami:?} {activation:?} {stated:?}"
                        );
                    }
                }
            }
        }
    }

    /// A session the application drives dials without end where it states no connect key, a client as
    /// a peer: its open returns with the dial under way, whatever `link-activation` says. The CONTROL
    /// is the same config of a session the library drives. Turned red by the meaning of the keys read
    /// off `link-activation` alone (`waits_for_links`).
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    #[test]
    fn a_session_the_application_drives_dials_without_end_where_nothing_is_stated() {
        let driven = ConfigState {
            drive: crate::drive_mode::Drive::Application,
            ..ConfigState::default()
        };
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            let read = |cfg: &ConfigState| {
                open_persistence(cfg, whatami, &opening_policy())
                    .map(|read| (read.connect_timeout_ms, read.connect_exit_on_failure))
            };
            assert_eq!(
                read(&ConfigState::default()),
                Ok((0, whatami == WhatAmI::Client)),
                "CONTROL: {whatami:?}"
            );
            assert_eq!(read(&driven), Ok((-1, false)), "{whatami:?}");
        }
    }

    /// The four keys are read with the unstable API, and a value pico refuses is refused. Turned
    /// red by a key read under another's number, or a refused value let through.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn the_stated_keys_are_read_with_the_unstable_api() {
        use crate::config::{
            Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY,
            Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, Z_CONFIG_LISTEN_TIMEOUT_KEY,
        };
        let stated = [
            (Z_CONFIG_LISTEN_TIMEOUT_KEY, "250"),
            (Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, "false"),
            (Z_CONFIG_CONNECT_TIMEOUT_KEY, "-1"),
            (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, "true"),
        ];
        assert_eq!(
            open_persistence(&config(&stated), WhatAmI::Peer, &opening_policy()),
            Ok(OpenPersistence {
                listen_timeout_ms: 250,
                listen_exit_on_failure: false,
                connect_timeout_ms: -1,
                connect_exit_on_failure: true,
            })
        );
        for refused in [
            (Z_CONFIG_LISTEN_TIMEOUT_KEY, "-2"),
            (Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, "no"),
            (Z_CONFIG_CONNECT_TIMEOUT_KEY, "soon"),
            (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, "TRUE"),
        ] {
            assert_eq!(
                open_persistence(&config(&[refused]), WhatAmI::Client, &opening_policy()),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{refused:?}"
            );
        }
    }

    /// Without the unstable API pico reads none of the keys, so what they state is the defaults.
    /// Turned red by a key read in a build without it.
    #[cfg(not(feature = "unstable-api"))]
    #[test]
    fn the_stated_keys_are_not_read_without_the_unstable_api() {
        let stated = [(0x57, "-2"), (0x58, "no"), (0x59, "250"), (0x5A, "false")];
        assert_eq!(
            open_persistence(&config(&stated), WhatAmI::Peer, &opening_policy()),
            open_persistence(&ConfigState::default(), WhatAmI::Peer, &opening_policy())
        );
    }

    /// Beside a listener or a group a connect locator is taken only where pico's socket path takes
    /// it, a `tcp/` or a `tls/` one, and another refuses the open with pico's code for a scheme it
    /// has no link for; with no listener the open's link path dials a `udp/` one. The group the
    /// session joins, listed to connect to as well, is no endpoint of its own. Turned red by a peer
    /// beside a listener taking a link pico's socket path has no arm for.
    #[test]
    #[cfg(all(feature = "link-tcp", feature = "link-udp", feature = "peer"))]
    fn a_connect_locator_beside_a_listener_is_taken_by_picos_socket_path() {
        const UDP: (u8, &str) = (Z_CONFIG_CONNECT_KEY, "udp/127.0.0.1:7449");
        const DIAL: (u8, &str) = (Z_CONFIG_CONNECT_KEY, GOOD);
        let refused = Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
        let listen = (Z_CONFIG_LISTEN_KEY, ALSO_GOOD);
        assert_eq!(judged(&[listen, DIAL]), Ok(()), "CONTROL: a `tcp/` one");
        assert_eq!(judged(&[listen, DIAL, UDP]), refused);
        assert_eq!(judged(&[DIAL]), Ok(()));
        assert_eq!(
            judged(&[UDP]),
            Ok(()),
            "CONTROL: the link path dials it alone"
        );
        #[cfg(feature = "multicast-transport")]
        {
            let group = (Z_CONFIG_LISTEN_KEY, GROUP);
            let held = if GROUP_HOLDS_LINKS {
                Ok(())
            } else {
                Err(crate::result::ZEXT_ERR_UNSUPPORTED)
            };
            assert_eq!(judged(&[group, DIAL]), held, "beside a group");
            assert_eq!(judged(&[group, UDP]), refused, "beside a group");
            assert_eq!(judged(&[group, (Z_CONFIG_CONNECT_KEY, GROUP)]), Ok(()));
        }
    }

    /// An endpoint the reading refuses refuses the open with its code wherever the config lists it
    /// and whichever role opens, and of several the first read is answered, the listen locator
    /// before the connect locators and the last inserted first among those. Turned red by an open
    /// that goes on to the others, or answers another's code.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn an_endpoint_the_reading_refuses_refuses_the_open_among_others() {
        let dial = |endpoint| (Z_CONFIG_CONNECT_KEY, endpoint);
        assert_ne!(
            code(UNREAD),
            code(UNKNOWN),
            "CONTROL: two codes to tell apart"
        );
        assert_eq!(judged(&[dial(GOOD)]), Ok(()), "CONTROL");
        for refused in [UNKNOWN, UNREAD] {
            for entries in [[GOOD, refused], [refused, GOOD]] {
                let mut entries = entries.map(dial).to_vec();
                assert_eq!(judged(&entries), Err(code(refused)), "a client {entries:?}");
                entries.push((Z_CONFIG_MODE_KEY, "peer"));
                #[cfg(feature = "peer")]
                assert_eq!(judged(&entries), Err(code(refused)), "a peer {entries:?}");
            }
        }
        assert_eq!(judged(&[dial(UNKNOWN), dial(UNREAD)]), Err(code(UNREAD)));
        assert_eq!(judged(&[dial(UNREAD), dial(UNKNOWN)]), Err(code(UNKNOWN)));
        #[cfg(feature = "peer")]
        {
            let listen = |endpoint| (Z_CONFIG_LISTEN_KEY, endpoint);
            assert_eq!(judged(&[listen(ALSO_GOOD), dial(GOOD)]), Ok(()), "CONTROL");
            assert_eq!(
                judged(&[listen(ALSO_GOOD), dial(GOOD), dial(UNKNOWN)]),
                Err(code(UNKNOWN)),
                "beside a listener"
            );
            assert_eq!(judged(&[listen(UNKNOWN), dial(GOOD)]), Err(code(UNKNOWN)));
            assert_eq!(judged(&[listen(UNREAD), dial(UNKNOWN)]), Err(code(UNREAD)));
        }
    }

    /// A listen locator on port 0 names no link at zenoh-pico's own `listen-port-zero`, as pico's
    /// listen has none for it, and refuses the open. Turned red by a listener on port 0 taken at the policy's default.
    #[test]
    #[cfg(all(feature = "link-tcp", feature = "peer"))]
    fn a_listener_on_port_0_names_no_link_at_picos_value() {
        if super::SessionPolicy::defaults().listen_port_zero() {
            return;
        }
        assert_eq!(
            judged(&[(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:0")]),
            Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        );
        assert_eq!(
            judged(&[(Z_CONFIG_LISTEN_KEY, ALSO_GOOD)]),
            Ok(()),
            "CONTROL: a port pico's listen takes"
        );
    }

    /// A session whose config states `listen-port-zero` on listens on port 0, as zenoh binds a
    /// port the system chooses, and a port 0 written otherwise than as digits is refused still.
    /// Turned red by the policy read of a dial, or not read of the listener.
    #[test]
    #[cfg(all(feature = "link-tcp", feature = "config-policy"))]
    fn a_session_whose_policy_takes_port_0_listens_on_it() {
        use wz_session_core::policy::ListenPortZero;
        use wz_session_core::policy_binding::PolicyValue;
        if !ListenPortZero::DOMAIN.contains(ListenPortZero::On) {
            return;
        }
        let judged_on = |listen: &str| {
            let mut cfg = config(&[(Z_CONFIG_LISTEN_KEY, listen)]);
            cfg.policies
                .state_policy(b"listen-port-zero", b"on")
                .expect("a policy of the build at a value of its domain");
            let open = open_config(&cfg).expect("a mode pico takes");
            let policy = cfg.policies.policy();
            let policy = policy.get();
            let mut read = endpoints_of(&open, policy.listen_port_zero());
            judged_endpoints(None, open.dial_whatami, &mut read).map_err(OpenRefused::code)?;
            Ok::<_, ZResult>(!read.listens.is_empty())
        };
        assert_eq!(judged_on("tcp/127.0.0.1:0"), Ok(true));
        assert_eq!(
            judged_on("tcp/127.0.0.1:+0"),
            Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        );
    }

    /// A session joins no group it connects to unless its policy says so, as pico's connect opens
    /// no multicast link: a group's locator to connect to is one more endpoint the open dials, and
    /// the listen locator alone names a group. Turned red by a group read off the connect locators
    /// under the policy off.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_group_to_connect_to_is_dialled_unless_the_policy_joins_it() {
        let cfg = config(&[
            (Z_CONFIG_CONNECT_KEY, GROUP),
            (Z_CONFIG_CONNECT_KEY, UNKNOWN),
        ]);
        let connect = cfg.values(Z_CONFIG_CONNECT_KEY);
        let off = opening_policy();
        assert_eq!(
            opened_group(Some(GROUP), connect, &off),
            Some(GROUP),
            "CONTROL"
        );
        assert_eq!(opened_group(None, connect, &off), None);
        assert_eq!(opened_group(Some(UNKNOWN), connect, &off), None);
        assert_eq!(
            dialled(&cfg).contains(&GROUP),
            cfg!(feature = "link-udp"),
            "the group's locator is dialled where the build has pico's unicast UDP link"
        );
    }

    /// Under `connect-joins-group` on, the group a session joins is its first connect locator where
    /// it names one, and none past a unicast locator or beside a unicast listener; the reading
    /// judges that group as no endpoint to dial. Turned red by a group read of a later locator, or
    /// by a `reth/` group judged as a dial, which no link of the build opens.
    #[test]
    #[cfg(all(feature = "link-tcp", feature = "connect-joins-group"))]
    fn the_group_to_connect_to_is_the_first_connect_locator() {
        let on = crate::session::joining_policy();
        // The last inserted is tried first.
        let first = config(&[(Z_CONFIG_CONNECT_KEY, GOOD), (Z_CONFIG_CONNECT_KEY, GROUP)]);
        let first = first.values(Z_CONFIG_CONNECT_KEY);
        assert_eq!(opened_group(None, first, &on), Some(GROUP));
        assert_eq!(opened_group(Some(GOOD), first, &on), None);
        let joined = "udp/224.0.0.225:7447#iface=lo";
        assert_eq!(opened_group(Some(joined), first, &on), Some(joined));
        let later = config(&[(Z_CONFIG_CONNECT_KEY, GROUP), (Z_CONFIG_CONNECT_KEY, GOOD)]);
        let later = later.values(Z_CONFIG_CONNECT_KEY);
        assert_eq!(opened_group(None, later, &on), None);
        // The rest are a client's alternatives, which the group it joined leaves unopened, and a
        // peer's peers, each opened beside the group or refused with it.
        for (mode, left) in [
            ("client", Ok(0)),
            (
                "peer",
                if GROUP_HOLDS_LINKS {
                    Ok(1)
                } else {
                    Err(OpenRefused::BesideGroup)
                },
            ),
        ] {
            let cfg = config(&[
                (Z_CONFIG_MODE_KEY, mode),
                (Z_CONFIG_CONNECT_KEY, GOOD),
                (Z_CONFIG_CONNECT_KEY, GROUP),
            ]);
            let open = open_config(&cfg).expect("a mode pico takes");
            let group = opened_group(None, open.connect, &on);
            let mut read = ReadEndpoints::unread();
            read.fill(&open, group, false);
            let judged = judged_endpoints(group, open.dial_whatami, &mut read);
            assert_eq!(judged.map(|()| read.dialled.count), left, "{mode}");
        }
        #[cfg(all(feature = "raweth-transport", target_os = "linux"))]
        {
            const RETH: &str = "reth/30:03:8c:c8:00:a2#iface=lo";
            let cfg = config(&[(Z_CONFIG_CONNECT_KEY, RETH)]);
            let open = open_config(&cfg).expect("a mode pico takes");
            let refused = |group| {
                let mut read = ReadEndpoints::unread();
                read.fill(&open, group, false);
                read.refused
            };
            assert_eq!(refused(None), Some(code(RETH)), "CONTROL: dialled");
            assert_eq!(refused(opened_group(None, open.connect, &on)), None);
        }
    }

    /// What the device must give for the open to succeed follows the flags: a dial where nothing
    /// is listened on or the peer is told to fail on it, a listener where it is told to or nothing
    /// is dialled. Turned red by a flag read for the other side.
    #[cfg(feature = "device-requires")]
    #[test]
    fn what_must_succeed_follows_the_flags() {
        assert_eq!(PASSING.must_succeed(false, true), (true, false));
        assert_eq!(PASSING.must_succeed(true, true), (false, false));
        assert_eq!(PASSING.must_succeed(true, false), (false, true));
        assert_eq!(EXITING.must_succeed(true, true), (true, true));
    }

    /// The open listens on the locator its reading takes, and is refused for one it refuses whatever
    /// the config says of a listener that does not open: that flag is for one that was tried. Turned
    /// red by a reading that answers none where it takes one, or reads the flag for a text.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_reading_answers_whether_the_open_listens_on_its_locator() {
        let listened = |entries: &[(u8, &str)]| {
            let cfg = config(entries);
            let mut stated = crate::config_limits::Stated::OPENING;
            let open = open_config(&cfg);
            let mut endpoints = ReadEndpoints::unread();
            super::read_open(&cfg, &open, &mut endpoints, stated.at()).map(|reading| {
                (
                    reading.group.is_some(),
                    !reading.endpoints.listens.is_empty(),
                )
            })
        };
        assert_eq!(
            listened(&[(Z_CONFIG_LISTEN_KEY, ALSO_GOOD)]),
            Ok((false, true))
        );
        // The flag of a listener that does not open is a key of the unstable API.
        #[cfg(feature = "unstable-api")]
        assert_eq!(
            listened(&[
                (Z_CONFIG_LISTEN_KEY, UNKNOWN),
                (crate::config::Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, "false"),
                (Z_CONFIG_CONNECT_KEY, GOOD),
            ]),
            Err(super::OpenRefused::Endpoint(code(UNKNOWN))),
            "told to go on"
        );
        assert_eq!(
            listened(&[(Z_CONFIG_CONNECT_KEY, GOOD)]),
            Ok((false, false)),
            "none stated"
        );
    }

    /// A second listen locator is refused, and a key of the listen key's bucket held before the one
    /// or after it is none. Turned red by a listen key read as its last value alone, or by its
    /// bucket. A build with `listen-set` takes a list (`listen_set_open_tests`).
    #[cfg(all(feature = "peer", not(feature = "listen-set")))]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_second_listen_locator_is_refused() {
        // A key pico's open does not read, in the listen key's bucket.
        const MATE: u8 = 0x62;
        let mut stated = crate::config_limits::Stated::OPENING;
        let mut two = config(&[(Z_CONFIG_LISTEN_KEY, GOOD)]);
        assert_eq!(
            two.entries.push(Z_CONFIG_LISTEN_KEY, ALSO_GOOD),
            crate::result::Z_OK
        );
        let mut refused = |cfg: &ConfigState| {
            let mut endpoints = ReadEndpoints::unread();
            super::read_open(cfg, &open_config(cfg), &mut endpoints, stated.at()).err()
        };
        assert_eq!(refused(&two), Some(super::OpenRefused::Listens));
        let listen = (Z_CONFIG_LISTEN_KEY, ALSO_GOOD);
        for one in [[(MATE, "x"), listen], [listen, (MATE, "x")]] {
            assert_eq!(refused(&config(&one)), None, "{one:?}");
        }
    }
}

/// The open's reading of a listen list (`listen-set`): the addresses the document door writes, as
/// values of the listen key in the list's order.
#[cfg(all(test, feature = "listen-set", feature = "link-tcp"))]
mod listen_set_open_tests {
    use super::open_persistence_tests::endpoints_of;
    use super::{
        judged_endpoints, open_config, read_open, ConfigState, OpenRefused, ReadEndpoints, Side,
        Z_CONFIG_LISTEN_KEY,
    };
    use crate::result::Z_OK;
    use wz_session_core::caps;

    const FIRST: &str = "tcp/127.0.0.1:7447";
    const SECOND: &str = "tcp/127.0.0.1:7448";
    /// A config pair pico's reading refuses.
    const UNREAD: &str = "tcp/127.0.0.1:7449#tout";
    /// A key pico's open does not read, in the listen key's bucket.
    const MATE: u8 = 0x62;

    /// A config whose listen list is `listens`, in its order.
    fn listening(listens: &[&str]) -> ConfigState {
        let mut cfg = ConfigState::default();
        let values = listens.iter().map(|listen| (Z_CONFIG_LISTEN_KEY, *listen));
        assert_eq!(cfg.entries.insert_each(&values), Z_OK);
        cfg
    }

    /// What `z_open`'s reading of `cfg` refuses it with.
    fn refused(cfg: &ConfigState) -> Option<OpenRefused> {
        let mut stated = crate::config_limits::Stated::OPENING;
        read_open(
            cfg,
            &open_config(cfg),
            &mut ReadEndpoints::unread(),
            stated.at(),
        )
        .err()
    }

    /// Two listen addresses open in a build whose `MAX_LISTENS` admits them, each read in the
    /// list's order, and more addresses than it admits are refused as pico refuses a second.
    /// Turned red by the `listens > 1` refusal kept, or the build's bound not read.
    #[test]
    fn two_listen_addresses_open_and_more_than_the_build_admits_are_refused() {
        let cfg = listening(&[FIRST, SECOND]);
        let open = open_config(&cfg).expect("a peer");
        assert_eq!(open.listens, 2);
        assert_eq!(open.listen, Some(FIRST));
        assert_eq!(open.listen_each().collect::<Vec<_>>(), [FIRST, SECOND]);
        assert_eq!(
            refused(&cfg),
            (caps::MAX_LISTENS < 2).then_some(OpenRefused::Listens),
            "the build's MAX_LISTENS admits two or refuses them"
        );
        let past: Vec<String> = (0..=caps::MAX_LISTENS)
            .map(|port| format!("tcp/127.0.0.1:{}", 7450 + port))
            .collect();
        let past: Vec<&str> = past.iter().map(String::as_str).collect();
        assert_eq!(
            refused(&listening(&past)),
            Some(OpenRefused::Listens),
            "one address past the build's"
        );
        assert_eq!(
            refused(&listening(&past[..caps::MAX_LISTENS])),
            None,
            "CONTROL: as many as the build admits"
        );
    }

    /// A key of the listen key's bucket is no address of the list. Turned red by a reading of the
    /// key's bucket in place of its own values.
    #[test]
    fn a_key_of_the_listen_keys_bucket_is_no_address() {
        let mut cfg = ConfigState::default();
        assert_eq!(cfg.insert(MATE, "x"), Z_OK);
        assert_eq!(cfg.insert(Z_CONFIG_LISTEN_KEY, FIRST), Z_OK);
        let open = open_config(&cfg).expect("a peer");
        assert_eq!(open.listens, 1);
        assert_eq!(open.listen_each().collect::<Vec<_>>(), [FIRST]);
        assert_eq!(refused(&cfg), None);
    }

    /// Each address is judged on its own, and one the reading refuses refuses the open with that
    /// address's code wherever the list holds it; the rows the engine is handed are the list's, each
    /// with its place in it. Turned red by the first address judged alone, or an open that listens
    /// on the others.
    #[test]
    fn an_address_the_reading_refuses_refuses_the_open_wherever_it_is_listed() {
        let judged = |listens: &[&str]| {
            let cfg = listening(listens);
            let open = open_config(&cfg).expect("a peer");
            let mut read = endpoints_of(&open, false);
            judged_endpoints(None, open.dial_whatami, &mut read).map_err(OpenRefused::code)
        };
        let side = Side::Listen {
            port_zero: false,
            udp: cfg!(feature = "udp-listen"),
        };
        let code =
            crate::endpoint::checked(UNREAD, side).expect_err("the reading refuses the pair");
        assert_eq!(judged(&[FIRST, SECOND]), Ok(()), "CONTROL");
        assert_eq!(judged(&[UNREAD, SECOND]), Err(code));
        assert_eq!(
            judged(&[SECOND, UNREAD]),
            Err(code),
            "an address past the first"
        );
        assert_eq!(judged(&[UNREAD]), Err(code));
        let cfg = listening(&[FIRST, SECOND]);
        let open = open_config(&cfg).expect("a peer");
        let read = endpoints_of(&open, false);
        assert_eq!(
            *read.listens,
            [super::RowText::of(FIRST), super::RowText::of(SECOND)][..caps::MAX_LISTENS.min(2)]
        );
        assert_eq!(*read.listen_rows, [0, 1][..caps::MAX_LISTENS.min(2)]);
    }
}

#[cfg(test)]
mod key_set_refused_tests {
    use super::{key_set_refused, SessionPolicy};
    use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_CONFIG_INVALID_VALUE};
    use wz_session_core::policy::KeySet;

    fn under(key_set: KeySet) -> SessionPolicy {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_key_set(key_set)
            .expect("a host build allows both values");
        policy
    }

    /// A set stated on an open session is refused as a value no gate would ask, an open session
    /// with none opens, and `closed` opens only where the build has the closed key set and the
    /// engine installs it, the cooperative engine's. Turned red by an open that takes a set it
    /// would not ask, or a `closed` it would run with an open gate.
    #[test]
    fn a_key_set_is_refused_where_no_gate_would_ask_it() {
        let (open, closed) = (under(KeySet::Open), under(KeySet::Closed));
        assert_eq!(
            key_set_refused(true, &open),
            Some(Z_ERR_CONFIG_INVALID_VALUE)
        );
        assert_eq!(key_set_refused(false, &open), None);
        if cfg!(feature = "key-set-closed") {
            assert_eq!(key_set_refused(true, &closed), None);
            assert_eq!(key_set_refused(false, &closed), None);
        } else {
            assert_eq!(key_set_refused(false, &closed), Some(ZEXT_ERR_UNSUPPORTED));
            assert_eq!(key_set_refused(true, &closed), Some(ZEXT_ERR_UNSUPPORTED));
        }
    }
}

#[cfg(test)]
mod open_config_tests {
    use super::{
        open_config, ConfigState, WhatAmI, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
        Z_CONFIG_MODE_KEY,
    };
    use crate::prelude::*;
    use crate::result::Z_ERR_CONFIG_INVALID_MODE;

    fn config(entries: &[(u8, &str)]) -> ConfigState {
        let mut cfg = ConfigState::default();
        for (key, value) in entries {
            cfg.insert(*key, value);
        }
        cfg
    }

    fn role(entries: &[(u8, &str)]) -> Result<WhatAmI, i8> {
        open_config(&config(entries)).map(|open| open.dial_whatami)
    }

    /// The link of the listen locator and the count of its key's values are read with the config by a
    /// build that listens, and by a client build, which refuses the locator, neither. Turned red by a
    /// client build that reads either, or by a group read as an endpoint of its own.
    #[test]
    fn the_listen_locator_is_read_by_a_build_that_listens() {
        let read = |endpoint| {
            let cfg = config(&[(Z_CONFIG_LISTEN_KEY, endpoint)]);
            open_config(&cfg).map(|open| (open.joins_group(), open.listens))
        };
        let listens = usize::from(cfg!(feature = "peer"));
        assert_eq!(
            read("udp/224.0.0.224:7447#iface=lo"),
            Ok((cfg!(feature = "peer"), listens))
        );
        assert_eq!(read("udp/127.0.0.1:7447"), Ok((false, listens)));
        assert_eq!(read("tcp/127.0.0.1:7447"), Ok((false, listens)));
    }

    /// zenoh-pico has no router role: its open refuses `mode=router` with
    /// `_Z_ERR_CONFIG_INVALID_MODE` (-90), and so does this ABI.
    #[test]
    fn the_router_mode_is_refused_as_pico_refuses_it() {
        assert_eq!(Z_ERR_CONFIG_INVALID_MODE, -90);
        assert_eq!(
            role(&[(Z_CONFIG_MODE_KEY, "router")]),
            Err(Z_ERR_CONFIG_INVALID_MODE)
        );
    }

    /// pico compares the mode with `client` and `peer` exactly, so any other text is refused.
    #[test]
    fn a_mode_pico_does_not_know_is_refused() {
        for mode in ["", "Peer", "CLIENT", "gateway", "peer "] {
            assert_eq!(
                role(&[(Z_CONFIG_MODE_KEY, mode)]),
                Err(Z_ERR_CONFIG_INVALID_MODE),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn client_peer_and_no_mode_are_taken() {
        assert_eq!(role(&[]), Ok(WhatAmI::Client));
        assert_eq!(role(&[(Z_CONFIG_MODE_KEY, "client")]), Ok(WhatAmI::Client));
        assert_eq!(role(&[(Z_CONFIG_MODE_KEY, "peer")]), Ok(WhatAmI::Peer));
    }

    /// pico writes `peer` over the mode of a config that listens before it reads the mode, so a
    /// listener is a peer and its mode, whatever it said, is never refused.
    #[test]
    fn a_listening_config_is_a_peer_whatever_its_mode() {
        for mode in [None, Some("client"), Some("router")] {
            let mut entries = vec![(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7447")];
            if let Some(mode) = mode {
                entries.push((Z_CONFIG_MODE_KEY, mode));
            }
            assert_eq!(role(&entries), Ok(WhatAmI::Peer), "{mode:?}");
        }
    }

    /// The locators the open reads are the config's own texts, read where the config holds them
    /// and not copied. Turned red by a reading that copies them.
    #[test]
    fn the_open_reads_the_configs_locators_where_it_holds_them() {
        let cfg = config(&[
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448"),
        ]);
        let open = open_config(&cfg).expect("a listener is a peer");
        for (read, key) in [
            (open.connect.first(), Z_CONFIG_CONNECT_KEY),
            (open.listen, Z_CONFIG_LISTEN_KEY),
        ] {
            let held = cfg.get(key).expect("stated");
            assert!(read.is_some_and(|read| core::ptr::eq(read, held)), "{key}");
        }
        assert_eq!(
            open_config(&config(&[])).map(|open| open.connect.is_empty()),
            Ok(true)
        );
    }

    /// Every connect locator the config states is read, the last inserted first, as pico's open
    /// reads them off its config's list, and a config of several is a peer only where its mode
    /// says so. Turned red by a reading of one locator, or of them in the order inserted.
    #[test]
    fn every_connect_locator_is_read_the_last_inserted_first() {
        let cfg = config(&[
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            (Z_CONFIG_MODE_KEY, "peer"),
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7448"),
            (Z_CONFIG_CONNECT_KEY, "udp/127.0.0.1:7449"),
        ]);
        let open = open_config(&cfg).expect("a peer's mode is taken");
        assert_eq!(
            open.connect.iter().collect::<Vec<_>>(),
            [
                "udp/127.0.0.1:7449",
                "tcp/127.0.0.1:7448",
                "tcp/127.0.0.1:7447"
            ]
        );
        assert_eq!(open.dial_whatami, WhatAmI::Peer);
        assert_eq!(open.listen, None);
    }

    /// The two keys an open's endpoints come from are read once, by the reading the open hands
    /// the engine, each where the config holds it, and a key the config does not state reads as
    /// none. Turned red by a reading that swaps the two keys or copies a text.
    #[test]
    fn the_endpoint_keys_are_read_where_the_config_holds_them_connect_first() {
        let cfg = config(&[
            (Z_CONFIG_LISTEN_KEY, "udp/127.0.0.1:7448"),
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
        ]);
        let open = open_config(&cfg).expect("a peer");
        let (connect, listen) = (open.connect, open.listen);
        for (read, key) in [
            (connect.first(), Z_CONFIG_CONNECT_KEY),
            (listen, Z_CONFIG_LISTEN_KEY),
        ] {
            let held = cfg.get(key).expect("stated");
            assert!(read.is_some_and(|read| core::ptr::eq(read, held)), "{key}");
        }
        let only_listen = config(&[(Z_CONFIG_LISTEN_KEY, "udp/127.0.0.1:7448")]);
        let open = open_config(&only_listen).expect("a peer");
        let (connect, listen) = (open.connect, open.listen);
        assert!(connect.is_empty());
        assert_eq!(listen, Some("udp/127.0.0.1:7448"));
    }
}

#[cfg(test)]
mod read_open_tests {
    use super::{open_config, read_open, OpenRefused, ReadEndpoints};
    #[cfg(feature = "link-tcp")]
    use crate::config::Z_CONFIG_SESSION_ZID_KEY;
    use crate::config::{ConfigState, Z_CONFIG_CONNECT_KEY, Z_CONFIG_MODE_KEY};
    use crate::config_limits::Stated;
    use crate::result::{Z_EINVAL, Z_ERR_CONFIG_INVALID_MODE};

    /// What the open's reading answers for a config holding `entries`.
    fn read(entries: &[(u8, &str)]) -> Result<(), OpenRefused> {
        let mut cfg = ConfigState::default();
        for (key, value) in entries {
            cfg.insert(*key, value);
        }
        let mut stated = Stated::OPENING;
        let open = open_config(&cfg);
        let mut endpoints = ReadEndpoints::unread();
        read_open(&cfg, &open, &mut endpoints, stated.at()).map(|_| ())
    }

    /// The reading says the open scouts where the config names no link, and not where it names a
    /// locator to dial. The CONTROL is the config with no locator, which scouts. Turned red by a
    /// reading that keeps `scouts` from another config's locators, or reads it before the mode.
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_reading_says_whether_the_open_scouts() {
        let scouts = |entries: &[(u8, &str)]| {
            let mut cfg = ConfigState::default();
            for (key, value) in entries {
                cfg.insert(*key, value);
            }
            let mut stated = Stated::OPENING;
            let open = open_config(&cfg);
            let mut endpoints = ReadEndpoints::unread();
            read_open(&cfg, &open, &mut endpoints, stated.at()).map(|reading| reading.scouts)
        };
        assert_eq!(scouts(&[]), Ok(true), "CONTROL: no locator, a scout");
        assert_eq!(
            scouts(&[(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447")]),
            Ok(false),
            "a locator to dial"
        );
    }

    /// A config that turns multicast scouting off (`Z_CONFIG_MULTICAST_SCOUTING_KEY`) is one the
    /// open scouts for no node for: a client that names no locator has nowhere to go and is refused,
    /// as is a peer, unless its policy starts it before what it could open; one that names a locator
    /// opens to it as it did. The CONTROL is the key stated as zenoh-pico defaults it. Turned red by
    /// an open that reads past the key, and by one that refuses a config with a locator for it.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_config_that_turns_scouting_off_scouts_for_no_node() {
        use crate::config::MULTICAST_SCOUTING_KEY as SCOUTING;
        const NAMED: (u8, &str) = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let off = (SCOUTING, "false");
        assert_eq!(read(&[off]), Err(OpenRefused::NoLocator), "no mode");
        assert_eq!(
            read(&[(Z_CONFIG_MODE_KEY, "client"), off]),
            Err(OpenRefused::NoLocator)
        );
        #[cfg(feature = "peer")]
        {
            let starts = crate::session::opening_policy().listen_in_background();
            assert_eq!(
                read(&[(Z_CONFIG_MODE_KEY, "peer"), off]),
                if starts {
                    Ok(())
                } else {
                    Err(OpenRefused::NoLocator)
                }
            );
            let listens = (crate::config::Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7447");
            assert_eq!(read(&[listens, off]), Ok(()), "a peer that listens");
        }
        assert_eq!(read(&[NAMED, off]), Ok(()), "a locator to dial");
        assert_eq!(read(&[NAMED, (SCOUTING, "true")]), Ok(()), "CONTROL");
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        assert_eq!(read(&[(SCOUTING, "true")]), Ok(()), "CONTROL: it scouts");
    }

    /// Each of the session's two flags is `true` or `false` as zenoh-pico writes one, and an open
    /// refuses any other text by the code of a value it cannot read. Turned red by a flag read as
    /// its default where the text is neither.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_flag_of_the_session_is_a_boolean_or_the_open_is_refused() {
        use crate::config::{ADD_TIMESTAMP_KEY, MULTICAST_SCOUTING_KEY};
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        const NAMED: (u8, &str) = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        for key in [MULTICAST_SCOUTING_KEY, ADD_TIMESTAMP_KEY] {
            for text in ["", "1", "True", "true ", "yes"] {
                assert_eq!(
                    read(&[NAMED, (key, text)]),
                    Err(OpenRefused::Flags(Z_ERR_CONFIG_INVALID_VALUE)),
                    "{key:#x}={text:?}"
                );
            }
            for text in ["true", "false"] {
                assert_eq!(read(&[NAMED, (key, text)]), Ok(()), "{key:#x}={text}");
            }
        }
    }

    /// The reading of the endpoints says that every one is a `tcp/` one it takes, which an open over
    /// the program's transport asks no more of, only where that is so: not for a config that names
    /// none, nor where one of them, dialled or listened on, is of another scheme or is refused.
    /// Turned red by a reading that leaves out either list, or a locator it refuses.
    #[test]
    #[cfg(all(feature = "app-transport", feature = "link-tcp"))]
    fn the_endpoints_are_all_tcp_only_where_each_is_one_the_reading_takes() {
        let all_tcp = |entries: &[(u8, &str)]| {
            let mut cfg = ConfigState::default();
            for (key, value) in entries {
                cfg.insert(*key, value);
            }
            let open = open_config(&cfg).expect("a mode pico takes");
            let mut endpoints = ReadEndpoints::unread();
            endpoints.fill(&open, None, false);
            endpoints.all_tcp
        };
        let dial = |locator| (Z_CONFIG_CONNECT_KEY, locator);
        let listen = |locator| (crate::config::Z_CONFIG_LISTEN_KEY, locator);
        let (one, two) = ("tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448");
        assert!(all_tcp(&[dial(one)]));
        assert!(all_tcp(&[dial(one), dial(two)]));
        assert!(!all_tcp(&[]), "a config that names none");
        for other in ["udp/127.0.0.1:7447", "vsock/2:7447", "tcp/", "tcp"] {
            assert!(!all_tcp(&[dial(other)]), "{other}");
            assert!(!all_tcp(&[dial(one), dial(other)]), "{other} read first");
            assert!(!all_tcp(&[dial(other), dial(one)]), "{other} read last");
            assert!(!all_tcp(&[listen(other), dial(one)]), "{other} listened on");
        }
        // A client build reads no listener, and says nothing of its scheme.
        let peer = cfg!(feature = "peer");
        assert_eq!(all_tcp(&[listen(one)]), peer);
        assert_eq!(all_tcp(&[listen(one), dial(two)]), peer);
    }

    /// What the open asks of the config `cfg` past its endpoints: whether it asks at all, and what
    /// the asking body answers, whichever way the open takes.
    #[cfg(all(feature = "app-transport", feature = "link-tcp"))]
    fn asked(cfg: &ConfigState) -> (bool, Result<(), OpenRefused>) {
        let mut stated = Stated::OPENING;
        let open = open_config(cfg).expect("a mode pico takes");
        super::resolve_limits(cfg, stated.at()).expect("the build takes the config");
        let composed = || cfg.policies.policy();
        let policy = composed();
        let policy = policy.get();
        let zid = super::session_zid(&open).expect("an id pico takes, or none");
        let read = || {
            let mut endpoints = ReadEndpoints::unread();
            let group = super::group_opened(open.listen, open.joins_group(), open.connect, policy);
            endpoints.fill(&open, group, policy.listen_port_zero());
            endpoints
        };
        let (mut asked_of, mut plain_of) = (read(), read());
        let asks = super::asks_at_open(cfg, &open, &asked_of, policy);
        let mut answer = super::OpenReading::unasked(&open, &mut asked_of, zid, composed());
        let answered = super::read_asked(cfg, &mut answer, Ok(()), stated.at().limits, true);
        if asks {
            return (true, answered);
        }
        let mut plain = super::OpenReading::unasked(&open, &mut plain_of, zid, composed());
        #[cfg(feature = "gossip")]
        let gossips = super::answer_gossip(cfg, &mut plain);
        #[cfg(not(feature = "gossip"))]
        let gossips = Ok(());
        let untouched =
            gossips.and_then(|()| super::admit_tables(cfg, &mut plain, stated.at().limits));
        assert_eq!(untouched, answered);
        if answered.is_ok() {
            assert_eq!(answer.policy, plain.policy);
            assert_eq!(answer.scouts, plain.scouts);
            assert_eq!(answer.group, plain.group);
            #[cfg(any(
                feature = "tls-mbedtls",
                feature = "transport-link-tls",
                feature = "transport-link-quic"
            ))]
            assert_eq!(format!("{:?}", answer.tls), format!("{:?}", plain.tls));
            #[cfg(any(feature = "key-wire-forms", feature = "session-groups"))]
            assert_eq!(answer.tables.is_some(), plain.tables.is_some());
            #[cfg(feature = "gossip")]
            assert_eq!(answer.gossip, plain.gossip);
        }
        (asks, answered)
    }

    /// A client's config that dials one `tcp/` endpoint, which the open asks nothing more of.
    #[cfg(all(feature = "app-transport", feature = "link-tcp"))]
    fn plain() -> ConfigState {
        let mut cfg = ConfigState::default();
        cfg.insert(Z_CONFIG_MODE_KEY, "client");
        cfg.insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        cfg
    }

    /// A config the open asks nothing of past its endpoints is answered as the asking body answers
    /// it, one that names keys by a dictionary it has not refused by both: under each value of each
    /// policy the build takes, one at a time. A value a question reads makes the open ask. Turned
    /// red by a question of `read_asked` that reads a policy `asks_of_policy` leaves out.
    #[test]
    #[cfg(all(
        feature = "app-transport",
        feature = "link-tcp",
        feature = "config-policy"
    ))]
    fn a_config_the_open_asks_nothing_of_is_answered_as_the_asking_body_answers_it() {
        let (asks, answered) = asked(&plain());
        assert_eq!(answered, Ok(()), "CONTROL: a plain config opens");
        let always = super::asks_of_policy(&super::OPENING_POLICY);
        assert_eq!(
            asks, always,
            "a plain config is asked nothing the build does not ask"
        );
        let mut unasked = 0;
        for entry in &wz_session_core::policy::POLICIES {
            for value in entry.values() {
                let mut cfg = plain();
                let (policy, value) = (entry.id(), value);
                if cfg
                    .policies
                    .state_policy(policy.as_bytes(), value.as_bytes())
                    .is_err()
                {
                    continue;
                }
                let (asks, answered) = asked(&cfg);
                if !asks {
                    unasked += 1;
                    let judged = matches!(answered, Ok(()) | Err(OpenRefused::KeyIds(_)));
                    assert!(judged, "{policy} = {value}: {answered:?}");
                }
            }
        }
        assert!(always || unasked > 0, "CONTROL: most policies ask nothing");
    }

    /// Everything a config states that the open has a question about makes it ask: an endpoint that
    /// is no `tcp/` one, one the reading refuses, no endpoint, and a key of a TLS link's material;
    /// and in a client build a listener and a peer's role, which it refuses. Turned red by one of
    /// them left out of `asks_at_open`.
    #[test]
    #[cfg(all(feature = "app-transport", feature = "link-tcp"))]
    fn a_config_that_states_what_the_open_judges_is_asked() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        let with = |entries: &[(u8, &str)]| {
            let mut cfg = plain();
            for (key, value) in entries {
                cfg.insert(*key, value);
            }
            asked(&cfg).0
        };
        #[cfg(not(feature = "peer"))]
        {
            assert!(with(&[(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448")]));
            assert!(with(&[(Z_CONFIG_MODE_KEY, "peer")]));
        }
        assert!(with(&[(Z_CONFIG_LISTEN_KEY, "udp/127.0.0.1:7448")]));
        assert!(with(&[(Z_CONFIG_CONNECT_KEY, "udp/127.0.0.1:7447")]));
        assert!(with(&[(Z_CONFIG_CONNECT_KEY, "tcp/")]));
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "transport-link-quic"
        ))]
        assert!(with(&[(
            crate::config::Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
            "roots.pem"
        )]));
        let mut none = ConfigState::default();
        none.insert(Z_CONFIG_MODE_KEY, "client");
        assert!(asked(&none).0, "no endpoint: the open scouts, or refuses");
        #[cfg(any(
            feature = "key-wire-forms",
            feature = "link-settings",
            feature = "session-groups"
        ))]
        {
            let mut tables = plain();
            let _ = tables.beside_mut();
            assert!(
                !asked(&tables).0,
                "tables that state nothing the open judges"
            );
        }
    }

    /// A peer that dials, listens or does both on `tcp/` endpoints is asked nothing the build does
    /// not ask, and is answered as the asking body answers it, its role's gossip with it. Turned red
    /// by a listener or a role that makes the open ask, and by a plain way that leaves the gossip a
    /// client's.
    #[test]
    #[cfg(all(feature = "app-transport", feature = "link-tcp", feature = "peer"))]
    fn a_peer_of_tcp_endpoints_is_asked_nothing_and_gossips_as_its_role_does() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        let always = super::asks_of_policy(&super::OPENING_POLICY);
        let peer = (Z_CONFIG_MODE_KEY, "peer");
        let listen = (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448");
        let dial = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        for entries in [&[peer, listen][..], &[peer, dial], &[peer, listen, dial]] {
            let mut cfg = ConfigState::default();
            for (key, value) in entries {
                cfg.insert(*key, value);
            }
            assert_eq!(asked(&cfg), (always, Ok(())), "{entries:?}");
            #[cfg(feature = "gossip")]
            {
                let mut stated = Stated::OPENING;
                let open = open_config(&cfg);
                let mut endpoints = ReadEndpoints::unread();
                let read = super::read_open(&cfg, &open, &mut endpoints, stated.at());
                let gossips = read.expect("a peer opens").gossip;
                let shipped =
                    crate::gossip::policy_at_open(&Default::default(), super::WhatAmI::Peer);
                assert_eq!(Ok(gossips), shipped, "{entries:?}");
            }
        }
    }

    /// More addresses to listen on than the open takes make it ask, which refuses them. Turned red
    /// by a plain way that opens them.
    #[test]
    #[cfg(all(
        feature = "app-transport",
        feature = "link-tcp",
        feature = "peer",
        not(feature = "listen-set")
    ))]
    fn a_second_listener_is_asked_about_and_refused() {
        let cfg = ConfigState::default();
        let mut open = open_config(&cfg).expect("a mode pico takes");
        open.listens = super::LISTENS_TAKEN + 1;
        open.listen = Some("tcp/127.0.0.1:7448");
        let mut endpoints = ReadEndpoints::unread();
        endpoints.fill(&open, None, false);
        let policy = &super::OPENING_POLICY;
        assert!(super::asks_at_open(&cfg, &open, &endpoints, policy));
        let mut stated = Stated::OPENING;
        let mut reading = super::OpenReading::unasked(
            &open,
            &mut endpoints,
            None,
            super::OpenPolicy::Held(policy),
        );
        assert_eq!(
            super::judge_open(&cfg, &mut reading, Ok(()), stated.at().limits),
            Err(OpenRefused::Listens)
        );
    }

    /// `cfg` with the document `text` read into it.
    #[cfg(all(
        feature = "app-transport",
        feature = "link-tcp",
        feature = "config-document"
    ))]
    fn documented(text: &core::ffi::CStr) -> ConfigState {
        let mut cfg = plain();
        let mut loaned = crate::abi::z_loaned_config_t {
            handle: core::ptr::from_mut(&mut cfg).cast(),
            _pad: [core::ptr::null_mut(); 3],
        };
        // SAFETY: the handle is of a live config, reached by nothing else, and the text a string.
        let code =
            unsafe { crate::config_policy::zext_config_apply_document(&mut loaned, text.as_ptr()) };
        assert_eq!(code, crate::result::Z_OK, "{text:?}");
        cfg
    }

    /// A document makes the open ask only for the rows a question reads: a set and a group, and the
    /// program's transport where the config is handed none. A document of the rest, its key ids
    /// among it, is answered on the plain way as the asking body answers it. Turned red by a row left
    /// out of `DocumentTables::asks_at_open`, or by one that asks for nothing.
    #[test]
    #[cfg(all(
        feature = "app-transport",
        feature = "link-tcp",
        feature = "config-document"
    ))]
    fn a_document_asks_for_the_rows_the_open_judges_alone() {
        let always = super::asks_of_policy(&super::OPENING_POLICY);
        let plain = [
            c"{ zext: {} }",
            c"{ zext: { transport: \"system\", \"owned-address\": \"192.0.2.7\" } }",
            #[cfg(feature = "shared-key-ids")]
            c"{ zext: { \"key-ids\": { dictionary: [ { id: 3, key: \"asked/one\" } ] } } }",
        ];
        for text in plain {
            assert_eq!(asked(&documented(text)), (always, Ok(())), "{text:?}");
        }
        let judged = [
            c"{ zext: { transport: \"application\" } }",
            #[cfg(feature = "session-groups")]
            c"{ zext: { groups: [ { endpoint: \"udp/239.10.0.1:7450#iface=lo\" } ] } }",
            #[cfg(feature = "entity-link-table")]
            c"{ zext: { \"link-sets\": [ { links: [1] } ] } }",
        ];
        for text in judged {
            assert!(asked(&documented(text)).0, "{text:?}");
        }
        assert_eq!(
            asked(&documented(judged[0])).1,
            Err(OpenRefused::NoTransport(
                crate::result::Z_ERR_CONFIG_INVALID_VALUE
            ))
        );
    }

    /// The reading refuses a config at the first of its steps that refuses it, in `z_open`'s
    /// order: a mode pico has no role for before an id its reader cannot take, and that id before
    /// anything read after it. Turned red by a reading that judges the id before the mode.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_first_step_that_refuses_a_config_refuses_it() {
        let dial = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let zid = (Z_CONFIG_SESSION_ZID_KEY, "not-a-uuid");
        assert_eq!(
            read(&[(Z_CONFIG_MODE_KEY, "router"), zid]),
            Err(OpenRefused::Mode(Z_ERR_CONFIG_INVALID_MODE))
        );
        assert_eq!(read(&[dial, zid]), Err(OpenRefused::Zid(Z_EINVAL)));
        assert_eq!(read(&[dial]), Ok(()));
    }

    /// A peer of a build that does not scout listens, dials and does both, as zenoh-pico's peer
    /// without `Z_FEATURE_SCOUTING` does, and is refused as one whose scout found nobody where it
    /// names no locator at all. Turned red by a peer whose open needs the scout.
    #[cfg(all(
        feature = "peer",
        feature = "link-tcp",
        not(any(feature = "scout", feature = "scout-mcu"))
    ))]
    #[test]
    fn a_peer_that_does_not_scout_listens_and_dials() {
        let mode = (Z_CONFIG_MODE_KEY, "peer");
        let dial = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let listen = (super::Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448");
        assert_eq!(read(&[mode, listen]), Ok(()));
        assert_eq!(read(&[mode, dial]), Ok(()));
        assert_eq!(read(&[mode, listen, dial]), Ok(()));
        assert_eq!(read(&[mode]), Err(OpenRefused::NoLocator));
    }

    /// Each refusal is answered by `z_open` with its step's code, the steps a build has no
    /// capability for among them: no locator where the build does not scout, a listener or the
    /// peer mode in a client build, a group without the multicast transport. Turned red by a step
    /// answered with another's code, or by a step the build cannot take that the reading admits.
    #[test]
    fn a_refusal_is_answered_with_its_steps_code() {
        assert_eq!(
            OpenRefused::Mode(Z_ERR_CONFIG_INVALID_MODE).code(),
            Z_ERR_CONFIG_INVALID_MODE
        );
        assert_eq!(OpenRefused::Zid(Z_EINVAL).code(), Z_EINVAL);
        #[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
        {
            assert_eq!(read(&[]), Err(OpenRefused::NoLocator));
            assert_eq!(
                OpenRefused::NoLocator.code(),
                crate::result::Z_ERR_SCOUT_NO_RESULTS
            );
        }
        #[cfg(not(feature = "peer"))]
        {
            assert_eq!(
                read(&[
                    (Z_CONFIG_MODE_KEY, "peer"),
                    (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447")
                ]),
                Err(OpenRefused::Role)
            );
            assert_eq!(
                read(&[(crate::config::Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7447")]),
                Err(OpenRefused::Role),
                "a listener"
            );
            assert_eq!(OpenRefused::Role.code(), Z_EINVAL);
        }
        #[cfg(not(feature = "multicast-transport"))]
        {
            // A group to connect to is dialled as pico's unicast UDP endpoint, which a build
            // without that link refuses as a scheme it has no link for; a group to listen on is the
            // group the build has no transport for.
            let dialled = read(&[(Z_CONFIG_CONNECT_KEY, "udp/224.0.0.224:7447#iface=lo")]);
            if cfg!(feature = "link-udp") {
                assert!(dialled.is_ok(), "{dialled:?}");
            } else {
                assert_eq!(
                    dialled,
                    Err(OpenRefused::Endpoint(
                        crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
                    ))
                );
            }
            #[cfg(feature = "peer")]
            assert_eq!(
                read(&[
                    (Z_CONFIG_MODE_KEY, "peer"),
                    (
                        crate::config::Z_CONFIG_LISTEN_KEY,
                        "udp/224.0.0.224:7447#iface=lo"
                    )
                ]),
                Err(OpenRefused::Group)
            );
            assert_eq!(
                OpenRefused::Group.code(),
                crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
            );
        }
    }

    /// A listen locator of a `udp/` group that names no interface is refused with pico's
    /// `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN`, of either family and whatever the build listens on
    /// over `udp/`, as zenoh-pico's listen has no link for it. The CONTROLS are the same group
    /// naming an interface, a unicast `udp/` endpoint to listen on and the group address to dial
    /// (pico dials it over its unicast UDP link), none of which this rule refuses. Turned red by an
    /// open that binds a listener on a group's address or joins a group on an interface nobody
    /// named.
    #[cfg(feature = "peer")]
    #[test]
    fn a_group_to_listen_on_that_names_no_interface_is_refused_as_pico_refuses_it() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        use crate::session::listened_link;
        use wz_session_core::group_locator::UdpLink;

        let unpinned = |endpoint: &str| listened_link(endpoint) == Some(UdpLink::UnpinnedGroup);
        let listening =
            |endpoint: &str| read(&[(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, endpoint)]);
        for group in [
            "udp/224.0.0.224:7447",
            "udp/[ff02::1]:7447",
            "udp/224.0.0.224:7447#tout=5;join=224.0.0.9",
            "udp/224.0.0.224:7447?rel=1",
            "udp/224.0.0.224:7447?iface=lo",
        ] {
            assert!(unpinned(group), "{group}");
            assert_eq!(listening(group), Err(OpenRefused::UnpinnedGroup), "{group}");
        }
        assert_eq!(
            OpenRefused::UnpinnedGroup.code(),
            crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
        );
        for other in [
            "udp/224.0.0.224:7447#iface=lo",
            "udp/127.0.0.1:7447",
            "udp/localhost:7447",
            "tcp/224.0.0.224:7447",
        ] {
            assert!(!unpinned(other), "{other}");
            assert_ne!(listening(other), Err(OpenRefused::UnpinnedGroup), "{other}");
        }
        assert_ne!(
            read(&[(Z_CONFIG_CONNECT_KEY, "udp/224.0.0.224:7447")]),
            Err(OpenRefused::UnpinnedGroup),
            "CONTROL: a group address to dial is pico's unicast UDP link"
        );
    }

    /// The open's whole reading of a group it listens on beside a locator to dial: both are the
    /// session's where the build holds the two, and the open is refused by name where it does not.
    /// The CONTROL is the group alone. Turned red by a reading that admits the config and leaves the
    /// locator out.
    #[cfg(all(
        feature = "peer",
        feature = "multicast-transport",
        feature = "link-tcp"
    ))]
    #[test]
    fn a_group_and_what_is_dialled_beside_it_are_both_the_sessions() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        const GROUP: (u8, &str) = (Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=lo");
        const DIAL: (u8, &str) = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let joined_and_dialled = |entries: &[(u8, &str)]| {
            let mut cfg = ConfigState::default();
            for (key, value) in entries {
                cfg.insert(*key, value);
            }
            let mut stated = Stated::OPENING;
            let open = open_config(&cfg);
            let mut endpoints = ReadEndpoints::unread();
            let reading = read_open(&cfg, &open, &mut endpoints, stated.at());
            reading.map(|reading| (reading.group.is_some(), reading.endpoints.dials.len()))
        };
        assert_eq!(joined_and_dialled(&[GROUP]), Ok((true, 0)), "CONTROL");
        assert_eq!(
            joined_and_dialled(&[GROUP, DIAL]),
            if crate::session::GROUP_HOLDS_LINKS {
                Ok((true, 1))
            } else {
                Err(OpenRefused::BesideGroup)
            }
        );
        assert_eq!(
            OpenRefused::BesideGroup.code(),
            crate::result::ZEXT_ERR_UNSUPPORTED
        );
    }

    /// The same locator under a session that states `multicast-link-requires-iface` off is the
    /// group the session joins, as zenoh's listen joins it, and is refused no more: what a build
    /// with no multicast transport refuses there is the group itself. The CONTROL is the session
    /// that states nothing, refused at zenoh-pico's own value. Turned red by an open that refuses
    /// the locator whatever the policy, and by one that binds a unicast listener on it.
    #[cfg(all(feature = "peer", feature = "config-policy"))]
    #[test]
    fn a_session_whose_policy_takes_any_interface_joins_the_group_it_listens_on() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        use wz_session_core::policy::MulticastLinkRequiresIface as Requires;
        use wz_session_core::policy_binding::PolicyValue;

        const GROUP: &str = "udp/224.0.0.224:7447";
        if !Requires::DOMAIN.contains(Requires::Off) {
            return;
        }
        let mut cfg = ConfigState::default();
        cfg.insert(Z_CONFIG_MODE_KEY, "peer");
        cfg.insert(Z_CONFIG_LISTEN_KEY, GROUP);
        let open = |cfg: &ConfigState| {
            let mut stated = Stated::OPENING;
            read_open(
                cfg,
                &open_config(cfg),
                &mut ReadEndpoints::unread(),
                stated.at(),
            )
            .map(|reading| reading.group == Some(GROUP) && reading.endpoints.listens.is_empty())
        };
        assert_eq!(open(&cfg), Err(OpenRefused::UnpinnedGroup), "CONTROL");
        cfg.policies
            .state_policy(b"multicast-link-requires-iface", b"off")
            .expect("a policy of the build at a value of its domain");
        #[cfg(feature = "multicast-transport")]
        assert_eq!(open(&cfg), Ok(true));
        #[cfg(not(feature = "multicast-transport"))]
        assert_eq!(open(&cfg), Err(OpenRefused::Group));
    }
}

/// The policies and the session limits an open runs under, as the open carries them from the
/// config's reading to the engine's. A build whose every session opens by the region of its
/// shape (the cooperative engine without `config-policy` and `config-limits`) has no config that
/// states either, so both are the build's own ([`opening_policy`], [`opening_limits`]): carried as
/// nothing, and read where the open hands the engine the numbers it takes from them, which are then
/// constants of the build and not values written into the open's frame and read back.
#[cfg(not(any(feature = "config-policy", feature = "config-limits")))]
#[derive(Clone, Copy)]
struct OpenSnapshots;

#[cfg(not(any(feature = "config-policy", feature = "config-limits")))]
impl OpenSnapshots {
    /// The snapshots an open composed, which no config of this build moves off the
    /// build's own: what the open reads is those.
    fn resolved(_policy: &SessionPolicy, _limits: &SessionLimits) -> Self {
        Self
    }

    /// The build's opening policy, where the image holds it: never a copy in the open's frame.
    const fn policy(&self) -> &'static SessionPolicy {
        &OPENING_POLICY
    }

    /// The build's opening limits, where the image holds them: never a copy in the open's frame.
    const fn limits(&self) -> &'static SessionLimits {
        &OPENING_LIMITS
    }
}

/// [`opening_limits`] as a constant the region build's open borrows ([`OpenSnapshots::limits`]).
#[cfg(not(any(feature = "config-policy", feature = "config-limits")))]
const OPENING_LIMITS: SessionLimits = opening_limits();

/// See the region build's twin: a build whose config may state a policy or a limit carries what
/// its reading composed, both borrowed where the reading stated them, so the open's frame
/// holds each once.
#[cfg(any(feature = "config-policy", feature = "config-limits"))]
#[derive(Clone, Copy)]
struct OpenSnapshots<'s> {
    policy: &'s SessionPolicy,
    limits: &'s SessionLimits,
}

#[cfg(any(feature = "config-policy", feature = "config-limits"))]
impl<'s> OpenSnapshots<'s> {
    fn resolved(policy: &'s SessionPolicy, limits: &'s SessionLimits) -> Self {
        Self { policy, limits }
    }

    /// The policy the reading resolved, where it holds it.
    fn policy(&self) -> &'s SessionPolicy {
        self.policy
    }

    /// The limits the reading stated, where it holds them.
    fn limits(&self) -> &'s SessionLimits {
        self.limits
    }
}

#[cfg(test)]
mod open_snapshot_tests {
    use super::OpenSnapshots;

    /// A region build's open carries no snapshot, and reads what a reading composes for any
    /// config of the build: for one that states nothing and for one that names an endpoint and a
    /// mode. Turned red by a source of a policy or a limit added to such a build's open without the
    /// cfg of `OpenSnapshots` (the composed value then differs from the build's), or by
    /// `OpenSnapshots::policy` or `limits` answering another value than the opening ones.
    #[cfg(not(any(feature = "config-policy", feature = "config-limits")))]
    #[test]
    fn a_region_build_opens_under_the_snapshots_its_config_resolves_to() {
        use crate::config::{ConfigState, Z_CONFIG_CONNECT_KEY, Z_CONFIG_MODE_KEY};
        use crate::result::Z_OK;
        assert_eq!(core::mem::size_of::<OpenSnapshots>(), 0);
        let mut named = ConfigState::default();
        assert_eq!(named.insert(Z_CONFIG_MODE_KEY, "client"), Z_OK);
        assert_eq!(
            named.insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            Z_OK
        );
        for cfg in [ConfigState::default(), named] {
            let mut stated = crate::config_limits::Stated::OPENING;
            super::resolve_limits(&cfg, stated.at()).expect("a config of no statement");
            let policy = cfg.policies.policy();
            let policy = policy.get();
            let snapshots = OpenSnapshots::resolved(policy, &stated.limits);
            assert_eq!(snapshots.policy(), policy);
            assert!(*snapshots.limits() == stated.limits);
            assert!(*snapshots.limits() == super::opening_limits());
        }
    }

    /// A build whose config may state its snapshots opens under what it was handed, not the
    /// build's opening values, and reads the limits where they were handed, never a copy of them.
    /// Turned red by `OpenSnapshots` reading the build's constants there, or holding either
    /// by value again.
    #[cfg(any(feature = "config-policy", feature = "config-limits"))]
    #[test]
    fn a_build_that_states_snapshots_opens_under_what_it_stated() {
        use super::SessionPolicy;
        use wz_session_core::limit_binding::Quota;
        let opening = super::opening_limits();
        let mut handed = opening;
        let moved = [0, 1]
            .into_iter()
            .map(Quota::at_most)
            .filter(|count| *count != opening.max_subscriptions())
            .any(|count| handed.select_max_subscriptions(count).is_ok());
        assert!(
            moved && handed != opening,
            "CONTROL: the handed limits are not the opening ones"
        );
        let policy = SessionPolicy::defaults();
        let snapshots = OpenSnapshots::resolved(&policy, &handed);
        assert!(*snapshots.limits() == handed);
        assert!(
            core::ptr::eq(snapshots.limits(), &handed),
            "the open reads the limits where the reading stated them"
        );
        assert!(
            core::ptr::eq(snapshots.policy(), &policy),
            "the open reads the policy where the reading resolved it"
        );
    }
}

/// Which new face of a session of this ABI under `policy` the declarations it tells are ended for
/// with the `DeclareFinal` of the initial interest, where the session pushes to the remote at all
/// (its `initial-push-remote`). Off, zenoh-pico's rule: it ends its push to every peer link it
/// adds as a peer, accepted or opened, with that Final (`vendor/zenoh-pico/src/session/interest.c` @
/// `_Z_RETURN_IF_ERR(_z_interest_send_declare_final(zn, 0, peer));`), pushes nothing to its first
/// transport, and sends none in client mode, which `initial-push-remote` does not either. A session whose
/// `initial-final-every-peer-link` is on, which only a build with the capability admits, tells
/// every peer link the Final, the first transport too, as zenoh's peer tells every new face it
/// meets as a peer (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`).
const fn initial_final(policy: &SessionPolicy) -> wz_capi_coop::InitialFinal {
    if policy.initial_final_every_peer_link() {
        wz_capi_coop::InitialFinal::EVERY_PEER_LINK
    } else {
        wz_capi_coop::InitialFinal::BESIDE_THE_FIRST_TRANSPORT
    }
}

/// The clock every wait of a session's links over the program's transport counts on: the
/// session's, its time base for a session on one (`time_base`), so an open the program has not
/// reported up is given up when the program's time passes its bound.
#[cfg(all(feature = "app-transport", feature = "time-base"))]
fn app_clock(clock: &SessionClockOf) -> Option<wz_capi_coop::app_link::LinkClock> {
    clock.link_clock()
}

/// None: a session on the host's clock waits on the wall clock.
#[cfg(all(feature = "app-transport", not(feature = "time-base")))]
fn app_clock(_clock: &SessionClockOf) -> Option<wz_capi_coop::app_link::LinkClock> {
    None
}

/// The faces a session holds besides the one it dials: none for one that listens on nothing
/// (`admitted` `None`), as pico's client holds its one transport, and for one that listens, of
/// the `admitted` peers its `MAX_FACES` admits: pico's unicast transport keeps the peer it
/// dialled and the peers it accepted in one list (`vendor/zenoh-pico/src/transport/manager.c` @
/// `ret = _z_transport_peer_unicast_add(&zt->_transport._unicast, &tp_param, *_z_link_get_socket(zl),`)
/// and refuses an inbound link once that list holds `Z_LISTEN_MAX_CONNECTION_NB` peers
/// (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
/// `if (_z_transport_peer_unicast_slist_len(ztu->_peers) >= Z_LISTEN_MAX_CONNECTION_NB) {`), so
/// a dial that holds a peer is one of them. The dial role's face holds one peer, the first of its
/// connect endpoints that answers; each other endpoint a listening peer dials is a face among the
/// admitted ones, as pico adds each peer it dials to that list
/// (`vendor/zenoh-pico/src/transport/manager.c` @
/// `ret = _z_transport_peer_unicast_add(&zt->_transport._unicast, &tp_param, socket, true, &peer);`).
/// A session that listens and dials nothing gives every one to the links it accepts; its dial face
/// holds no peer.
pub(crate) const fn faces_besides_dial(admitted: Option<usize>, dials: bool) -> usize {
    match admitted {
        None => 0,
        Some(admitted) if dials => admitted.saturating_sub(1),
        Some(admitted) => admitted,
    }
}

/// How a cooperative session of this ABI holds the endpoints it dials. A peer holds each endpoint
/// its config states as a peer of its own: the dial role's face holds the first that answers, and
/// each other is dialled once as a face beside it once that one is up, as zenoh-pico's peer opens
/// its transport to the first of its connect locators that answers and adds the others as peers
/// (`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open_locators_peer(`,
/// `vendor/zenoh-pico/src/transport/manager.c` @ `z_result_t _z_add_peers(`). A client's are
/// alternatives, the first that answers its link, as pico's client opens to one
/// (`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open_locators_client(`). The locators
/// a scout found are alternatives in either role: they are one node's
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `_z_string_svec_copy(locators, &hello->_locators, true);`), and a session holds one face for a
/// node, so pico's peer adding the others to the node it opened to holds no other peer either.
fn dial_set(whatami: WhatAmI, stated: bool) -> wz_capi_coop::DialSet {
    #[cfg(feature = "peer")]
    if stated && whatami == WhatAmI::Peer {
        return wz_capi_coop::DialSet::Every;
    }
    #[cfg(not(feature = "peer"))]
    let _ = (whatami, stated);
    wz_capi_coop::DialSet::FirstAnswering
}

/// The faces a peer that listens on nothing holds besides its dial role's when it dials several
/// endpoints, each a peer of its own ([`dial_set`]): one for each endpoint a session dials at most
/// ([`OPEN_DIALS`]) besides the first, within the faces its limits admit (`MAX_FACES`). pico bounds
/// the peers it dials by nothing but its config; a session here holds at most `MAX_STATIC_CONNECT`
/// endpoints to dial, and the open refuses more.
#[cfg(feature = "peer")]
const fn dialled_peer_faces(
    limits: &SessionLimits,
) -> Result<usize, wz_capi_coop::arena::ArenaRefused> {
    let besides = OPEN_DIALS.saturating_sub(1);
    match wz_capi_coop::arena::admitted_faces(limits) {
        Ok(admitted) if admitted < besides => Ok(admitted),
        Ok(_) => Ok(besides),
        Err(refused) => Err(refused),
    }
}

/// The faces a cooperative session holds besides its dial role's (`CoopConfig::max_faces`), as
/// its open and the build's shapes count them: for one that listens on `listens` endpoints, the
/// peers its limits admit less the one its dial holds ([`faces_besides_dial`]); for a peer that
/// listens on nothing and dials `dials` endpoints, each a peer of its own,
/// [`dialled_peer_faces`]; none for any other. Refused as the arena refuses limits that admit no
/// face.
fn faces_beside_dial_role(
    listens: usize,
    dials: usize,
    dial_set: wz_capi_coop::DialSet,
    limits: &SessionLimits,
) -> Result<usize, wz_capi_coop::arena::ArenaRefused> {
    if listens > 0 {
        return wz_capi_coop::arena::admitted_faces(limits)
            .map(|admitted| faces_besides_dial(Some(admitted), dials > 0));
    }
    #[cfg(feature = "peer")]
    if dials > 1 && dial_set == wz_capi_coop::DialSet::Every {
        return dialled_peer_faces(limits);
    }
    #[cfg(not(feature = "peer"))]
    let _ = dial_set;
    Ok(faces_besides_dial(None, dials > 0))
}

#[cfg(test)]
mod faces_besides_dial_tests {
    use super::faces_besides_dial;

    /// A listener that dials a peer holds it as one of the peers its limit admits, as pico's
    /// unicast transport counts its dialled peer among its `Z_LISTEN_MAX_CONNECTION_NB`.
    #[test]
    fn a_listener_that_dials_holds_its_peer_as_one_of_its_faces() {
        assert_eq!(faces_besides_dial(Some(10), true), 9);
        assert_eq!(
            faces_besides_dial(Some(0), true),
            0,
            "no face is owed past none"
        );
    }

    /// A listener that dials nothing gives every face its limit admits to the links it accepts:
    /// its dial face holds no peer.
    #[test]
    fn a_listener_that_dials_nothing_gives_every_face_to_accepts() {
        assert_eq!(faces_besides_dial(Some(10), false), 10);
    }

    /// A session that listens on nothing holds no face besides its dial, whether it dials.
    #[test]
    fn a_client_holds_no_face_besides_its_dial() {
        assert_eq!(faces_besides_dial(None, true), 0);
        assert_eq!(faces_besides_dial(None, false), 0);
    }
}

#[cfg(test)]
mod dial_set_tests {
    use super::{dial_set, faces_beside_dial_role, SessionLimits, WhatAmI};
    use wz_capi_coop::DialSet;

    /// A client's stated endpoints, and the scout's answers in either role, are alternatives.
    /// Turned red by a client that dials every endpoint, or a peer that holds a scouted node's
    /// other locators as peers of their own.
    #[test]
    fn a_clients_endpoints_and_a_scouts_answers_are_alternatives() {
        assert_eq!(dial_set(WhatAmI::Client, true), DialSet::FirstAnswering);
        assert_eq!(dial_set(WhatAmI::Client, false), DialSet::FirstAnswering);
        assert_eq!(dial_set(WhatAmI::Peer, false), DialSet::FirstAnswering);
    }

    /// A peer holds each endpoint its config states as a peer of its own. Turned red by a peer
    /// whose stated endpoints are alternatives.
    #[cfg(feature = "peer")]
    #[test]
    fn a_peer_holds_each_endpoint_it_states_as_a_peer() {
        assert_eq!(dial_set(WhatAmI::Peer, true), DialSet::Every);
    }

    /// A peer that listens on nothing and dials several endpoints holds a face for each it dials
    /// besides the first, as many as the region dials besides one within the faces its limits
    /// admit; one that dials one holds none besides its dial; a listener holds the faces its
    /// limits admit, its dial among them. Turned red by a peer of several endpoints given no face
    /// to add them on.
    #[cfg(feature = "peer")]
    #[test]
    fn a_peer_that_dials_several_holds_a_face_for_each_besides_the_first() {
        let limits = SessionLimits::defaults();
        let admitted = wz_capi_coop::arena::admitted_faces(&limits).expect("the build's limits");
        let besides = super::OPEN_DIALS.saturating_sub(1).min(admitted);
        assert_eq!(
            faces_beside_dial_role(0, 2, DialSet::Every, &limits),
            Ok(besides)
        );
        assert_eq!(faces_beside_dial_role(0, 1, DialSet::Every, &limits), Ok(0));
        assert_eq!(
            faces_beside_dial_role(1, 2, DialSet::Every, &limits),
            Ok(super::faces_besides_dial(Some(admitted), true))
        );
    }

    /// A session whose endpoints are alternatives holds no face besides its dial when it listens
    /// on nothing, whatever it dials. Turned red by a client given faces it never fills.
    #[test]
    fn alternatives_hold_no_face_besides_the_dial() {
        let limits = SessionLimits::defaults();
        assert_eq!(
            faces_beside_dial_role(0, 3, DialSet::FirstAnswering, &limits),
            Ok(0)
        );
        assert_eq!(
            faces_beside_dial_role(0, 0, DialSet::FirstAnswering, &limits),
            Ok(0)
        );
    }
}

/// The unicast endpoints the open writes, where the door keeps them: `dial`, the endpoints the
/// config states to connect to, in the order they are dialled ([`judged_endpoints`]), and `listen`,
/// the one it states to listen on, each as `read_open` read and judged it.
fn unicast_endpoints<'a>(
    dial: &'a [RowText<'a>],
    listen: &'a [RowText<'a>],
    groups: &'a [wz_capi_port::group::GroupJoin<&'a str>],
) -> wz_capi_coop::open_source::OpenEndpoints<'a> {
    wz_capi_coop::open_source::OpenEndpoints {
        dial,
        listen,
        groups,
    }
}

#[cfg(all(test, feature = "session-groups"))]
mod open_beside_tests {
    use super::OpenBeside;

    /// A join of the group at `endpoint`.
    fn join(endpoint: &str) -> wz_capi_port::group::GroupJoin<&str> {
        let limits = super::opening_limits();
        let policy = super::opening_policy();
        let (_, sn_resolution) = super::pico_link_policy(&policy, &limits);
        wz_capi_port::group::GroupJoin {
            endpoint,
            profile: super::pico_group(sn_resolution, &limits),
            is_shm: false,
            declarations: super::group_declarations(&policy),
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        }
    }

    /// The engine is handed the listed groups where the config states rows, the key's among them,
    /// the key's group alone where it states none, and no group where nothing names one. Turned
    /// red by the key's group handed in place of the list, which leaves the rows' groups unjoined.
    #[test]
    fn the_groups_handed_are_the_list_or_the_keys_or_none() {
        type Join = wz_capi_port::group::GroupJoin<&'static str>;
        fn named(beside: &OpenBeside<'static>, listed: &[Join]) -> alloc::vec::Vec<&'static str> {
            beside
                .groups(listed)
                .iter()
                .map(|join| join.endpoint)
                .collect()
        }
        let mut beside = OpenBeside::none();
        assert!(named(&beside, &[]).is_empty());
        beside.keyed = Some(join("udp/239.10.0.1:7450#iface=lo"));
        assert_eq!(named(&beside, &[]), ["udp/239.10.0.1:7450#iface=lo"]);
        let listed = [
            join("udp/239.10.0.1:7450#iface=lo"),
            join("udp/239.10.0.2:7451#iface=lo"),
        ];
        assert_eq!(
            named(&beside, &listed),
            [
                "udp/239.10.0.1:7450#iface=lo",
                "udp/239.10.0.2:7451#iface=lo"
            ]
        );
    }
}

#[cfg(test)]
mod unicast_endpoint_tests {
    use super::{unicast_endpoints, RowText};

    /// The endpoint the config states to connect to is dialled and the one it states to listen on
    /// is listened on. Turned red by the listen endpoint handed as one to dial.
    #[test]
    fn the_stated_dial_is_dialled_and_the_listen_one_listened_on() {
        let listen = [RowText::of("tcp/0.0.0.0:7448")];
        let dial = [RowText::of("tcp/10.0.0.1:7447")];
        let endpoints = unicast_endpoints(&dial, &listen, &[]);
        assert_eq!(endpoints.dial, dial);
        assert_eq!(endpoints.listen, listen);
    }

    /// A session that listens on nothing hands the engine no listen endpoint. Turned red by an
    /// absent one handed as a text.
    #[test]
    fn an_absent_listen_endpoint_is_none_listened_on() {
        let dial = ["tcp/10.0.0.3:7447", "tcp/10.0.0.2:7447"].map(RowText::of);
        let endpoints = unicast_endpoints(&dial, &[], &[]);
        assert_eq!(endpoints.dial, dial);
        assert!(endpoints.listen.is_empty());
    }
}

/// The endpoints a session of the build dials at most (`MAX_STATIC_CONNECT`); one that states more
/// is refused at its open by that limit.
const OPEN_DIALS: usize = wz_session_core::caps::MAX_STATIC_CONNECT;

/// The endpoints a region the build lays out when it is compiled holds a text row for. Where every
/// session opens by a region ([`EVERY_OPEN_BY_REGION`]), each a session dials at most, so one that
/// dials fewer leaves rows unwritten; where a session of another shape walks its config, the one
/// endpoint a session of the build is stated to dial.
#[cfg(any(wz_preset_regions, test))]
const REGION_DIALS: usize = if EVERY_OPEN_BY_REGION { OPEN_DIALS } else { 1 };

/// Whether every session of the build opens by a region laid out when it is compiled: no config of
/// it lays a session out (`build.rs`, `wz_config_lays_out`). A region is then laid out to hold
/// every session of its kind, whatever its config states of what the kind leaves open (how many
/// endpoints it dials, whether they are streams, whether it gossips). Where a config may, a region
/// is taken by a session its own config would lay out the same (`wz_capi_coop::arena::PlanFrom`),
/// so it is laid out as the config of its kind that states nothing more.
#[cfg(any(wz_preset_regions, test))]
const EVERY_OPEN_BY_REGION: bool = cfg!(not(wz_config_lays_out));

/// The views of the endpoints a session dials, as the open reads them: room for each endpoint the
/// build dials at most, and only the rows read written, as a table of views made whole is a store
/// a row in the open.
type DialViews<'a> =
    wz_session_core::bounded::BoundedVec<RowText<'a>, OPEN_DIALS, wz_session_core::bounded::Static>;

/// The addresses a session of the build listens on at most: the build's `MAX_LISTENS` with
/// `listen-set`, and pico's one without it.
#[cfg(feature = "listen-set")]
const OPEN_LISTENS: usize = wz_session_core::caps::MAX_LISTENS;
#[cfg(not(feature = "listen-set"))]
const OPEN_LISTENS: usize = 1;

/// The views of the addresses a session listens on, as the open keeps them: room for each the
/// build listens on at most.
type ListenViews<'a> = wz_session_core::bounded::BoundedVec<
    RowText<'a>,
    OPEN_LISTENS,
    wz_session_core::bounded::Static,
>;

/// The rows in the listen list of the addresses of a [`ListenViews`].
#[cfg(feature = "listen-set")]
type ListenRows =
    wz_session_core::bounded::BoundedVec<usize, OPEN_LISTENS, wz_session_core::bounded::Static>;

/// The shape of the dial role's session: one that dials at most the endpoints its region holds
/// (`REGION_DIALS`), advertising the preset's batch and admitting no face besides its dial,
/// under `policy`, as `place_session` makes the config of a session that listens on nothing and
/// joins no group, a client's and a peer's alike.
#[cfg(any(wz_preset_regions, test))]
const fn dial_role_shape(
    limits: &SessionLimits,
    policy: &SessionPolicy,
) -> Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused> {
    Ok(wz_capi_coop::arena::PlanShape::dial_only(
        REGION_DIALS,
        pico_unicast_batch(limits),
        policy,
    ))
}

/// The shape of the dial role's session whose config names no link and whose walk looks its node
/// up (`crate::scout::look_ask`), where the build scouts: the dial role's (`dial_role_shape`) with
/// room for the place of the lookup's sockets, which its region alone holds where a transmit slot
/// is too short for it, so a session that dials the endpoints its config lists reserves none of
/// it, and with rows for the endpoints a look dials ([`LOOKED_UP_DIALS`]).
#[cfg(all(
    any(wz_preset_regions, test),
    any(feature = "scout", feature = "scout-mcu")
))]
const fn looked_up_shape(
    limits: &SessionLimits,
    policy: &SessionPolicy,
) -> Option<Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused>> {
    Some(match dial_role_shape(limits, policy) {
        Ok(shape) => Ok(wz_capi_coop::arena::PlanShape {
            dials: LOOKED_UP_DIALS,
            ..shape.looking_up()
        }),
        Err(refused) => Err(refused),
    })
}
/// The endpoints of the node it finds that a session of the build dials at most, as its open asks
/// (`crate::scout::look_ask`).
#[cfg(all(
    any(wz_preset_regions, test),
    any(feature = "scout", feature = "scout-mcu")
))]
const LOOKED_UP_DIALS: usize = wz_capi_coop::look_up::LookAsk::dials_under(
    &wz_session_core::limits::RuntimeLimits::defaults(),
);
/// None where the build does not scout: see the shape of a build that does.
#[cfg(all(
    any(wz_preset_regions, test),
    not(any(feature = "scout", feature = "scout-mcu"))
))]
const fn looked_up_shape(
    _: &SessionLimits,
    _: &SessionPolicy,
) -> Option<Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused>> {
    None
}

/// `shape` as this build lays the region of a session of `kind` out by it: over the links the
/// build opens (`PlanShape::over`), so a build whose links open no stream holds each link's
/// transmit slots within UDP's link MTU, as an open over those links reads its config's shape; and
/// one that may gossip where the build gossips (`gossip`): a peer's config states the policy its
/// gossip runs under, whose rows a region of the shape then holds (`PlanShape::gossiping`), and a
/// session that does not gossip, a client's among them, opens in it too.
///
/// Where a session may walk its config ([`EVERY_OPEN_BY_REGION`]), it is what the config of that
/// kind that states nothing more lays out: the dial role's is a client's, which does not gossip,
/// and a session that binds udp ports alone, or joins a group alone, opens no stream unless its
/// gossip names it one.
#[cfg(any(wz_preset_regions, test))]
const fn as_built(
    kind: RegionKind,
    shape: wz_capi_coop::arena::PlanShape,
) -> wz_capi_coop::arena::PlanShape {
    let shape = shape.over::<PicoLinks>();
    let dial_role = matches!(kind, RegionKind::DialRole | RegionKind::LookedUp);
    if cfg!(feature = "gossip") && (EVERY_OPEN_BY_REGION || !dial_role) {
        return shape.gossiping();
    }
    let datagrams = matches!(
        kind,
        RegionKind::UdpListener | RegionKind::Group | RegionKind::OtherGroup
    );
    if !EVERY_OPEN_BY_REGION && datagrams {
        shape.datagrams_only()
    } else {
        shape
    }
}

/// Whether the links this build opens a session over open a stream
/// (`wz_capi_coop::arena::links_open_streams`): a `tcp/` or `tls/` link, or a stream of the
/// links composed beside the host's sockets or the program's transport. A build that opens none
/// holds its links' transmit slots within UDP's link MTU.
#[cfg(test)]
const LINKS_OPEN_STREAMS: bool = wz_capi_coop::arena::links_open_streams::<PicoLinks>();

/// How many shapes the build holds for a peer that listens on nothing and dials several endpoints,
/// each a peer of its own: one where its region dials more than one endpoint. A region that dials
/// one holds no face besides the dial role's for such a peer, and its shape is the dial role's,
/// which an open asks first; a second region of it would be laid out and never taken.
#[cfg(all(feature = "peer", any(wz_preset_regions, test)))]
const DIALLED_PEER_SHAPES: usize = if REGION_DIALS > 1 { 1 } else { 0 };

/// The shape of a peer's session that listens on nothing and dials several endpoints, each a peer
/// of its own ([`dial_set`]): one that dials at most the endpoints its region holds, admitting a
/// face for each besides the first that its limits admit ([`dialled_peer_faces`]), under `policy`.
/// None where the build holds no such shape ([`DIALLED_PEER_SHAPES`]).
#[cfg(all(feature = "peer", any(wz_preset_regions, test)))]
const fn dialled_peer_shape(
    limits: &SessionLimits,
    policy: &SessionPolicy,
) -> Option<Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused>> {
    if DIALLED_PEER_SHAPES == 0 {
        return None;
    }
    let faces = match dialled_peer_faces(limits) {
        Ok(faces) => faces,
        Err(refused) => return Some(Err(refused)),
    };
    Some(Ok(wz_capi_coop::arena::PlanShape::dialling(
        REGION_DIALS,
        faces,
        pico_unicast_batch(limits),
        policy,
    )))
}

/// The shape of a session that listens on one stream endpoint and, where `dials`, dials as well,
/// as `place_session` makes its config: the faces its limits admit, the one it dials among them
/// (`faces_besides_dial`), and the handshakes they admit at once, under `policy`. Refused as the
/// open refuses limits that admit no face or handshake.
#[cfg(all(any(wz_preset_regions, test), feature = "peer"))]
const fn listener_shape(
    limits: &SessionLimits,
    dials: bool,
    policy: &SessionPolicy,
) -> Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused> {
    let faces = match wz_capi_coop::arena::admitted_faces(limits) {
        Ok(faces) => faces,
        Err(refused) => return Err(refused),
    };
    let handshakes = match wz_capi_coop::arena::admitted_handshakes(limits) {
        Ok(handshakes) => handshakes,
        Err(refused) => return Err(refused),
    };
    Ok(wz_capi_coop::arena::PlanShape::listening(
        if dials { REGION_DIALS } else { 0 },
        faces_besides_dial(Some(faces), dials),
        handshakes,
        pico_unicast_batch(limits),
        policy,
    ))
}

/// [`listener_shape`] on a `udp/` endpoint (`udp-listen`).
#[cfg(all(any(wz_preset_regions, test), feature = "udp-listen"))]
const fn udp_listener_shape(
    limits: &SessionLimits,
    dials: bool,
    policy: &SessionPolicy,
) -> Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused> {
    match listener_shape(limits, dials, policy) {
        Ok(shape) => Ok(shape.over_udp()),
        Err(refused) => Err(refused),
    }
}

/// The shape of a session that joins the group its listen endpoint names, as `place_session` makes
/// its config: no endpoint dialled or listened on, no face besides the group's, and the group's
/// batch pico's Join advertises (`pico_multicast_batch`), under `policy`, telling the group
/// `declarations`, the policy's ([`group_declarations`]) or another its config may select.
#[cfg(all(any(wz_preset_regions, test), feature = "multicast-transport"))]
const fn group_shape(
    limits: &SessionLimits,
    declarations: wz_capi_port::group::GroupDeclarations,
    policy: &SessionPolicy,
) -> Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused> {
    Ok(wz_capi_coop::arena::PlanShape::joining(
        pico_unicast_batch(limits),
        pico_multicast_batch(limits) as usize,
        declarations,
        policy,
    ))
}

/// How many shapes the build holds besides for a group's member whose config selects the other
/// value of `multicast-declarations`: one where a config may select it, the build allows both and
/// every session opens by a region, since a member that keeps its group's keyexprs holds rows for
/// them that one that keeps none does not (`PlanShape::member_keyexprs`).
#[cfg(all(any(wz_preset_regions, test), feature = "multicast-transport"))]
const OTHER_GROUP_SHAPES: usize = if cfg!(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "config-policy",
    feature = "multicast-declarations"
)) && <wz_session_core::policy::MulticastDeclarations as wz_session_core::policy_binding::PolicyValue>::DOMAIN.len() > 1
{
    1
} else {
    0
};

/// The shape of a group's member that tells its group as the other value of
/// `multicast-declarations` does ([`OTHER_GROUP_SHAPES`]).
#[cfg(all(any(wz_preset_regions, test), feature = "multicast-transport"))]
const fn other_group_shape(
    limits: &SessionLimits,
    policy: &SessionPolicy,
) -> Option<Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused>> {
    use wz_capi_port::group::GroupDeclarations;
    if OTHER_GROUP_SHAPES == 0 {
        return None;
    }
    let told: GroupDeclarations = group_declarations(policy);
    // A build without the capability names no other value, and holds no such shape.
    #[cfg(feature = "multicast-declarations")]
    let told = match told {
        GroupDeclarations::Mapped => GroupDeclarations::Entities,
        _ => GroupDeclarations::Mapped,
    };
    Some(group_shape(limits, told, policy))
}

/// The kinds of session the build may lay a region out for, each a shape an open makes its config
/// in (`place_session`), in the order the build lays their regions out ([`REGION_KINDS`]): the
/// dial role's, a client's and a peer's that listens on nothing and joins no group; the dial role's
/// whose walk looks its node up; a peer that dials several endpoints, each a peer of its own; a
/// stream listener that dials and one that does not; the same two on `udp/`; a group's member, and
/// one whose config selects the other `multicast-declarations`. Which of them the build holds is
/// its features' ([`kind_shape`]); an open names its kind ([`region_kind`]) and so the place of
/// its region, which no open searches for.
#[cfg(any(wz_preset_regions, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegionKind {
    /// The dial role's ([`dial_role_shape`]).
    DialRole,
    /// The dial role's whose walk looks its node up ([`looked_up_shape`]).
    LookedUp,
    /// A peer's that listens on nothing and dials several endpoints, each a peer of its own
    /// (`dialled_peer_shape`).
    DialledPeer,
    /// One that listens on a stream endpoint and dials (`listener_shape`).
    DiallingListener,
    /// One that listens on a stream endpoint and dials nothing.
    Listener,
    /// One that listens on a `udp/` endpoint and dials (`udp_listener_shape`).
    DiallingUdpListener,
    /// One that listens on a `udp/` endpoint and dials nothing.
    UdpListener,
    /// A group's member that tells its group as the opening policy does (`group_shape`).
    Group,
    /// A group's member whose config selects the other `multicast-declarations`
    /// (`other_group_shape`).
    OtherGroup,
}

/// Every kind of session, in the order of the build's regions; each at the place its value
/// names, which an open reads its kind's place by ([`KIND_PLACES`]).
#[cfg(any(wz_preset_regions, test))]
const REGION_KINDS: [RegionKind; 9] = [
    RegionKind::DialRole,
    RegionKind::LookedUp,
    RegionKind::DialledPeer,
    RegionKind::DiallingListener,
    RegionKind::Listener,
    RegionKind::DiallingUdpListener,
    RegionKind::UdpListener,
    RegionKind::Group,
    RegionKind::OtherGroup,
];

// A kind's value is its place in the list, which an open reads its place by.
#[cfg(any(wz_preset_regions, test))]
const _: () = {
    let mut at: usize = 0;
    while let Some((_, [kind, ..])) = REGION_KINDS.split_at_checked(at) {
        assert!(*kind as usize == at, "a kind of session out of its place");
        at = at.saturating_add(1);
    }
};

/// The shape of a session of `kind` under `limits` and `policy` as the build lays its region out
/// ([`as_built`]); `None` where the build holds no such kind of session, the kind's feature off or
/// its shape another kind's.
#[cfg(any(wz_preset_regions, test))]
const fn kind_shape(
    kind: RegionKind,
    limits: &SessionLimits,
    policy: &SessionPolicy,
) -> Option<Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused>> {
    let shape = match kind {
        RegionKind::DialRole => Some(dial_role_shape(limits, policy)),
        RegionKind::LookedUp => looked_up_shape(limits, policy),
        #[cfg(feature = "peer")]
        RegionKind::DialledPeer => dialled_peer_shape(limits, policy),
        #[cfg(feature = "peer")]
        RegionKind::DiallingListener => Some(listener_shape(limits, true, policy)),
        #[cfg(feature = "peer")]
        RegionKind::Listener => Some(listener_shape(limits, false, policy)),
        #[cfg(not(feature = "peer"))]
        RegionKind::DialledPeer | RegionKind::DiallingListener | RegionKind::Listener => None,
        #[cfg(feature = "udp-listen")]
        RegionKind::DiallingUdpListener => Some(udp_listener_shape(limits, true, policy)),
        #[cfg(feature = "udp-listen")]
        RegionKind::UdpListener => Some(udp_listener_shape(limits, false, policy)),
        #[cfg(not(feature = "udp-listen"))]
        RegionKind::DiallingUdpListener | RegionKind::UdpListener => None,
        #[cfg(feature = "multicast-transport")]
        RegionKind::Group => Some(group_shape(limits, group_declarations(policy), policy)),
        #[cfg(feature = "multicast-transport")]
        RegionKind::OtherGroup => other_group_shape(limits, policy),
        #[cfg(not(feature = "multicast-transport"))]
        RegionKind::Group | RegionKind::OtherGroup => None,
    };
    match shape {
        Some(Ok(shape)) => Some(Ok(as_built(kind, shape))),
        refused => refused,
    }
}

/// The place of each kind's region among the build's shapes, in the order of [`REGION_KINDS`]:
/// the kinds the build holds before it; `None` for a kind it holds none of.
#[cfg(any(wz_preset_regions, test))]
const KIND_PLACES: [Option<u8>; REGION_KINDS.len()] = {
    let (limits, policy) = (opening_limits(), opening_policy());
    let mut places = [None; REGION_KINDS.len()];
    let mut held: u8 = 0;
    let mut at: usize = 0;
    while let (Some((_, [kind, ..])), Some((_, [place, ..]))) = (
        REGION_KINDS.split_at_checked(at),
        places.split_at_mut_checked(at),
    ) {
        if kind_shape(*kind, &limits, &policy).is_some() {
            *place = Some(held);
            held = held.saturating_add(1);
        }
        at = at.saturating_add(1);
    }
    places
};

/// How many shapes of session the build opens: the kinds it holds ([`KIND_PLACES`]).
#[cfg(any(wz_preset_regions, test))]
const BUILD_SHAPES: usize = {
    let mut held: usize = 0;
    let mut at: usize = 0;
    while let Some((_, [place, ..])) = KIND_PLACES.split_at_checked(at) {
        if place.is_some() {
            held = held.saturating_add(1);
        }
        at = at.saturating_add(1);
    }
    held
};

/// The shapes of every session this build opens on the cooperative engine under `limits` and
/// `policy`, each kind's it holds at the kind's place ([`KIND_PLACES`]). A client build opens the
/// dial role's alone, and the one that looks up where it scouts.
#[cfg(any(wz_preset_regions, test))]
const fn preset_shapes(
    limits: &SessionLimits,
    policy: &SessionPolicy,
) -> [Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused>; BUILD_SHAPES] {
    let mut shapes = [Err(wz_capi_coop::arena::ArenaRefused::TooLarge); BUILD_SHAPES];
    let mut at: usize = 0;
    while let (Some((_, [kind, ..])), Some((_, [place, ..]))) = (
        REGION_KINDS.split_at_checked(at),
        KIND_PLACES.split_at_checked(at),
    ) {
        if let (Some(shape), Some(place)) = (kind_shape(*kind, limits, policy), *place) {
            if let Some((_, [slot, ..])) = shapes.split_at_mut_checked(place as usize) {
                *slot = shape;
            }
        }
        at = at.saturating_add(1);
    }
    shapes
}

/// The kind of session an open makes its config in (`place_session`), as the build's shapes are
/// made: a group's member where it joins the group its listen key names, telling it as the opening
/// policy does or as the other value of `multicast-declarations` does; a listener, on `udp/` or a
/// stream, dialling or not; a peer that dials several endpoints each a peer of its own, where the
/// build holds their shape; else the dial role's, looking its node up or not.
// Asked by the count of the block's session and by the open's own naming of its region, one body for
// both.
#[cfg(wz_preset_regions)]
#[cfg_attr(all(wz_open_ahead, feature = "peer"), inline(never))]
fn region_kind(
    joins_a_group: bool,
    listens: usize,
    udp_listens: usize,
    dials: usize,
    dial_set: wz_capi_coop::DialSet,
    looks_up: bool,
    policy: &SessionPolicy,
) -> RegionKind {
    #[cfg(feature = "multicast-transport")]
    if joins_a_group {
        return if group_declarations(policy) == group_declarations(&opening_policy()) {
            RegionKind::Group
        } else {
            RegionKind::OtherGroup
        };
    }
    #[cfg(not(feature = "multicast-transport"))]
    let _ = (joins_a_group, policy);
    // A build without `peer` listens on nothing: the open's reading refused it a listen locator
    // (`client_open`), and each listening feature takes `peer`. The input this is read off does
    // not say so, and asked of it here the build would hold a look-up of kinds it lays out none of.
    #[cfg(not(feature = "peer"))]
    let _ = (listens, udp_listens, dials);
    #[cfg(feature = "peer")]
    if listens > 0 {
        // A build with no udp listener binds no udp port: a `udp/` endpoint it listens on is the
        // program's transport's datagram listener, laid out as any listener's, as a plan laid out
        // from the config lays it (its shape counts no udp listen there); the open's reading
        // refused one over the host's links (`OpenConfig::listen_side`).
        let binds_ports = cfg!(feature = "udp-listen") && udp_listens > 0;
        return match (binds_ports, dials > 0) {
            (false, true) => RegionKind::DiallingListener,
            (false, false) => RegionKind::Listener,
            (true, true) => RegionKind::DiallingUdpListener,
            (true, false) => RegionKind::UdpListener,
        };
    }
    #[cfg(feature = "peer")]
    if DIALLED_PEER_SHAPES != 0 && dials > 1 && dial_set == wz_capi_coop::DialSet::Every {
        return RegionKind::DialledPeer;
    }
    #[cfg(not(feature = "peer"))]
    let _ = dial_set;
    if looks_up {
        RegionKind::LookedUp
    } else {
        RegionKind::DialRole
    }
}

/// The kind of session `config` and `asks` were made in, which joins the group its listen key names
/// where `joins_a_group` ([`region_kind`]).
#[cfg(wz_preset_regions)]
#[inline(always)]
fn config_kind(
    joins_a_group: bool,
    config: &wz_capi_coop::CoopConfig,
    asks: &wz_capi_coop::OpenAsks,
    policy: &SessionPolicy,
) -> RegionKind {
    region_kind(
        joins_a_group,
        config.listen.count,
        config.listen.udp,
        asks.endpoints.count,
        asks.dial_set,
        config.dial_from.looks_up(),
        policy,
    )
}

/// The place among the build's regions of the region a session of `kind` under `policy` opens
/// by: the kind's place among the build's shapes ([`KIND_PLACES`]) in the layout of the policy's
/// `held-publish-drop` (`preset_layouts`). A kind or a value the build lays no region out for
/// names the place past them, where the open walks its config in a build that may lay one out, and
/// is refused as of a shape the build does not hold in any other.
#[cfg(wz_preset_regions)]
fn region_place(kind: RegionKind, policy: &SessionPolicy) -> usize {
    const LAID_UNDER: wz_session_core::policy::HeldPublishDrop =
        opening_policy().held_publish_drop();
    let layout =
        wz_capi_coop::arena::held_publish_drop_layout(policy.held_publish_drop(), LAID_UNDER);
    match (KIND_PLACES.get(kind as usize).copied().flatten(), layout) {
        (Some(place), Some(layout)) => layout
            .saturating_mul(BUILD_SHAPES)
            .saturating_add(usize::from(place)),
        _ => usize::MAX,
    }
}

/// How many layouts of each shape the build's regions hold: one for each value of
/// `held-publish-drop`, the one policy a session's shape reads, the build allows, where a config
/// may select it and every session opens by a region
/// (`wz_capi_coop::arena::HELD_PUBLISH_DROP_LAYOUTS`); one, the opening policy's, where none
/// may, or where a config that selects another value is laid out at its open.
#[cfg(all(wz_preset_regions, not(wz_config_lays_out), feature = "config-policy"))]
const PRESET_LAYOUTS: usize = wz_capi_coop::arena::HELD_PUBLISH_DROP_LAYOUTS;
/// See the twin of a build whose config may select a policy and whose every session opens by a
/// region.
#[cfg(all(
    any(wz_preset_regions, test),
    any(
        not(feature = "config-policy"),
        not(wz_preset_regions),
        wz_config_lays_out
    )
))]
const PRESET_LAYOUTS: usize = 1;

/// How many regions the build lays out: each shape in each of its layouts ([`preset_layouts`]).
#[cfg(any(wz_preset_regions, test))]
const PRESET_SHAPES: usize = BUILD_SHAPES.saturating_mul(PRESET_LAYOUTS);

/// The shapes the build's regions are laid out for under `limits`: every shape the build opens
/// under the opening policy first, then the same shapes under each other layout the build holds
/// (`PRESET_LAYOUTS`).
#[cfg(any(wz_preset_regions, test))]
pub(crate) const fn preset_layouts(
    limits: &SessionLimits,
) -> [Result<wz_capi_coop::arena::PlanShape, wz_capi_coop::arena::ArenaRefused>; PRESET_SHAPES] {
    let policy = opening_policy();
    wz_capi_coop::arena::under_each_held_publish_drop(
        preset_shapes(limits, &policy),
        policy.held_publish_drop(),
    )
}

/// The regions of every shape of session the build opens, laid out when it is compiled under the
/// limits and the policies a config that states none opens under (`opening_limits`,
/// `opening_policy`). An array of their number, which the open is made for
/// (`wz_capi_coop::arena::RegionSet`): the open takes the region at the place it names and walks
/// no list.
#[cfg(any(wz_preset_regions, test))]
type PresetRegions = wz_capi_coop::arena::OpenRegions<
    [Result<wz_capi_coop::arena::ShapeRegion, wz_capi_coop::arena::ArenaRefused>; PRESET_SHAPES],
>;

/// The regions of the build's shapes over the links of `S`: after each one's tables, the places
/// its engine keeps beside them (`crate::session_places::engine_places`) and this ABI's places, so
/// an open by one lays out no row. A build whose config lays no session out opens every one by
/// them; one whose config may opens by them each session its config would lay out the same, and
/// walks the config of any other (`wz_capi_coop::arena::PlanFrom`), and the tests of a build that
/// holds none hold its walk to them.
#[cfg(any(wz_preset_regions, test))]
const fn preset_over<S: wz_capi_coop::CoopLinks>() -> PresetRegions {
    let limits = opening_limits();
    Engine::open_regions_over::<S, PRESET_SHAPES>(
        limits,
        preset_layouts(&limits),
        crate::session_places::engine_places(),
    )
}

/// The build's regions over the host's links.
#[cfg(any(wz_preset_regions, test))]
const PRESET: PresetRegions = preset_over::<HostLinks>();

/// The build's regions over the program's transport, whose links' cells are its own and not the
/// host's (`app-transport`).
#[cfg(all(wz_preset_regions, feature = "app-transport"))]
const PRESET_APP: PresetRegions = preset_over::<AppLinks>();

/// The build's regions over both stacks at once, the host's links beside the program's
/// transport (`link-settings`): a region of their own, whose cells hold a link of either. A build
/// whose config may lay a session out holds none, and walks the config of a session that takes both.
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "app-transport",
    feature = "link-settings"
))]
const PRESET_BOTH: PresetRegions = preset_over::<PicoLinks>();

/// The build's regions over each stack of links it opens on, as the plan it states of itself
/// numbers the stacks: the host's, the program's transport, both.
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "config-plan",
    any(wz_plan_record, test)
))]
pub(crate) const PLANNED_STACKS: &[&wz_capi_coop::arena::OpenRegions] = &[
    &PRESET,
    #[cfg(feature = "app-transport")]
    &PRESET_APP,
    #[cfg(all(feature = "app-transport", feature = "link-settings"))]
    &PRESET_BOTH,
];

/// How many of each stack's regions are of the policy the build opens by, the first of them
/// ([`preset_layouts`]): the plan the build states of itself gives those. The last of the build's
/// shapes is another policy's where it holds one ([`OTHER_GROUP_SHAPES`]).
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "config-plan",
    feature = "multicast-transport",
    any(wz_plan_record, test)
))]
pub(crate) const PLANNED_SHAPES: usize = BUILD_SHAPES.saturating_sub(OTHER_GROUP_SHAPES);
/// See the twin of a build that joins groups.
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "config-plan",
    not(feature = "multicast-transport"),
    any(wz_plan_record, test)
))]
pub(crate) const PLANNED_SHAPES: usize = BUILD_SHAPES;

// A build whose limits lay a shape of its regions out no arena is refused when it is compiled, not
// at every open of that shape.
#[cfg(wz_preset_regions)]
const _: () = assert!(
    PRESET.refused().is_none(),
    "the pico preset lays out no arena for a shape of this build under its limits"
);
#[cfg(all(wz_preset_regions, feature = "app-transport"))]
const _: () = assert!(
    PRESET_APP.refused().is_none(),
    "the pico preset lays out no arena for a shape of this build over the program's transport"
);
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "app-transport",
    feature = "link-settings",
    not(feature = "config-policy")
))]
const _: () = assert!(
    PRESET_BOTH.refused().is_none(),
    "the pico preset lays out no arena for a shape of this build over both stacks"
);

/// The build's regions where an open refers to them.
#[cfg(wz_preset_regions)]
static PRESET_REGIONS: PresetRegions = PRESET;

/// The build's regions over the program's transport where an open refers to them.
#[cfg(all(wz_preset_regions, feature = "app-transport"))]
static PRESET_APP_REGIONS: PresetRegions = PRESET_APP;

/// The regions an open of the build takes its rows from: those laid out when it is compiled; none
/// in an image whose config may lay a session out, whose every open walks its config. A build that
/// opens on one stack names them by the type of its open, so an open reads the region's counts as
/// the constants they are; one that opens on more hands each open its stack's.
#[cfg(all(wz_preset_regions, not(feature = "app-transport")))]
type OpenBy = PresetOpen;
/// See the regions of a build that opens on one stack.
#[cfg(all(wz_preset_regions, feature = "app-transport"))]
type OpenBy = PresetRegions;
/// See the regions of a build that lays them out.
#[cfg(not(wz_preset_regions))]
type OpenBy = wz_capi_coop::arena::NoRegions;

/// The build's regions over both stacks where an open refers to them.
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "app-transport",
    feature = "link-settings"
))]
static PRESET_BOTH_REGIONS: PresetRegions = PRESET_BOTH;

/// Where every session of the build is opened from, which is the build's and no config's: where
/// its rows come from over each stack of links the build opens on, its arena reserved of
/// [`SESSION_MEMORY`], which each open names, for a static that held it would hold a function's
/// address. The open reads it and decides none of it.
struct PresetOpen {
    /// Over the host's links.
    host: wz_capi_coop::arena::PlanFrom<OpenBy>,
    /// Over the program's transport, whose links' cells are its own.
    #[cfg(feature = "app-transport")]
    app: wz_capi_coop::arena::PlanFrom<OpenBy>,
    /// Over both stacks, whose cells hold a link of either.
    #[cfg(all(feature = "app-transport", feature = "link-settings"))]
    both: wz_capi_coop::arena::PlanFrom<OpenBy>,
}

impl PresetOpen {
    /// The storage of an open over the host's links.
    fn over_host(&self) -> wz_capi_coop::arena::OpenStorage<OpenBy> {
        wz_capi_coop::arena::OpenStorage {
            memory: SESSION_MEMORY,
            plan: self.host,
        }
    }

    /// The storage of an open over the program's transport.
    #[cfg(feature = "app-transport")]
    fn over_app(&self) -> wz_capi_coop::arena::OpenStorage<OpenBy> {
        wz_capi_coop::arena::OpenStorage {
            memory: SESSION_MEMORY,
            plan: self.app,
        }
    }

    /// The storage of an open over both stacks.
    #[cfg(all(feature = "app-transport", feature = "link-settings"))]
    fn over_both(&self) -> wz_capi_coop::arena::OpenStorage<OpenBy> {
        wz_capi_coop::arena::OpenStorage {
            memory: SESSION_MEMORY,
            plan: self.both,
        }
    }

    /// The storage of an open of `cfg`, read as `open`, that joins `group` by its keys, over the
    /// stacks its links ride.
    #[cfg(all(wz_open_ahead, feature = "app-transport"))]
    fn over_stacks_of(
        &self,
        cfg: &ConfigState,
        open: &OpenConfig<'_>,
        group: Option<&str>,
    ) -> wz_capi_coop::arena::OpenStorage<OpenBy> {
        #[cfg(feature = "link-settings")]
        {
            use crate::link_settings::SessionStacks;
            match crate::link_settings::session_stacks(cfg, open, group) {
                SessionStacks::System => self.over_host(),
                SessionStacks::Program => self.over_app(),
                SessionStacks::Both => self.over_both(),
            }
        }
        #[cfg(not(feature = "link-settings"))]
        {
            let _ = (open, group);
            if cfg.transport.is_some() {
                self.over_app()
            } else {
                self.over_host()
            }
        }
    }
}

/// The regions of a build that opens on the host's links alone.
#[cfg(all(wz_preset_regions, not(feature = "app-transport")))]
impl wz_capi_coop::arena::RegionSet for PresetOpen {
    #[inline]
    fn region_at(
        &self,
        at: usize,
    ) -> Result<&wz_capi_coop::arena::ShapeRegion, wz_capi_coop::arena::ArenaRefused> {
        PRESET_REGIONS.region_at(at)
    }

    #[inline]
    fn laid_over(&self) -> &wz_capi_coop::arena::LaidOver {
        PRESET_REGIONS.laid_over()
    }
}

/// The build's open, read by every session's (`place_session`).
static PRESET_OPEN: PresetOpen = PresetOpen {
    #[cfg(all(wz_preset_regions, not(feature = "app-transport")))]
    host: preset_plan(&PRESET_OPEN),
    #[cfg(all(wz_preset_regions, feature = "app-transport"))]
    host: preset_plan(&PRESET_REGIONS),
    #[cfg(not(wz_preset_regions))]
    host: preset_plan(),
    #[cfg(all(wz_preset_regions, feature = "app-transport"))]
    app: preset_plan(&PRESET_APP_REGIONS),
    #[cfg(all(not(wz_preset_regions), feature = "app-transport"))]
    app: preset_plan(),
    #[cfg(all(
        wz_preset_regions,
        not(wz_config_lays_out),
        feature = "app-transport",
        feature = "link-settings"
    ))]
    both: preset_plan(&PRESET_BOTH_REGIONS),
    #[cfg(all(
        wz_config_lays_out,
        feature = "app-transport",
        feature = "link-settings"
    ))]
    both: wz_capi_coop::arena::PlanFrom::Config,
};

/// The memory of a session's arena: the build's, unless a program provides another
/// (`zext_memory_provide`).
#[cfg(feature = "memory-provider")]
const SESSION_MEMORY: wz_capi_coop::arena::AnyMemory =
    wz_capi_coop::arena::AnyMemory::of(&crate::memory_provider::SESSION);

/// The memory of a session's arena: the build's.
#[cfg(not(feature = "memory-provider"))]
const SESSION_MEMORY: wz_capi_coop::arena::AnyMemory = PRESET_MEMORY;

/// A host's session arena is the system's fresh pages, zero as handed, so the open writes no row
/// it does not use and a page no row uses is never resident; the process pools' region is
/// reserved from the same memory (`crate::process_pool`).
#[cfg(all(feature = "os-host", any(unix, windows)))]
pub(crate) const PRESET_MEMORY: wz_capi_coop::arena::AnyMemory =
    wz_capi_coop::arena::AnyMemory::of(&wz_capi_coop::arena::HostPages);

/// An image's sessions lie in its static storage, laid out when it is compiled: one block for
/// each session the program holds at once (`caps::HELD_SESSIONS`), each the largest image an open
/// by one of the build's regions takes ([`SESSION_IMAGE_BYTES`]), so the build reserves nothing at
/// run time and what its sessions hold is its image's own RAM. An open past the blocks is refused
/// for want of memory, as one the heap has no room for is.
#[cfg(all(wz_preset_regions, not(all(feature = "os-host", any(unix, windows)))))]
pub(crate) const PRESET_MEMORY: wz_capi_coop::arena::AnyMemory =
    wz_capi_coop::arena::AnyMemory::of(&SESSION_IMAGES);

/// The blocks an image's sessions lie in ([`PRESET_MEMORY`]).
#[cfg(all(wz_preset_regions, not(all(feature = "os-host", any(unix, windows)))))]
static SESSION_IMAGES: wz_capi_coop::arena::StaticBlocks<
    { wz_session_core::caps::HELD_SESSIONS },
    SESSION_IMAGE_BYTES,
> = wz_capi_coop::arena::StaticBlocks::new();

/// The bytes of each block of an image's sessions: the largest block an open by one of the build's
/// regions, over each stack of links the build opens on, takes for its session's image
/// (`Engine::image_block_layout`), so the open's own layout sizes it and no estimate does.
#[cfg(all(
    wz_preset_regions,
    any(test, not(all(feature = "os-host", any(unix, windows))))
))]
const SESSION_IMAGE_BYTES: usize = match SESSION_IMAGE {
    Some(bytes) => bytes,
    None => 0,
};

// A build whose image of a session lies in no block of static storage (past the address space, or
// aligned past the blocks) is refused when it is compiled, not at its first open.
#[cfg(all(
    wz_preset_regions,
    any(test, not(all(feature = "os-host", any(unix, windows))))
))]
const _: () = assert!(
    SESSION_IMAGE.is_some(),
    "a session's image of this build lies in no block of static storage"
);

/// The largest image an open by one of the build's regions takes over any stack it opens on;
/// `None` where one lies in no block of static storage.
#[cfg(all(
    wz_preset_regions,
    any(test, not(all(feature = "os-host", any(unix, windows))))
))]
const SESSION_IMAGE: Option<usize> = {
    let most = largest_image(&PRESET);
    #[cfg(feature = "app-transport")]
    let most = larger_of(most, largest_image(&PRESET_APP));
    #[cfg(all(
        not(wz_config_lays_out),
        feature = "app-transport",
        feature = "link-settings"
    ))]
    let most = larger_of(most, largest_image(&PRESET_BOTH));
    most
};

/// The larger of two images, `None` where either lies in no block.
#[cfg(all(
    wz_preset_regions,
    feature = "app-transport",
    any(test, not(all(feature = "os-host", any(unix, windows))))
))]
const fn larger_of(one: Option<usize>, other: Option<usize>) -> Option<usize> {
    match (one, other) {
        (Some(one), Some(other)) if one > other => Some(one),
        (Some(_), Some(other)) => Some(other),
        _ => None,
    }
}

/// The largest block an open by one of `regions` takes for its session's image; `None` when a
/// region's image lies past the address space or asks an alignment the static storage does not
/// give.
#[cfg(all(
    wz_preset_regions,
    any(test, not(all(feature = "os-host", any(unix, windows))))
))]
const fn largest_image(regions: &PresetRegions) -> Option<usize> {
    let regions: &wz_capi_coop::arena::OpenRegions = regions;
    let mut rest = regions.regions();
    let mut most = 0;
    while let [region, after @ ..] = rest {
        if let Ok(region) = region {
            match Engine::image_block_layout(region, &opening_limits()) {
                Some(layout) if layout.align() <= wz_capi_coop::arena::STATIC_BLOCK_ALIGN => {
                    if layout.size() > most {
                        most = layout.size();
                    }
                }
                _ => return None,
            }
        }
        rest = after;
    }
    Some(most)
}

/// An image's session arena is its heap's, written where a row must read empty, where the build
/// lays no region out when it is compiled (its config may lay a session out).
#[cfg(all(
    not(wz_preset_regions),
    not(all(feature = "os-host", any(unix, windows)))
))]
pub(crate) const PRESET_MEMORY: wz_capi_coop::arena::AnyMemory =
    wz_capi_coop::arena::AnyMemory::of(&wz_capi_coop::arena::AllocatorMemory);

/// Where the rows of an open over `regions` come from: the region of its kind, a policy it may
/// select among the regions' layouts (`preset_layouts`). The place of the region is each open's,
/// named where it makes its config (`region_place`). A build no config lays a session out in
/// carries no walk of the rows; one a config may takes the region for a session its config lays out
/// the same, and walks the config of any other.
#[cfg(wz_preset_regions)]
const fn preset_plan(regions: &'static OpenBy) -> wz_capi_coop::arena::PlanFrom<OpenBy> {
    wz_capi_coop::arena::PlanFrom::Regions { regions, at: 0 }
}

/// Where the rows of every open come from in an image whose config may lay a session out: its
/// config, laid out at the open, and after its rows the engine's places and this ABI's, over
/// whichever links the config chose, whose cells the open reads off them. A limit stated lower lays
/// out a smaller arena, and the preset's config the region the build would have laid out for it
/// (`preset_region_tests`).
#[cfg(not(wz_preset_regions))]
const fn preset_plan() -> wz_capi_coop::arena::PlanFrom<OpenBy> {
    wz_capi_coop::arena::PlanFrom::config()
}

#[cfg(test)]
mod preset_open_tests {
    use super::{OpenBy, PRESET_OPEN};
    use wz_capi_coop::arena::PlanFrom;
    #[cfg(wz_preset_regions)]
    use wz_capi_coop::arena::RegionSet;

    /// Whether `plan` is the build's by the regions `laid` holds.
    #[cfg(wz_preset_regions)]
    fn opens_by(plan: PlanFrom<OpenBy>, laid: &super::PresetRegions) -> bool {
        matches!(plan, PlanFrom::Regions { regions, .. } if regions
            .region_at(0)
            .is_ok_and(|read| laid.region_at(0).is_ok_and(|laid| core::ptr::eq(read, laid))))
    }

    /// Whether `plan` is the build's by its config's rows, after which this ABI's places lie.
    #[cfg(any(
        not(wz_preset_regions),
        all(
            wz_config_lays_out,
            feature = "app-transport",
            feature = "link-settings"
        )
    ))]
    fn walks_its_config(plan: PlanFrom<OpenBy>) -> bool {
        matches!(plan, PlanFrom::Config)
    }

    /// An open over the host's links reads the build's memory and plan: the host's fresh pages
    /// on a host, the allocator elsewhere; the regions laid out over the host's links where the
    /// build lays them out, and the config's own rows where it does not. Turned red by
    /// `PRESET_MEMORY` naming the allocator on a host or the pages off one, by `preset_plan`
    /// choosing another plan than the build holds, or by `PRESET_OPEN` naming other
    /// regions for the host's links.
    #[test]
    fn an_open_over_the_hosts_links_reads_the_builds_memory_and_regions() {
        let storage = PRESET_OPEN.over_host();
        assert_eq!(
            storage.memory.reserves_zeroed(),
            cfg!(any(
                all(feature = "os-host", any(unix, windows)),
                wz_preset_regions
            ))
        );
        #[cfg(wz_preset_regions)]
        assert!(opens_by(storage.plan, &super::PRESET_REGIONS));
        #[cfg(not(wz_preset_regions))]
        assert!(walks_its_config(storage.plan));
    }

    /// Each block an image's sessions lie in holds the image an open by any of the build's regions
    /// takes (`Engine::image_block_layout`), on the alignment the static storage gives, and is no
    /// larger than the largest of them where the build opens on one stack. Turned red by a block
    /// sized off a region of the build, or by an estimate in place of the open's own layout.
    #[cfg(wz_preset_regions)]
    #[test]
    fn a_block_of_an_images_sessions_holds_the_image_of_every_region() {
        let regions: &wz_capi_coop::arena::OpenRegions = &super::PRESET;
        let laid: Vec<core::alloc::Layout> = regions
            .regions()
            .iter()
            .filter_map(|region| region.as_ref().ok())
            .map(|region| {
                super::Engine::image_block_layout(region, &super::opening_limits())
                    .expect("the image lies in memory")
            })
            .collect();
        assert!(!laid.is_empty(), "the build lays a region out");
        for layout in &laid {
            assert!(layout.size() <= super::SESSION_IMAGE_BYTES);
            assert!(layout.align() <= wz_capi_coop::arena::STATIC_BLOCK_ALIGN);
        }
        #[cfg(not(feature = "app-transport"))]
        assert_eq!(
            laid.iter().map(|layout| layout.size()).max(),
            Some(super::SESSION_IMAGE_BYTES)
        );
    }

    /// An open over the program's transport reads the same memory, and the regions laid out over
    /// its links, whose cells are its own, or where the build lays none out the config's own rows,
    /// the cells read off the links it opens on. Turned red by `PRESET_OPEN`
    /// naming the host's regions for the program's transport.
    #[cfg(feature = "app-transport")]
    #[test]
    fn an_open_over_the_programs_transport_reads_its_own_regions() {
        let storage = PRESET_OPEN.over_app();
        assert_eq!(
            storage.memory.reserves_zeroed(),
            PRESET_OPEN.over_host().memory.reserves_zeroed()
        );
        #[cfg(wz_preset_regions)]
        {
            assert!(opens_by(storage.plan, &super::PRESET_APP_REGIONS));
            assert!(!opens_by(storage.plan, &super::PRESET_REGIONS));
        }
        #[cfg(not(wz_preset_regions))]
        assert!(walks_its_config(storage.plan));
    }

    /// An open over both stacks, the host's links beside the program's transport, reads a region
    /// of its own, in the same memory, which reserves for every shape no less than an open over
    /// either stack alone: its cells hold a link of either; where the build's config may lay a
    /// session out, it walks the config, the cells read off the links it opens on. Turned red by
    /// `PRESET_OPEN` naming one stack's regions for both, or by regions over both laid out for
    /// one stack's cells.
    #[cfg(all(feature = "app-transport", feature = "link-settings"))]
    #[test]
    fn an_open_over_both_stacks_reads_a_region_of_its_own() {
        let storage = PRESET_OPEN.over_both();
        assert_eq!(
            storage.memory.reserves_zeroed(),
            PRESET_OPEN.over_host().memory.reserves_zeroed()
        );
        #[cfg(wz_config_lays_out)]
        assert!(walks_its_config(storage.plan));
        #[cfg(not(wz_config_lays_out))]
        {
            use super::{PRESET_APP_REGIONS, PRESET_BOTH_REGIONS, PRESET_REGIONS};
            assert!(opens_by(storage.plan, &PRESET_BOTH_REGIONS));
            assert!(!opens_by(storage.plan, &PRESET_REGIONS));
            assert!(!opens_by(storage.plan, &PRESET_APP_REGIONS));
            let [both, host, app]: [&wz_capi_coop::arena::OpenRegions; 3] =
                [&PRESET_BOTH_REGIONS, &PRESET_REGIONS, &PRESET_APP_REGIONS];
            let mut laid = 0;
            for ((both, host), app) in both.regions().iter().zip(host.regions()).zip(app.regions())
            {
                let (Ok(both), Ok(host), Ok(app)) = (both, host, app) else {
                    assert!(
                        both.is_err(),
                        "a shape laid out over each stack alone is over both"
                    );
                    continue;
                };
                let alone = host.reserved_bytes().max(app.reserved_bytes());
                assert!(
                    both.reserved_bytes() >= alone,
                    "{:?} over both, {alone:?} over the larger stack alone",
                    both.reserved_bytes()
                );
                laid += 1;
            }
            assert!(laid > 0, "CONTROL: the build lays out a shape over both");
        }
    }
}

#[cfg(test)]
mod preset_region_tests {
    use super::{
        opening_limits, opening_policy, preset_layouts, preset_shapes, RegionKind, PRESET,
        PRESET_LAYOUTS,
    };
    use wz_capi_coop::arena::{ArenaRefused, PlanShape, ShapeRegion};

    /// The region of `shape` laid out by itself over the host's links under the opening limits,
    /// which the build's region of that shape is.
    pub(super) fn region_of(shape: PlanShape) -> Result<ShapeRegion, ArenaRefused> {
        super::Engine::open_region_over::<super::HostLinks>(
            shape,
            &opening_limits(),
            crate::session_places::engine_places(),
        )
    }

    /// Every shape the build lays a region out by holds the slots of a stream exactly where the
    /// links the build opens a session over open one: a build of datagram links alone (no
    /// `link-tcp` and no other stream link) holds each link's transmit slots within UDP's link MTU,
    /// as an open over those links reads its config's shape, and a build with one keeps the whole
    /// batch, but for a session that opens no stream over them where a config may lay the session
    /// out: one that binds udp ports or joins a group and does neither dial nor gossip. Turned red
    /// by a region shape not read over the build's links (`as_built`), or by a stream link of the
    /// build its links do not count.
    #[test]
    fn the_regions_hold_stream_slots_exactly_where_the_builds_links_open_a_stream() {
        let streams = cfg!(any(
            feature = "link-tcp",
            feature = "transport-link-ws",
            feature = "transport-link-serial",
            feature = "transport-link-quic",
            all(feature = "transport-link-unixpipe", unix),
            feature = "app-transport",
        ));
        assert_eq!(super::LINKS_OPEN_STREAMS, streams);
        for kind in super::REGION_KINDS {
            let Some(shape) = super::kind_shape(kind, &opening_limits(), &opening_policy()) else {
                continue;
            };
            let shape = shape.expect("the build's limits admit each shape");
            let datagrams = matches!(
                kind,
                RegionKind::UdpListener | RegionKind::Group | RegionKind::OtherGroup
            );
            let opens_none = cfg!(all(wz_config_lays_out, not(feature = "gossip"))) && datagrams;
            assert_eq!(shape.streams, streams && !opens_none, "{kind:?}: {shape:?}");
        }
    }

    /// Every shape of session the build opens has its region, laid out under the limits a session
    /// opens under when its config states none, in each layout the build holds, the opening
    /// policy's first: a build whose config lays no session out opens every one by them, and one
    /// that may opens by its config the same
    /// (`a_listener_of_the_preset_reserves_the_arena_of_its_region`). Turned red by a shape the
    /// build's limits refuse, by regions laid out under other limits than the opening's, or by a
    /// layout missing or laid out twice.
    #[test]
    fn every_shape_of_the_build_has_its_region_under_the_opening_limits() {
        assert_eq!(PRESET.refused(), None);
        let regions: &wz_capi_coop::arena::OpenRegions = &PRESET;
        let shapes = preset_shapes(&opening_limits(), &opening_policy());
        assert_eq!(regions.regions().len(), shapes.len() * PRESET_LAYOUTS);
        let layouts = preset_layouts(&opening_limits());
        assert_eq!(&layouts[..shapes.len()], &shapes[..]);
        for (region, shape) in regions.regions().iter().zip(&layouts) {
            assert_eq!(*region, shape.and_then(region_of), "{shape:?}");
        }
        for (at, shape) in layouts.iter().enumerate() {
            assert!(
                layouts.iter().skip(at + 1).all(|other| other != shape),
                "layout {at} is laid out again"
            );
        }
    }

    /// A listener whose config selects each value of `held-publish-drop` the build allows opens:
    /// by a region laid out for that value, or by its own rows where a config may lay its session
    /// out. Turned red by regions laid out under the opening policy alone
    /// in a build whose opens walk no plan, which refuse a session that selects another value.
    #[cfg(all(feature = "peer", feature = "config-policy"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_listener_opens_under_each_held_publish_drop_the_build_allows() {
        use super::{z_session_drop, z_session_move};
        use wz_session_core::policy::HeldPublishDrop;
        use wz_session_core::policy_binding::PolicyValue;
        let domain = <HeldPublishDrop as PolicyValue>::DOMAIN;
        let mut opened = 0;
        for (value, id) in <HeldPublishDrop as PolicyValue>::ALL
            .iter()
            .zip(<HeldPublishDrop as PolicyValue>::IDS)
        {
            if !domain.contains(*value) {
                continue;
            }
            let id = std::ffi::CString::new(*id).expect("a policy value's id");
            let mut session = super::listening_on_loopback_with(|config| {
                // SAFETY: the config is live and loaned for the call; both texts end in a NUL.
                let stated = unsafe {
                    crate::config_policy::zext_config_set_policy(
                        config,
                        c"held-publish-drop".as_ptr(),
                        id.as_ptr(),
                    )
                };
                assert_eq!(stated, crate::result::Z_OK, "{id:?}");
            });
            // SAFETY: a live session of this test, dropped once.
            unsafe { z_session_drop(z_session_move(&mut session)) };
            opened += 1;
        }
        assert_eq!(opened, domain.len(), "every value the build allows opened");
    }

    /// The limits every session of the build opens under hold no count past the build's value of
    /// its limit: each table the arena lends at the open has the build's value as its capacity, on
    /// every system the cooperative engine runs on (`limits-lent-at-open`), and the opening is laid
    /// out inside it, so an image whose Kconfig states fewer (an MCU's) lays its regions out at its
    /// own. Turned red by an entity count sized only where the build's tables are fixed, which
    /// leaves an opening's count past the rows an image's arena lends and refuses the image's
    /// region when it is compiled.
    #[test]
    fn the_opening_limits_hold_no_count_past_the_builds_values() {
        use wz_session_core::caps;
        use wz_session_core::limit_binding::{LimitSpec, LimitValue};
        use wz_session_core::limits::{
            MaxDeclaredKeyexprs, MaxFaces, MaxLivelinessSubscriptions, MaxLocalTokens,
            MaxMatchingListeners, MaxPendingQueries, MaxQueriers, SESSION_LIMITS,
        };

        assert_eq!(MaxLocalTokens::CAPACITY, Some(caps::MAX_LOCAL_TOKENS));
        assert_eq!(
            MaxLivelinessSubscriptions::CAPACITY,
            Some(caps::MAX_LIVELINESS_SUBSCRIPTIONS)
        );
        assert_eq!(MaxQueriers::CAPACITY, Some(caps::MAX_QUERIERS));
        assert_eq!(
            MaxMatchingListeners::CAPACITY,
            Some(caps::MAX_MATCHING_LISTENERS)
        );
        assert_eq!(MaxPendingQueries::CAPACITY, Some(caps::MAX_PENDING_QUERIES));
        assert_eq!(
            MaxDeclaredKeyexprs::CAPACITY,
            Some(caps::MAX_DECLARED_KEYEXPRS)
        );
        assert_eq!(MaxFaces::CAPACITY, Some(caps::MAX_FACES));
        let opening = opening_limits();
        for entry in SESSION_LIMITS.iter() {
            let Some(capacity) = entry.capacity() else {
                continue;
            };
            match entry.value_in(&opening) {
                LimitValue::Integer(value) => assert!(
                    value <= capacity,
                    "{}: the build opens at {value}, past the build's {capacity}",
                    entry.id()
                ),
                LimitValue::Unbounded => {
                    panic!("{}: unbounded past the build's {capacity}", entry.id())
                }
            }
        }
    }

    /// No two shapes of the build are one, and the first is the dial role's, a client's and a
    /// peer's that listens on nothing: each kind of session names its own region, so a shape
    /// listed twice would lay one region out twice. Turned red by a shape listed twice or the dial
    /// role's moved after a listener's.
    #[test]
    fn the_builds_shapes_are_each_their_own_and_the_dial_roles_comes_first() {
        let shapes = preset_shapes(&opening_limits(), &opening_policy());
        let shapes: Vec<_> = shapes
            .iter()
            .map(|shape| shape.expect("the build's limits admit each shape"))
            .collect();
        assert_eq!(shapes.first().map(|shape| shape.listens), Some(0));
        assert_eq!(shapes.first().map(|shape| shape.groups), Some(0));
        for (at, shape) in shapes.iter().enumerate() {
            assert!(
                shapes.iter().skip(at + 1).all(|other| other != shape),
                "shape {at} is listed again"
            );
        }
    }

    /// A session of one link and no group, the dial role's, holds two chain buffers in its pool
    /// where its link rejoins in its own buffers (`reassembly-router` off), one for each
    /// reliability, whatever more the build states: no chain of that session can take a third.
    /// Turned red by a pool laid out at `REASSEMBLY_CHAINS` past what the link claims.
    #[cfg(not(feature = "reassembly-router"))]
    #[test]
    fn the_dial_roles_pool_of_chains_is_one_buffer_a_reliability() {
        let limits = opening_limits();
        let stated = limits.reassembly_chains().most().unwrap_or(usize::MAX);
        assert!(
            stated > 2,
            "CONTROL: the build states more than a link claims"
        );
        let chains = wz_capi_coop::arena::link_buffers(
            1,
            super::pico_unicast_batch(&limits),
            super::LINKS_OPEN_STREAMS,
            &limits,
        )
        .expect("the build's batch")
        .chains;
        assert_eq!(chains, 2);
    }

    /// Where the build scouts, the dial role's shape is listed twice, the one that dials the
    /// endpoints its config lists first and the one whose walk looks its node up after it, and no
    /// other shape looks up: it dials the endpoints a look takes of the node it finds, and takes no
    /// byte more than the region of one that lists as many, its looks taking a transmit slot, or
    /// holds the lookup's place whole where a slot is too short for it. Turned red by the
    /// looked-up shape asked first, which a session that lists its endpoints would open by, by one
    /// of another number of endpoints than the open's look states (`crate::scout::look_ask`), or
    /// by a lookup's place laid out in every region.
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    #[test]
    fn the_dial_roles_shape_that_looks_up_follows_the_one_that_lists() {
        let shapes: Vec<_> = preset_shapes(&opening_limits(), &opening_policy())
            .iter()
            .map(|shape| shape.expect("the build's limits admit each shape"))
            .collect();
        let (Some(listed), Some(looked)) = (shapes.first().copied(), shapes.get(1).copied()) else {
            panic!("a scouting build holds two shapes of the dial role: {shapes:?}");
        };
        assert!(
            !listed.looks_up,
            "CONTROL: the dial role's first shape lists its endpoints"
        );
        let listed = PlanShape {
            dials: super::LOOKED_UP_DIALS,
            ..listed
        };
        assert_eq!(looked, listed.looking_up());
        assert_eq!(shapes.iter().filter(|shape| shape.looks_up).count(), 1);
        let bytes = |shape| {
            region_of(shape)
                .expect("both shapes of the dial role lay out")
                .reserved_bytes()
                .expect("the region's bytes")
        };
        let (listed, looked) = (bytes(listed), bytes(looked));
        assert!(
            looked == listed || looked >= listed + crate::scout::LOOKUP_PLACE.size(),
            "{looked} B for the looked-up dial role, {listed} B for the listed one"
        );
    }

    /// A session of the preset's config that listens on a stream endpoint, under the opening
    /// limits and policy, reserves the bytes the build's region of its shape holds: by that region
    /// where the build lays one out, and where it does not by the walk of its config, which lays the
    /// region's plan out (`wz-capi-coop`'s
    /// `the_walk_of_a_config_lays_out_the_region_of_its_shape`). Turned red by a walk that lays
    /// out a row, a cell or a place of this ABI's the region does not, or by an open whose config
    /// differs from the region's shape in a number the plan reads.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_listener_of_the_preset_reserves_the_arena_of_its_region() {
        use super::{
            engine_ref, kind_shape, listening_on_loopback, session_handle, z_session_drop,
            z_session_loan, z_session_move,
        };
        use wz_capi_coop::arena::RegionSet;

        let listener = kind_shape(RegionKind::Listener, &opening_limits(), &opening_policy())
            .expect("a peer build listens");
        let regions: &wz_capi_coop::arena::OpenRegions = &PRESET;
        let at = super::KIND_PLACES[super::RegionKind::Listener as usize]
            .map(usize::from)
            .expect("a peer build holds a listener's region");
        let region = regions
            .region_at(at)
            .expect("the build lays its listener out");
        assert_eq!(
            Ok(region),
            listener.and_then(region_of).as_ref(),
            "CONTROL: the region is the listener's own"
        );
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let opened = engine_ref(handle.expect("an open session has its handle")).arena_bytes();
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
        assert_eq!(Some(opened), region.reserved_bytes());
    }

    /// The block each shape of session the build opens takes, by part: the engine's bytes, the
    /// image's head with the application's rows, and the arena's tables and the places the engine
    /// and this ABI keep beside them; the keys' blocks count with the head and the rows. What names the pages a process wrote of a session's block
    /// (`docs/size/steps/listener-face-at-open.md`, section 8). Run with `cargo test -p
    /// wz-capi-pico --lib the_block_of_each_shape_by_part_measured -- --ignored --nocapture` under
    /// the features and limits of the build to read.
    #[test]
    #[ignore = "a measurement printed for reading, not a check"]
    fn the_block_of_each_shape_by_part_measured() {
        const PAGE: usize = 4096;
        let limits = opening_limits();
        let regions: &wz_capi_coop::arena::OpenRegions = &PRESET;
        std::println!(
            "block-part: engine {} B",
            core::mem::size_of::<super::Engine>()
        );
        for (region, shape) in regions
            .regions()
            .iter()
            .zip(preset_shapes(&limits, &opening_policy()))
        {
            let (Ok(region), Ok(shape)) = (region, shape) else {
                continue;
            };
            let block = super::Engine::image_block_layout(region, &limits)
                .expect("the image lies in memory")
                .size();
            let reserved = region.reserved_bytes().expect("the region's bytes");
            let tables = wz_capi_coop::arena::ArenaPlan::planned(shape, &limits)
                .expect("the shape's tables lay out")
                .reserved_bytes()
                .expect("the tables' bytes");
            std::println!(
                "block-part: {shape:?}: block {block} B, {} pages; head, application rows and \
                 keys {} B; arena {reserved} B, its tables {tables} B and its places {} B",
                block.div_ceil(PAGE),
                block - reserved,
                reserved - tables,
            );
        }
    }

    /// What one pending get more takes of the arena of each shape the build opens: the regions laid
    /// out under the opening limits against the same with one pending get fewer, so the difference is
    /// every row a pending get takes (its row in each table of gets and of legs, the place of this
    /// ABI's record and its flag), and what a build's `MAX_PENDING_QUERIES` of `at` would add to each
    /// session's arena by it. Run with `cargo test -p wz-capi-pico --lib
    /// the_arena_one_pending_get_takes_measured -- --ignored --nocapture` under the features of the
    /// build to read.
    #[cfg(feature = "query")]
    #[test]
    #[ignore = "a measurement printed for reading, not a check"]
    fn the_arena_one_pending_get_takes_measured() {
        use super::{Engine, HostLinks, PRESET_SHAPES};
        use wz_session_core::caps;
        use wz_session_core::limit_binding::LimitValue;
        use wz_session_core::limits::SESSION_LIMITS;

        const AT: usize = 10_000;
        let limits = opening_limits();
        let entry = SESSION_LIMITS
            .iter()
            .find(|entry| entry.id() == "MAX_PENDING_QUERIES")
            .expect("the build reads MAX_PENDING_QUERIES");
        let mut fewer = limits;
        entry
            .select(
                &mut fewer,
                LimitValue::Integer(caps::MAX_PENDING_QUERIES.saturating_sub(1)),
            )
            .expect("the limit is read by the session")
            .expect("one fewer is admitted");
        let regions = |limits| {
            Engine::open_regions_over::<HostLinks, PRESET_SHAPES>(
                limits,
                preset_shapes(&limits, &opening_policy()),
                crate::session_places::engine_places(),
            )
        };
        let (at_build, one_fewer) = (regions(limits), regions(fewer));
        let (at_build, one_fewer): (
            &wz_capi_coop::arena::OpenRegions,
            &wz_capi_coop::arena::OpenRegions,
        ) = (&at_build, &one_fewer);
        for ((built, fewer), shape) in at_build
            .regions()
            .iter()
            .zip(one_fewer.regions())
            .zip(preset_shapes(&limits, &opening_policy()))
        {
            let built = built.as_ref().expect("the shape's region lays out");
            let fewer = fewer.as_ref().expect("the shape's region lays out");
            let shape = shape.expect("the build's limits admit each shape");
            let bytes = built.reserved_bytes().unwrap_or(usize::MAX);
            let one = bytes.saturating_sub(fewer.reserved_bytes().unwrap_or(usize::MAX));
            let more = AT
                .saturating_sub(caps::MAX_PENDING_QUERIES)
                .saturating_mul(one);
            std::println!(
                "pending-get: {shape:?}: region {bytes} B at {} pending, {one} B each, +{more} B at {AT}",
                caps::MAX_PENDING_QUERIES,
            );
        }
    }

    /// The arena each session the build opens reserves, by the region of its shape: the shape, the
    /// rows of its tables under the opening limits by layer, and row by row where the build keeps a
    /// list of them (one that lays plans out at the open, `config-limits` or `config-document`); the
    /// bytes those tables take and the bytes the region reserves, the engine's places and the ABI's
    /// after the tables; then the bytes a real open of a listener reserved against its region's,
    /// which are one whether the open took the region whole or walked its config. Run with `cargo test -p wz-capi-pico
    /// --lib the_arena_a_listening_session_opens_by_row_measured -- --ignored --nocapture` under
    /// the features and limits of the build to read.
    #[cfg(feature = "peer")]
    #[test]
    #[ignore = "a measurement printed for reading, not a check"]
    #[cfg(feature = "link-tcp")]
    fn the_arena_a_listening_session_opens_by_row_measured() {
        use super::{
            engine_ref, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_capi_coop::arena::{ArenaPlan, RegionSet};

        let limits = opening_limits();
        let regions: &wz_capi_coop::arena::OpenRegions = &PRESET;
        for (region, shape) in regions
            .regions()
            .iter()
            .zip(preset_shapes(&limits, &opening_policy()))
        {
            let region = region.as_ref().expect("the shape's region lays out");
            let shape = shape.expect("the build's limits admit each shape");
            let tables = ArenaPlan::planned(shape, &limits).expect("the shape's tables lay out");
            std::println!("arena-region: {shape:?}");
            std::println!("arena-region:   transport {:?}", tables.transport());
            std::println!("arena-region:   session {:?}", tables.session());
            #[cfg(any(feature = "config-limits", feature = "config-document"))]
            for row in tables.rows() {
                std::println!(
                    "arena-region:   {:<36} {:<52} {:>6} x {:>7} = {:>9}",
                    row.part(),
                    row.basis(),
                    row.count,
                    row.entry_bytes,
                    row.bytes().unwrap_or(usize::MAX),
                );
            }
            std::println!(
                "arena-region:   tables {}, region {}",
                tables.reserved_bytes().unwrap_or(usize::MAX),
                region.reserved_bytes().unwrap_or(usize::MAX)
            );
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let opened = engine_ref(handle.expect("an open session has its handle")).arena_bytes();
        let laid = super::KIND_PLACES[super::RegionKind::Listener as usize]
            .and_then(|at| regions.region_at(usize::from(at)).ok())
            .and_then(|region| region.reserved_bytes())
            .unwrap_or(usize::MAX);
        std::println!("arena-region: a listener's open reserved {opened}, its region {laid}");
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}

/// What the regions of a build whose config may lay a session out are held to: a session takes one
/// where its config lays out what the build laid the region out from.
#[cfg(all(test, wz_preset_regions, wz_config_lays_out))]
mod config_region_tests {
    use super::*;
    use crate::config::Z_CONFIG_CONNECT_KEY;
    use wz_capi_coop::arena::PlanShape;

    /// The kind of session a config of `entries` opens, and what the engine lays it out from over
    /// the host's links, as the open makes its input.
    fn laid_out_by(entries: &[(u8, &str)]) -> (RegionKind, PlanShape) {
        let mut cfg = ConfigState::default();
        for (key, value) in entries {
            assert_eq!(cfg.insert(*key, value), Z_OK, "{value}");
        }
        let mut stated = crate::config_limits::Stated::OPENING;
        let open = open_config(&cfg);
        let mut endpoints = ReadEndpoints::unread();
        let answer = read_open(&cfg, &open, &mut endpoints, stated.at());
        let reading = match &answer {
            Ok(reading) => reading,
            Err(refused) => panic!("{entries:?}: refused with {}", refused.code()),
        };
        assert!(
            stated.limits == opening_limits(),
            "CONTROL: a config that states no limit"
        );
        let mut judged = core::mem::MaybeUninit::uninit();
        let judged = match JudgedOpen::of(&cfg, reading, ValuePlace::new(&mut judged)) {
            Ok(judged) => judged,
            Err(code) => panic!("{entries:?}: refused with {code}"),
        };
        let mut beside = OpenBeside::none();
        #[cfg(feature = "session-groups")]
        let mut listed = Vec::new();
        let mut config = core::mem::MaybeUninit::uninit();
        let mut input = core::mem::MaybeUninit::uninit();
        let input = match state_input(
            InputAsk {
                purpose: crate::open_purpose::OpenPurpose::SESSION,
                under: OpenUnder {
                    judged: &judged,
                    snapshots: OpenSnapshots::resolved(reading.policy.get(), &stated.limits),
                    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                    app_driven: false,
                },
            },
            &mut beside,
            #[cfg(feature = "session-groups")]
            &mut listed,
            #[cfg(feature = "config-e2e")]
            &mut None,
            (ValuePlace::new(&mut config), None),
            ValuePlace::new(&mut input),
        ) {
            Ok(input) => input,
            Err(code) => panic!("{entries:?}: refused with {code}"),
        };
        let policy = reading.policy.get();
        let kind = config_kind(reading.group.is_some(), &input.config, &input.asks, policy);
        let shape = PlanShape::of(&input.config, &input.asks, input.endpoints.groups)
            .under_held_publish_drop(policy.held_publish_drop())
            .over::<PicoLinks>();
        // An open that takes its block before it reads the config takes it for that kind and shape.
        #[cfg(wz_open_ahead)]
        {
            let counted = CountedOpen::of(&cfg, reading.open, policy);
            assert_eq!(counted.kind(policy), kind, "{entries:?}");
            assert_eq!(
                counted.shape(&cfg, policy, &stated.limits),
                Some(shape),
                "{entries:?}"
            );
        }
        (kind, shape)
    }

    /// Whether the build's region of the kind `entries` open is laid out from what their config
    /// lays the session out from, which names the kind too.
    fn takes_its_region(entries: &[(u8, &str)]) -> (RegionKind, bool) {
        let (kind, shape) = laid_out_by(entries);
        let laid = kind_shape(kind, &opening_limits(), &opening_policy());
        (kind, laid == Some(Ok(shape)))
    }

    /// A config of each kind that states nothing more than its endpoint is laid out from what the
    /// build laid its region out from, so its open takes that and walks no config: a client that
    /// dials, a session that listens and dials or not, on a stream or `udp/`, and a group's member.
    /// Turned red by a number of the config a kind's shape states another of (`kind_shape`), which
    /// leaves every session of the kind to the walk with nothing refused.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_config_of_each_kind_is_laid_out_as_the_region_of_its_kind() {
        const PEER: (u8, &str) = (Z_CONFIG_MODE_KEY, "peer");
        const DIALS: (u8, &str) = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        assert_eq!(
            takes_its_region(&[(Z_CONFIG_MODE_KEY, "client"), DIALS]),
            (RegionKind::DialRole, true)
        );
        #[cfg(feature = "peer")]
        {
            const LISTENS: (u8, &str) = (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448");
            assert_eq!(
                takes_its_region(&[PEER, LISTENS]),
                (RegionKind::Listener, true)
            );
            assert_eq!(
                takes_its_region(&[PEER, LISTENS, DIALS]),
                (RegionKind::DiallingListener, true)
            );
        }
        #[cfg(feature = "udp-listen")]
        {
            const LISTENS: (u8, &str) = (Z_CONFIG_LISTEN_KEY, "udp/127.0.0.1:7448");
            assert_eq!(
                takes_its_region(&[PEER, LISTENS]),
                (RegionKind::UdpListener, true)
            );
            assert_eq!(
                takes_its_region(&[PEER, LISTENS, DIALS]),
                (RegionKind::DiallingUdpListener, true)
            );
        }
        #[cfg(feature = "multicast-transport")]
        assert_eq!(
            takes_its_region(&[PEER, (Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=lo")]),
            (RegionKind::Group, true)
        );
    }

    /// A config that names no link is laid out from what the region of a session that looks its
    /// node up was: with rows for the endpoints of the node its look takes. Turned red by a region
    /// of another number of endpoints than `crate::scout::look_ask` states.
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    #[test]
    fn a_config_that_names_no_link_is_laid_out_as_the_region_that_looks_up() {
        assert_eq!(
            takes_its_region(&[(Z_CONFIG_MODE_KEY, "client")]),
            (RegionKind::LookedUp, true)
        );
    }

    /// A session of more endpoints than its kind's region dials is laid out from another shape, so
    /// its open walks its config: the region is no session's but one laid out as it was. Turned red
    /// by a comparison that leaves the endpoints out.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    #[test]
    fn a_config_of_two_endpoints_is_laid_out_by_no_region() {
        if OPEN_DIALS < 2 {
            return;
        }
        let (_, taken) = takes_its_region(&[
            (Z_CONFIG_MODE_KEY, "peer"),
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7448"),
        ]);
        assert!(!taken);
    }
}

#[cfg(all(test, wz_preset_regions))]
mod region_kind_tests {
    use super::preset_region_tests::region_of;
    use super::{
        kind_shape, opening_limits, opening_policy, region_kind, region_place, RegionKind, PRESET,
        PRESET_LAYOUTS, REGION_KINDS,
    };
    use wz_capi_coop::DialSet;
    use wz_session_core::policy::HeldPublishDrop;
    use wz_session_core::policy_binding::PolicyValue;

    /// The kind of session an open makes its config in: a group's member where it joins a group, a
    /// listener on `udp/` or a stream, dialling or not, before what it dials; a peer that dials
    /// several endpoints each a peer of its own where the build holds that shape; else the dial
    /// role's, looking its node up or not; a `udp/` listen of a build with no udp listener is any
    /// listener's, as it binds no udp port. Turned red by a kind read off another fact of the open,
    /// by a listener or a group read as a dialler, or by a `udp/` listen read as a udp port's in
    /// a build that has no shape for one, whose open over the program's transport is then refused.
    #[test]
    fn an_open_names_the_kind_its_config_is_made_in() {
        let policy = opening_policy();
        let kind = |group, listens, udp, dials, set, looks| {
            region_kind(group, listens, udp, dials, set, looks, &policy)
        };
        assert_eq!(
            kind(false, 0, 0, 1, DialSet::FirstAnswering, false),
            RegionKind::DialRole
        );
        assert_eq!(
            kind(false, 0, 0, 0, DialSet::FirstAnswering, true),
            RegionKind::LookedUp
        );
        #[cfg(feature = "peer")]
        assert_eq!(
            kind(false, 1, 0, 0, DialSet::FirstAnswering, false),
            RegionKind::Listener
        );
        #[cfg(feature = "peer")]
        assert_eq!(
            kind(false, 1, 0, 1, DialSet::FirstAnswering, false),
            RegionKind::DiallingListener,
            "a listener that dials is a listener"
        );
        // A build without `peer` is refused a listener before its kind is asked, so it asks for
        // none: the dial role's is the one kind it names.
        #[cfg(not(feature = "peer"))]
        assert_eq!(
            kind(false, 1, 1, 1, DialSet::FirstAnswering, false),
            RegionKind::DialRole,
            "a client build names no listener's kind"
        );
        // A set of endpoints each a peer of its own is a build's that holds peers.
        #[cfg(feature = "peer")]
        assert_eq!(
            kind(false, 1, 0, 3, DialSet::Every, false),
            RegionKind::DiallingListener,
            "a listener that dials every endpoint as a peer of its own is a listener"
        );
        // A udp port is bound by a build with the udp listener alone; in one without it, a `udp/`
        // listen (the program's transport's) is laid out as any listener's.
        #[cfg(feature = "peer")]
        let (udp, dialling_udp) = if cfg!(feature = "udp-listen") {
            (RegionKind::UdpListener, RegionKind::DiallingUdpListener)
        } else {
            (RegionKind::Listener, RegionKind::DiallingListener)
        };
        #[cfg(feature = "peer")]
        assert_eq!(kind(false, 1, 1, 0, DialSet::FirstAnswering, false), udp);
        #[cfg(feature = "peer")]
        assert_eq!(
            kind(false, 1, 1, 1, DialSet::FirstAnswering, false),
            dialling_udp
        );
        #[cfg(feature = "peer")]
        assert_eq!(
            kind(false, 0, 0, 1, DialSet::Every, false),
            RegionKind::DialRole,
            "one endpoint dialled is the dial role's"
        );
        assert_eq!(
            kind(false, 0, 0, 3, DialSet::FirstAnswering, false),
            RegionKind::DialRole,
            "alternatives are the dial role's"
        );
        #[cfg(feature = "peer")]
        assert_eq!(
            kind(false, 0, 0, 3, DialSet::Every, false),
            if super::DIALLED_PEER_SHAPES != 0 {
                RegionKind::DialledPeer
            } else {
                RegionKind::DialRole
            }
        );
        #[cfg(feature = "multicast-transport")]
        assert_eq!(
            kind(true, 0, 0, 0, DialSet::FirstAnswering, false),
            RegionKind::Group,
            "a member of the group under the opening policy"
        );
    }

    /// Each kind of session the build holds names the region laid out for its shape, and one it
    /// holds none of names the place past the build's regions, where no region is taken. Turned
    /// red by a kind whose place is another kind's, or by a kind the build lacks that names a
    /// region.
    #[test]
    fn each_kind_names_the_region_of_its_shape() {
        let (limits, policy) = (opening_limits(), opening_policy());
        let regions: &wz_capi_coop::arena::OpenRegions = &PRESET;
        let mut held = 0;
        for kind in REGION_KINDS {
            let at = region_place(kind, &policy);
            match kind_shape(kind, &limits, &policy) {
                Some(shape) => {
                    held += 1;
                    let region = regions
                        .regions()
                        .get(at)
                        .and_then(|region| region.as_ref().ok())
                        .unwrap_or_else(|| panic!("{kind:?}: no region at {at}"));
                    assert_eq!(Ok(region), shape.and_then(region_of).as_ref(), "{kind:?}");
                }
                None => assert!(
                    at >= regions.regions().len(),
                    "{kind:?}: the build holds none, yet it names {at}"
                ),
            }
        }
        assert!(held > 0, "CONTROL: the build holds the dial role's");
    }

    /// A session under each value of `held-publish-drop` the build allows names the region of its
    /// kind laid out under that value, or, where the build lays out the opening policy's layout
    /// alone and the value moves the shape, the place past its regions; a value the build does
    /// not allow is never selected. Turned red by a layout read in another order than the build
    /// lays its regions out in (`held_publish_drop_layout`).
    #[test]
    fn each_held_publish_drop_names_the_region_laid_out_under_it() {
        let limits = opening_limits();
        let regions: &wz_capi_coop::arena::OpenRegions = &PRESET;
        let laid = kind_shape(RegionKind::DialRole, &limits, &opening_policy())
            .expect("a build dials")
            .expect("the dial role's shape");
        let mut named = 0;
        for value in <HeldPublishDrop as PolicyValue>::ALL {
            let mut policy = opening_policy();
            if policy.select_held_publish_drop(*value).is_err() {
                continue;
            }
            let at = region_place(RegionKind::DialRole, &policy);
            let moved = laid.under_held_publish_drop(*value);
            match regions.regions().get(at) {
                Some(region) => {
                    named += 1;
                    assert_eq!(*region, region_of(moved), "{value:?}");
                }
                None => assert!(
                    PRESET_LAYOUTS == 1 && moved != laid,
                    "{value:?}: no region named, yet the build lays one out for it"
                ),
            }
        }
        assert!(
            named > 0,
            "CONTROL: the opening policy's value names its region"
        );
    }
}

/// The node clock the cooperative engine's open builds in its place for a session under
/// `policy`: where the session holds one (`crate::session_ext::holds_node_clock`), a clock that
/// stamps whatever the role, as a pico session's timestamps come from its own zid, under the bound
/// the process's runtime holds (`process`), since a pico session holds its limits alone; where it
/// holds none, no clock, and a sample takes the system clock's time ordered by the session's last
/// time given.
#[cfg(any(feature = "advanced", feature = "clock-source"))]
fn coop_node_clock_ask(
    policy: &SessionPolicy,
    process: &wz_session_core::process_limits::ProcessRows,
) -> Option<wz_capi_coop::NodeClockAsk> {
    crate::session_ext::holds_node_clock(policy).then_some(wz_capi_coop::NodeClockAsk {
        enabled: wz_node_time::node_clock::TimestampingEnabled::all(true),
        limits: wz_node_time::node_clock::NodeClockLimits::BUILD,
        // zenoh-pico reads no environment, so the bound is stated here and `UHLC_MAX_DELTA_MS`,
        // which moves an unstated one, moves nothing: `CLOCK_MAX_FORWARD_STEP_MS` as
        // `zext_runtime_limits_apply_document` states it, else the build's.
        max_delta_ms: Some(process.clock_max_forward_step_ms()),
        // pico's config has no such key: upstream's default, which stamps such a Put again.
        drop_future_timestamp: false,
    })
}

/// What the steps of an open past its session's place read of the open. The session they step is
/// in its place in the session's arena, so this is all of the open a step's caller holds.
// A few bytes, which each frame of the open answers the next in a register: what else the open is
// stated by lies with its statement (`OpenStated`).
#[derive(Clone, Copy)]
struct Opening {
    /// How far the open takes the first dial before it returns.
    until: wz_capi_coop::OpenUntil,
    /// The read task starts with the open.
    #[cfg(feature = "multi-thread")]
    start_read_task: bool,
    /// The links and the read task wait for the program's start (`zext_session_start`).
    #[cfg(feature = "open-declared")]
    start_later: bool,
    /// What the declarations made into the session as it was opened answered ([`BeforeLinks`]).
    #[cfg(feature = "open-declared")]
    declared: ZResult,
    /// The admin space starts with the open.
    #[cfg(feature = "admin-space")]
    start_admin_space: bool,
}

impl Opening {
    /// Whether the session's links and read task wait for the program's start.
    fn starts_later(&self) -> bool {
        #[cfg(feature = "open-declared")]
        let later = self.start_later;
        #[cfg(not(feature = "open-declared"))]
        let later = false;
        later
    }
}

/// What the open holds beside its engine's input while the engine is assembled: the
/// joins the input names and does not hold. Filled by the stage that makes the input ([`state_input`]).
struct OpenBeside<'t> {
    /// The texts are the config's, in a build where no other member names one too.
    _texts: core::marker::PhantomData<&'t str>,
    /// The group the listen key names.
    #[cfg(feature = "multicast-transport")]
    keyed: Option<wz_capi_port::group::GroupJoin<&'t str>>,
}

impl<'t> OpenBeside<'t> {
    /// Nothing named yet. Made by a function and not held as a constant, whose every byte, those
    /// of a group no one named among them, would lie in the image and be copied from there.
    #[inline]
    const fn none() -> Self {
        Self {
            _texts: core::marker::PhantomData,
            #[cfg(feature = "multicast-transport")]
            keyed: None,
        }
    }

    /// The groups the session joins, in the order of their slots: `listed`, those the config's
    /// rows join, the listen key's first, or that one alone where no row is stated.
    fn groups<'a>(
        &'a self,
        #[cfg(feature = "session-groups")] listed: &'a [wz_capi_port::group::GroupJoin<&'t str>],
    ) -> &'a [wz_capi_port::group::GroupJoin<&'t str>] {
        #[cfg(feature = "session-groups")]
        if !listed.is_empty() {
            return listed;
        }
        #[cfg(feature = "multicast-transport")]
        return self.keyed.as_slice();
        #[cfg(not(feature = "multicast-transport"))]
        &[]
    }
}

/// What each stage of an open past its config's reading reads of it.
#[derive(Clone, Copy)]
struct OpenUnder<'t, 'cfg> {
    judged: &'t JudgedOpen<'t, 'cfg>,
    /// The policies and the limits the session runs under. Handed as the snapshots and not as the
    /// two references: a region build's carry nothing, so the stage reads the build's own as
    /// constants and not out of the image.
    #[cfg(not(any(feature = "config-policy", feature = "config-limits")))]
    snapshots: OpenSnapshots,
    #[cfg(any(feature = "config-policy", feature = "config-limits"))]
    snapshots: OpenSnapshots<'t>,
    /// Whether the application drives the session.
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    app_driven: bool,
}

/// What the stage that makes the engine's input reads of the open ([`state_input`]).
struct InputAsk<'t, 'cfg> {
    purpose: crate::open_purpose::OpenPurpose,
    under: OpenUnder<'t, 'cfg>,
}

/// The engine's input of what the open read, written at `place`, its config at `config_at`, in the
/// block `ahead` where the open took one, the joins it names kept in `beside` and the table of the
/// config's `zext/e2e` in `e2e`: every value the config's numbers are computed from is this stage's.
/// Never inlined: its frame has returned before the engine is prepared, which reads the input and
/// what it names alone.
#[inline(never)]
fn state_input<'p, 'a, 't: 'a, 'cfg: 't>(
    ask: InputAsk<'t, 'cfg>,
    beside: &'a mut OpenBeside<'t>,
    #[cfg(feature = "session-groups")] listed: &'a mut Vec<wz_capi_port::group::GroupJoin<&'t str>>,
    #[cfg(feature = "config-e2e")] e2e: &mut Option<
        wz_session_core::kept::Shared<crate::config_e2e::SessionE2e>,
    >,
    (mut config_at, ahead): (
        ValuePlace<'a, wz_capi_coop::CoopConfig>,
        Option<wz_capi_coop::open_ahead::AheadRef<'a>>,
    ),
    place: ValuePlace<'p, wz_capi_coop::open_source::OpenInput<'a>>,
) -> Result<ValueWritten<'p, wz_capi_coop::open_source::OpenInput<'a>>, ZResult> {
    let InputAsk {
        purpose,
        under:
            OpenUnder {
                judged,
                snapshots,
                #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                app_driven,
            },
    } = ask;
    let reading = judged.reading;
    let (policy, limits) = (snapshots.policy(), snapshots.limits());
    // Where the walk takes its endpoints: the configured ones, or with neither locator configured
    // those of the first node its lookup finds (`crate::scout::look_ask`), looked up again after a
    // loss under the session's `lookup-after-loss` policy, as pico's reopen runs the whole open
    // again; a build without scouting was refused such a config by the reading. The lookup runs
    // under the snapshot of the open it finds a node for.
    // Written first, in the config's own place, and the rest of the config round it: its refusal is
    // the first of this stage's, and its value is never one of this frame's.
    // SAFETY: the address of a field of the config the place is for.
    let dial_place = unsafe { config_at.part(|at| core::ptr::addr_of_mut!((*at).dial_from)) };
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    let dial_from = match &judged.look {
        Some(look) => crate::scout::look_ask(look, policy, dial_place)?,
        None => dial_place.write(wz_capi_coop::DialFrom::Listed),
    };
    #[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
    let dial_from = dial_place.write(wz_capi_coop::DialFrom::Listed);
    let dial_whatami = reading.open.dial_whatami;
    let group = reading.group;
    // The table of the config's `zext/e2e`, made from the statement the document door judged,
    // before anything is dialled or bound.
    #[cfg(feature = "config-e2e")]
    let sample_judge = match judged.e2e {
        Some(statement) => {
            let clock = crate::config_e2e::E2eClock::of(
                #[cfg(feature = "time-base")]
                judged.time_base,
            );
            let shared = e2e.insert(crate::config_e2e::SessionE2e::shared(statement, clock)?);
            let judge = wz_capi_coop::SessionSampleJudge::of(shared.clone());
            Some(judge.map_err(|_| crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)?)
        }
        None => None,
    };
    // A build without the multicast transport was refused a group by the reading.
    #[cfg(not(feature = "multicast-transport"))]
    debug_assert!(group.is_none());
    // Of a listen list, each address kept has its entry's share.
    #[cfg(feature = "listen-set")]
    let listen_shares = judged
        .listen_shares
        .kept(reading.endpoints.listen_rows.iter().copied())
        .ok_or(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID)?;
    let (tx_queue, sn_resolution) = pico_link_policy(policy, limits);
    let tx_queue = judged
        .waits
        .over(tx_queue, limits, stated_window_us(policy, limits));
    let link_rx = pico_link_rx(policy, limits);
    // pico's config carries ONE listen locator, so the session listens on that one or none,
    // unless it names the group the session joins.
    #[cfg(feature = "multicast-transport")]
    let keyed = group.map(|endpoint| wz_capi_port::group::GroupJoin {
        endpoint,
        profile: pico_group(sn_resolution, limits),
        is_shm: false,
        declarations: group_declarations(policy),
        // The one group the listen key names is the first of the session's groups.
        slot: wz_session_core::link_restriction::LinkSlot::group(0),
        loopback: None,
    });
    // The groups the config's rows join, after the key's, each in the slot its place names and
    // with what its row states over the session's.
    #[cfg(feature = "session-groups")]
    if !reading.groups().is_empty() {
        *listed = session_group_joins(
            keyed,
            reading.groups(),
            pico_group(sn_resolution, limits),
            group_declarations(policy),
        )?;
    }
    #[cfg(feature = "multicast-transport")]
    {
        beside.keyed = keyed;
    }
    // The unicast endpoints: those the reading left to dial, which a lookup's walk writes in their
    // place where it states none, and the one it states to listen on.
    let listen_list = wz_capi_coop::open_source::Counted::of(
        reading.endpoints.listens.iter().map(RowText::written),
    );
    let dial_list = &reading.endpoints.dialled;
    let dial_set = dial_set(dial_whatami, dial_list.count != 0);
    // A datagram link reads into a buffer of the batch the session advertises, as pico's UDP link
    // reads into one of its `BATCH_UNICAST_SIZE`: no peer's batch is larger once the two have
    // negotiated, and a node pays its batch for each link and not the largest datagram.
    // A session that listens on nothing holds the one link it dials, as pico's client holds its
    // one transport, so its arena lays out the buffers and the tables of no other face, unless it
    // is a peer that dials several endpoints, each a peer of its own; one that listens holds as
    // many peers as its limits admit, pico's `Z_LISTEN_MAX_CONNECTION_NB` at the pico preset, the
    // one it dials among them (`faces_beside_dial_role`). A limit over the build's is refused as
    // the open's arena refuses one, as it refuses handshakes waiting past its limit, the faces'
    // asked first: the two are admitted with one refusal of them.
    let admitted = faces_beside_dial_role(listen_list.count, dial_list.count, dial_set, limits)
        .and_then(|faces| Ok((faces, wz_capi_coop::arena::admitted_handshakes(limits)?)));
    let (max_faces, accept_pending) = match admitted {
        Ok(admitted) => admitted,
        Err(refused) => return Err(purpose.refused(&wz_capi_coop::OpenError::Arena(refused))),
    };
    // The process's snapshot, which `zext_runtime_limits_apply_document` states before the first
    // machine and this open takes.
    let process_rows = purpose.process_rows();
    let interfaces = wz_session_core::link::InterfaceBounds::of(&process_rows);
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    let node_clock = coop_node_clock_ask(policy, &process_rows);
    #[cfg(not(any(feature = "advanced", feature = "clock-source")))]
    let node_clock: Option<wz_capi_coop::NodeClockAsk> = None;
    // A read waits on the link as long as pico's socket receive times out: what the endpoint
    // dialled states, where the program makes the read, and the build's time otherwise. A thread's
    // read shows the program nothing of its wait, and a peer beside a listener is read by the
    // build's time in pico too (`vendor/zenoh-pico/src/link/unicast/tcp.c` @
    // `ret = _z_tcp_open(socket, sys_endpoint, Z_CONFIG_SOCKET_TIMEOUT);`).
    let idle_wait_ms = pico_socket_timeout(limits);
    #[cfg(not(feature = "multi-thread"))]
    let idle_wait_ms = if reading.endpoints.listens.is_empty() {
        reading.endpoints.read_wait.ms(idle_wait_ms)
    } else {
        idle_wait_ms
    };
    // A step of a session the application drives waits for nothing, the application waiting on its
    // own host instead.
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    let idle_wait_ms = if app_driven { 0 } else { idle_wait_ms };
    let reconnect = pico_reconnect(policy, limits, dial_whatami);
    // The endpoints' texts where the config and the reading keep them, which the engine
    // writes into its rows as it assembles the session: judged here, before the assembly's frame,
    // by the batch the config states below.
    let beside: &'a OpenBeside<'t> = beside;
    let groups = beside.groups(
        #[cfg(feature = "session-groups")]
        listed,
    );
    let endpoints = unicast_endpoints(&reading.endpoints.dials, &reading.endpoints.listens, groups);
    let texts = endpoints.judge(wz_capi_coop::open_source::TextBatch::of(
        pico_unicast_batch(limits),
    ));
    // What the open alone reads, which the engine keeps none of.
    let asks = wz_capi_coop::OpenAsks {
        endpoints: *dial_list,
        // A peer's stated endpoints are each a peer of its own; a client's alternatives.
        dial_set,
        zid: reading.zid,
        // The node's own address the config states, which heads a zid the engine derives.
        owned_address: judged.owned_address,
        // The word of the session's time base, which its assembly sets
        // (`Session::assemble_timed`).
        clock_moves: None,
        // The clock pico's session stamps with, whatever its role, in the engine's place.
        node_clock,
        interfaces,
        // zenoh-pico has no namespace.
        namespace: None,
        // zenoh-pico compresses no batch.
        compression: None,
        // zenoh-pico authenticates no peer.
        usrpwd: None,
        pubkey: None,
        handshake_offer: None,
        // zenoh-pico holds one link to a peer and runs no multilink extension.
        max_links: None,
        // zenoh-pico's peer answers no Scout.
        scout_answer: None,
        // The judge of the end-to-end protection the config's document states.
        #[cfg(feature = "config-e2e")]
        sample_judge,
        // zenoh-pico judges no sample it receives.
        #[cfg(not(feature = "config-e2e"))]
        sample_judge: None,
    };
    let write_config = |at: *mut CoopConfig| {
        wz_session_core::write_fields!(at, CoopConfig {
            persistence: reading.persistence.engine(),
            whatami: dial_whatami,
            // The numbers of pico's value build switches, as the open's snapshot holds
            // them: the batch size and lease its InitSyn carries (`BATCH_UNICAST_SIZE`,
            // `Z_TRANSPORT_LEASE`), the largest message it rejoins (`FRAG_MAX_SIZE`), how
            // often its keepalive speaks (`Z_TRANSPORT_LEASE_EXPIRE_FACTOR`) and its
            // handshake's receive deadline (`Z_TRANSPORT_CONNECT_TIMEOUT`).
            batch_size: pico_unicast_batch(limits),
            lease_ms: pico_lease_ms(limits),
            keep_alive: pico_keep_alive(limits),
            sn_resolution: sn_resolution,
            link_rx: link_rx,
            // Built in the dialect below (`pico_link_policy`).
            tx_queue: tx_queue,
            timeouts: pico_session_timeouts(limits),
            open_timeout_ms: pico_open_timeout_ms(limits),
            redial_ms: reconnect.map(|(wait, _)| wait),
            reconnect: reconnect.map_or(wz_capi_coop::Reconnect::AT_ONCE, |(_, pace)| pace),
            idle_wait_ms: idle_wait_ms,
            // The bounds of an accept are the session's limits: the faces it holds besides
            // its dial (`MAX_FACES`) and the handshakes under way (`MAX_ACCEPT_PENDING`), at
            // the pico preset pico's own, ten peers and one handshake at a time.
            listen: listen_list,
            accept_pending: accept_pending,
            #[cfg(feature = "listen-set")]
            listen_shares: listen_shares,
            #[cfg(not(feature = "listen-set"))]
            listen_shares: Default::default(),
            max_faces: max_faces,
            // The group the listen endpoint names, when it names one.
            groups: groups.len(),
            // A peer this session meets as a peer is told the Final of the initial interest
            // after its replay, over its first transport only where its policy says so.
            initial_final: initial_final(policy),
            // The pico ABI reads which reply keys a query accepts as zenoh-pico does: only a
            // bare `_anyke`, and each token of a liveliness get judged against its key.
            reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect::Pico,
            // zenoh-pico's wire where it and zenoh write an act apart: a get's consolidation
            // in pico's numbers, a query's Final with no QoS of its query's, nothing asked of
            // a peer's new link for its liveliness subscribers, and a close that tells the
            // peers of its links nothing.
            wire_dialect: PICO_WIRE_DIALECT,
            // The header states what a liveliness subscriber and a get are told of a key, whichever
            // session holds the token on it, so the session's own count beside its peers', each token
            // told. zenoh-pico's session tells and asks its peers alone (the cells
            // `z_liveliness_declare_subscriber 0 scene-own-token` and
            // `z_liveliness_get 0 scene-own-token`).
            #[cfg(feature = "liveliness")]
            liveliness_to_self: Some(wz_capi_coop::LivelinessToSelf::EachToken),
            #[cfg(not(feature = "liveliness"))]
            liveliness_to_self: None,
            // zenoh-pico bounds no interest of the session's beside its own get's timeout.
            interest_timeout: None,
            // How the session gossips, from its document's `scouting/gossip` keys; its open waits
            // for the nodes the gossip names for upstream's `scouting/delay`, which the
            // document's door does not read.
            #[cfg(feature = "gossip")]
            gossip: reading.gossip.map(wz_capi_coop::GossipAsk::of),
            // zenoh-pico has no gossip: its peers are introduced by scouting alone.
            #[cfg(not(feature = "gossip"))]
            gossip: None,
            // zenoh-pico's sessions forward between none of their faces.
            node: None,
            node_at_south: None,
            // zenoh-pico's unicast transport is the universal one: it offers neither QoS nor the
            // lean transport.
            transport_mode: None,
            // zenoh-pico's read, lease and keep-alive are futures of one executor, so a
            // callback that blocks stops its keep-alives too (`vendor/zenoh-pico/src/api/api.c`
            // @ `z_result_t zp_start_lease_task(`, a no-op beside the read task's start). A session
            // whose `lease-beside-read` policy is on sends them from a task of the engine's own,
            // not by turns of this ABI's, which is what this asks.
            lease_beside_read: None,
            // zenoh-pico names no region.
            region: None,
            // zenoh-pico judges nothing a peer sends.
            traffic_policy: None,
            shared_memory: None,
            #[cfg(feature = "peer-slots")]
            peer_slots: (!judged.peer_slots.is_empty())
                .then_some(wz_capi_coop::SessionPeerSlots(judged.peer_slots)),
            // zenoh-pico names no peer's links.
            #[cfg(not(feature = "peer-slots"))]
            peer_slots: None,
            // zenoh-pico keeps no transport counters.
            stats: None,
        } in_place {
            // Written above, before anything after it could refuse the open.
            dial_from => |_at: *mut wz_capi_coop::DialFrom| {},
        });
    };
    dial_from.keep();
    // The engine's config, written where the caller gave it a place: the session's own, or one the
    // open moves it to the session from.
    // SAFETY: `write_config` names every field, or it does not compile, and writes each at the
    // pointer it is given; the one it leaves was written there and kept.
    let config = unsafe { config_at.write_with(write_config) };
    Ok(place.write(wz_capi_coop::open_source::OpenInput {
        // What each link states apart from the session's, which the session binds to its endpoints
        // and reads where it makes each link and joins each group.
        #[cfg(feature = "link-settings")]
        link_settings: judged.link_settings,
        ahead,
        // Under the session limits the config states, which the engine's tables are held to, where
        // the reading stated them: the open writes them once, into the session.
        ..wz_capi_coop::open_source::OpenInput::judged(config, asks, limits, endpoints, texts)
    }))
}

/// What an open of this build takes past its session's arena under the limits its regions are laid
/// out under; none in a build that takes no block ahead (`wz_capi_coop::open_ahead`).
#[cfg(wz_open_ahead)]
const AHEAD_ROWS: Option<wz_capi_coop::open_ahead::AheadRows> =
    Engine::ahead_rows(&opening_limits());

/// The session's block, taken before `cfg` is read, of the session its links and limits are counted to
/// ([`CountedOpen`]) over the stacks they ride: the reading then writes what it reads where the
/// session keeps it, and refuses what it refuses. None for a session of another shape than its kind's
/// region, whose open asks for its block once the config is read; for a plan, which asks its memory
/// once and counts it; for a session of a region of the program's, whose block is the region's; for a
/// mode the reading refuses; and where the memory gives none so (`ArenaMemory::takes_ahead`). Never
/// inlined: its frame has returned before the config is read.
#[cfg(wz_open_ahead)]
#[inline(never)]
fn ahead_of(
    cfg: &ConfigState,
    open: &OpenConfig<'_>,
    purpose: crate::open_purpose::OpenPurpose,
) -> Option<wz_capi_coop::open_ahead::OpenAhead<OpenRoom>> {
    let rows = AHEAD_ROWS?;
    if !purpose.opens() {
        return None;
    }
    #[cfg(feature = "object-pool-region")]
    if cfg.region.is_some() {
        return None;
    }
    let policy = cfg.policies.policy();
    let policy = policy.get();
    let counted = CountedOpen::of(cfg, open, policy);
    #[cfg(feature = "app-transport")]
    let storage = PRESET_OPEN.over_stacks_of(cfg, open, counted.group);
    #[cfg(not(feature = "app-transport"))]
    let storage = PRESET_OPEN.over_host();
    Engine::take_ahead(
        &wz_capi_coop::arena::OpenStorage {
            memory: storage.memory,
            plan: storage.plan.at(region_place(counted.kind(policy), policy)),
        },
        rows,
        |limits| {
            #[cfg(feature = "config-limits")]
            let mut held = crate::process_pool::Held::LEAST;
            resolve_limits(
                cfg,
                crate::config_limits::StatedAt {
                    limits,
                    #[cfg(feature = "config-limits")]
                    held: &mut held,
                },
            )
            .ok()?;
            counted.shape(cfg, policy, limits)
        },
    )
}

/// What a config states of the links its session opens, counted off the texts of its endpoints before
/// any is judged: what the session's kind and its shape are told by before the config is read, each by
/// the body the open tells it by once it is ([`config_kind`], [`PlanShape::of`]). Of a config the
/// reading refuses it says nothing that holds.
///
/// [`PlanShape::of`]: wz_capi_coop::arena::PlanShape::of
#[cfg(wz_open_ahead)]
struct CountedOpen<'cfg> {
    /// The group the session joins by its keys ([`group_opened`]).
    group: Option<&'cfg str>,
    dials: wz_capi_coop::open_source::Counted,
    listens: wz_capi_coop::open_source::Counted,
    whatami: WhatAmI,
    /// Whether the session looks its node up, naming no link.
    looks_up: bool,
}

#[cfg(wz_open_ahead)]
impl<'cfg> CountedOpen<'cfg> {
    fn of(cfg: &ConfigState, open: &OpenConfig<'cfg>, policy: &SessionPolicy) -> Self {
        use wz_capi_coop::open_source::Counted;
        let group = group_opened(open.listen, open.joins_group(), open.connect, policy);
        let whatami = open.dial_whatami;
        // A client that joins a group opens none of its other alternatives.
        let opens = |_: &&str| group.is_none() || whatami != WhatAmI::Client;
        let dialled = open.connect.iter().filter(|dial| group != Some(*dial));
        #[cfg(feature = "listen-set")]
        let listed = open.listen_each();
        #[cfg(not(feature = "listen-set"))]
        let listed = open.listen.into_iter();
        // The first alone names a group; a client build is refused a listener.
        let listed = listed
            .skip(usize::from(open.joins_group()))
            .filter(|_| cfg!(feature = "peer"));
        Self {
            group,
            dials: Counted::of(dialled.filter(opens)),
            listens: Counted::of(listed.filter(opens)),
            whatami,
            looks_up: names_no_link(cfg, open)
                && SessionFlags::of(cfg).is_ok_and(|flags| flags.scouting),
        }
    }

    /// Which endpoints the session's dials reach ([`dial_set`]).
    fn dial_set(&self) -> wz_capi_coop::DialSet {
        dial_set(self.whatami, self.dials.count != 0)
    }

    /// The kind of the session under `policy` ([`region_kind`]).
    fn kind(&self, policy: &SessionPolicy) -> RegionKind {
        region_kind(
            self.group.is_some(),
            self.listens.count,
            self.listens.udp,
            self.dials.count,
            self.dial_set(),
            self.looks_up,
            policy,
        )
    }

    /// The shape the engine lays the session of `cfg` out in under `policy` and `limits`, the
    /// config's: none where the limits admit none, and for one that joins the groups of its rows
    /// (`crate::session_groups`), which no region of the build is laid out for.
    fn shape(
        &self,
        cfg: &ConfigState,
        policy: &SessionPolicy,
        limits: &SessionLimits,
    ) -> Option<wz_capi_coop::arena::PlanShape> {
        use wz_capi_coop::arena::{admitted_handshakes, PlanShape};
        #[cfg(feature = "session-groups")]
        if crate::session_groups::states_groups(cfg) {
            return None;
        }
        // A test that stands up a scouting group of its own looks there, by a place no region holds.
        #[cfg(all(test, any(feature = "scout", feature = "scout-mcu")))]
        if self.looks_up && crate::scout_world::lookup().is_some() {
            return None;
        }
        #[cfg(not(any(feature = "gossip", feature = "session-groups")))]
        let _ = cfg;
        let batch = pico_unicast_batch(limits);
        let shape = PlanShape::dial_only(self.dials.count, batch, policy);
        #[cfg(feature = "multicast-transport")]
        let shape = if self.group.is_some() {
            let group = pico_multicast_batch(limits) as usize;
            PlanShape {
                dials: shape.dials,
                ..PlanShape::joining(batch, group, group_declarations(policy), policy)
            }
        } else {
            shape
        };
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        let shape = if self.looks_up {
            PlanShape {
                dials: LOOKED_UP_DIALS,
                ..shape.looking_up()
            }
        } else {
            shape
        };
        #[cfg(feature = "gossip")]
        let shape = if self.whatami != WhatAmI::Client
            && crate::gossip::policy_at_open(&cfg.policies.document_gossip(), self.whatami)
                .is_ok_and(|gossip| gossip.is_some())
        {
            shape.gossiping()
        } else {
            shape
        };
        let (listens, dials) = (self.listens, self.dials);
        let shape = PlanShape {
            listens: listens.count,
            #[cfg(feature = "udp-listen")]
            udp_listens: listens.udp,
            max_faces: faces_beside_dial_role(listens.count, dials.count, self.dial_set(), limits)
                .ok()?,
            accept_pending: if listens.count == 0 {
                0
            } else {
                admitted_handshakes(limits).ok()?
            },
            ..shape
        };
        Some(shape.opening(dials, listens).over::<PicoLinks>())
    }
}

/// What the first step of an open ([`place_in`]) holds of its config while the session is assembled,
/// each a place it writes: they lie where `wz_capi_coop::open_ahead` has room for them, in the
/// session's block or a frame, and in no frame the assembly runs under where it is the block. Each
/// value's borrows end with the step, whatever they are; its place is as long. The room is held to
/// [`Self::MOST`].
struct OpenRoom {
    endpoints: core::mem::MaybeUninit<ReadEndpoints<'static>>,
    reading: core::mem::MaybeUninit<OpenReading<'static, 'static>>,
    judged: core::mem::MaybeUninit<JudgedOpen<'static, 'static>>,
    beside: core::mem::MaybeUninit<OpenBeside<'static>>,
    stated: core::mem::MaybeUninit<OpenStated<'static, 'static>>,
    engine: core::mem::MaybeUninit<EngineRoom>,
}

impl OpenRoom {
    /// The most bytes of it: one batch as zenoh-pico states it (`BATCH_UNICAST_SIZE` in
    /// `vendor/zenoh-pico/CMakeLists.txt`), which the buffer of a session's first link holds in every
    /// build that states no shorter one. A longer room lies in no such buffer
    /// (`wz_capi_coop::Session::take_ahead`), and each open would hold it, its config and its limits
    /// in a frame.
    const MOST: usize = 2048;
}

// Asked of every build, those whose open holds the room in a frame among them.
const _: () = assert!(
    core::mem::size_of::<OpenRoom>() <= OpenRoom::MOST,
    "what an open holds beside its config is longer than its first link's buffer"
);

/// What a session's engine is prepared of, and, in the same bytes, the engine prepared
/// ([`prepare_stated`]): the first is over as the second is written.
struct EngineRoom {
    input: core::mem::MaybeUninit<wz_capi_coop::open_source::OpenInput<'static>>,
    parts: core::mem::MaybeUninit<LinkParts<'static>>,
    making: core::mem::MaybeUninit<EngineMaking<'static, 'static>>,
}

/// A session of this build whose engine is still to be made.
type PreparedSession = wz_capi_coop::Prepared<PicoLinks, SessionClockOf, Callbacks>;

/// What the assembly of a session ([`assemble_stated`]) leaves for the steps after it.
struct AssembledOpen<'a> {
    opening: Opening,
    /// The session, its engine not made: what is declared before its links goes into its tables
    /// first.
    #[cfg(feature = "open-declared")]
    prepared: ValueWritten<'a, PreparedSession>,
    /// Its handle, in its place, which stands while the session does.
    #[cfg(feature = "open-declared")]
    handle: core::ptr::NonNull<PicoSessionHandle>,
    _room: core::marker::PhantomData<&'a mut ()>,
}

/// The first step of the open ([`place_in`]), its config read into the session's block where the
/// build takes one before it reads ([`ahead_of`]), and into a frame apart elsewhere
/// (`wz_capi_coop::open_ahead::read_into`).
///
/// # Safety
/// As [`place_in`]'s.
#[inline(never)]
unsafe fn place_session(
    zs: *mut z_owned_session_t,
    placed: OpenOf,
    options: *const z_open_options_t,
    #[cfg(feature = "open-declared")] before: &mut Option<&mut dyn BeforeLinks>,
) -> Result<Opening, ZResult> {
    #[cfg(feature = "open-declared")]
    let start_later = (before.as_ref()).is_some_and(|before| before.starts_later());
    let open = open_config(&placed);
    #[cfg(wz_open_ahead)]
    let mut ahead = match &open {
        Ok(open) => ahead_of(&placed, open, placed.purpose()),
        Err(_) => None,
    };
    #[cfg(not(wz_open_ahead))]
    let mut ahead = None;
    wz_capi_coop::open_ahead::read_into(&mut ahead, |places| {
        #[cfg(all(test, wz_open_ahead))]
        open_ahead_tests::READS.with_borrow_mut(|reads| reads.push(places.ahead.is_some()));
        let assembled = place_in(
            zs,
            &placed,
            &open,
            options,
            #[cfg(feature = "open-declared")]
            start_later,
            places,
        )?;
        #[cfg(feature = "open-declared")]
        let opening = assembled.built(before);
        #[cfg(not(feature = "open-declared"))]
        let opening = assembled.opening;
        Ok(opening)
    })
}

#[cfg(feature = "open-declared")]
impl AssembledOpen<'_> {
    /// Make the engine of the session, once what `before` declares is in its tables, which the
    /// engine takes as they stand. The declarations stand on the frame of the open's first step
    /// alone, those the session was assembled in having returned.
    ///
    /// # Safety
    /// Called once, and nothing else reaches the session.
    #[inline(always)]
    unsafe fn built(mut self, before: &mut Option<&mut dyn BeforeLinks>) -> Opening {
        let handle = self.handle.as_ref();
        if let Some(before) = before.as_mut() {
            self.opening.declared = before.declare(handle);
        }
        build_assembled(self.prepared, handle);
        self.opening
    }
}

#[cfg(all(test, wz_open_ahead))]
pub(crate) mod open_ahead_tests {
    use super::*;
    use crate::config::Z_CONFIG_CONNECT_KEY;

    std::thread_local! {
        /// Whether each reading of a config the opens of the thread made was into a block taken
        /// before it, in their order.
        pub(crate) static READS: core::cell::RefCell<Vec<bool>> =
            const { core::cell::RefCell::new(Vec::new()) };
    }

    /// What the first step of an open of `entries` answers, and [`READS`] of it. The step opens no
    /// link; the session it made is dropped.
    fn placed(entries: &[(u8, &str)]) -> (Option<ZResult>, Vec<bool>) {
        READS.take();
        // SAFETY: the config and the session are this frame's, each used as its door asks.
        let refused = unsafe {
            let mut config = core::mem::zeroed();
            assert_eq!(crate::z_config_default(&mut config), Z_OK);
            for (key, value) in entries {
                let value = std::ffi::CString::new(*value).expect("no NUL in a config's value");
                let config = crate::z_config_loan_mut(&mut config);
                let code = crate::zp_config_insert(config, *key, value.as_ptr());
                assert_eq!(code, Z_OK, "{value:?}");
            }
            let mut session = core::mem::zeroed();
            let config = taken_config(&mut session, crate::z_config_move(&mut config));
            let refused = place_session(
                &mut session,
                OpenOf::Session(config.expect("a config")),
                core::ptr::null(),
                #[cfg(feature = "open-declared")]
                &mut None,
            )
            .err();
            z_session_drop(z_session_move(&mut session));
            refused
        };
        (refused, READS.take())
    }

    /// The session of each kind of open lies in the block taken before its config was read: one that
    /// dials, one that listens, one that does both, over a stream and over `udp/`, a group's member and
    /// one that looks its node up. A group's first buffer holds one datagram, so where the open holds more
    /// beside its config than that its member is given no block ahead and reads its config once, apart
    /// (`Session::take_ahead`). Turned red by a count that names another kind or shape than the
    /// open does, by rows counted under other limits than the open's, or by a count of the links' queues
    /// that is not the open's: each session then asks for its block while another is taken for it.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn an_open_lies_in_the_block_it_took_before_it_read_its_config() {
        const DIALS: (u8, &str) = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let lies = |entries: &[(u8, &str)]| {
            assert_eq!(placed(entries), (None, vec![true]), "{entries:?}");
        };
        lies(&[(Z_CONFIG_MODE_KEY, "client"), DIALS]);
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        lies(&[(Z_CONFIG_MODE_KEY, "client")]);
        #[cfg(feature = "peer")]
        {
            const PEER: (u8, &str) = (Z_CONFIG_MODE_KEY, "peer");
            const LISTENS: (u8, &str) = (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448");
            lies(&[PEER, LISTENS]);
            lies(&[PEER, LISTENS, DIALS]);
            #[cfg(feature = "udp-listen")]
            {
                const LISTENS: (u8, &str) = (Z_CONFIG_LISTEN_KEY, "udp/127.0.0.1:7448");
                lies(&[PEER, LISTENS]);
                lies(&[PEER, LISTENS, DIALS]);
            }
            #[cfg(feature = "multicast-transport")]
            {
                const JOINS: (u8, &str) = (Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=lo");
                #[cfg(feature = "raweth-transport")]
                let datagram = usize::from(wz_session_core::raweth_link::TAGGED_FRAME_BUDGET);
                #[cfg(not(feature = "raweth-transport"))]
                let datagram = wz_session_core::link::UDP_LINK_MTU;
                let slot = opening_limits().pico_multicast_batch_bytes().min(datagram);
                let buffer = slot * wz_session_core::caps::LINK_TX_BATCHES;
                let held = size_of::<OpenRoom>();
                assert_eq!(
                    placed(&[PEER, JOINS]),
                    (None, vec![held <= buffer]),
                    "an open that holds {held} bytes over a buffer of {buffer}"
                );
            }
        }
    }

    /// The config of a session is read once, whatever it dials: none, one, and as many as a session of
    /// the build dials, by a client and by a peer that listens or not. Where the build lays a session
    /// out from its config, one that dials more than its kind's region does is read apart, with no
    /// block asked for before it. Turned red by a count of the endpoints that is not the reading's:
    /// the session then asks for its block while another is taken for it.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_config_is_read_once_however_many_places_it_dials() {
        const CLIENT: (u8, &str) = (Z_CONFIG_MODE_KEY, "client");
        #[cfg(feature = "peer")]
        const PEER: (u8, &str) = (Z_CONFIG_MODE_KEY, "peer");
        #[cfg(feature = "peer")]
        const LISTENS: (u8, &str) = (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7446");
        let places: Vec<_> = (0..OPEN_DIALS)
            .map(|at| alloc::format!("tcp/127.0.0.1:{}", 7447 + at))
            .collect();
        let read = |states: &[(u8, &str)], dials: usize, ahead: bool| {
            let dialled = places.iter().take(dials);
            let entries: Vec<_> = (states.iter().copied())
                .chain(dialled.map(|place| (Z_CONFIG_CONNECT_KEY, place.as_str())))
                .collect();
            assert_eq!(placed(&entries), (None, vec![ahead]), "{entries:?}");
        };
        // The dial role's region is a client's, which does not gossip ([`as_built`]).
        #[cfg(feature = "peer")]
        let gossips_apart = {
            let dials = dial_role_shape(&opening_limits(), &opening_policy());
            let dials = dials.expect("a session that dials has a shape");
            cfg!(feature = "gossip") && !EVERY_OPEN_BY_REGION && dials.gossiping() != dials
        };
        for dials in 1..=OPEN_DIALS {
            let ahead = dials <= REGION_DIALS;
            read(&[CLIENT], dials, ahead);
            #[cfg(feature = "peer")]
            read(&[PEER], dials, ahead && !gossips_apart);
            #[cfg(feature = "peer")]
            read(&[PEER, LISTENS], dials, ahead);
        }
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        read(&[CLIENT], 0, true);
        #[cfg(feature = "peer")]
        read(&[PEER, LISTENS], 0, true);
    }

    /// A session of limits of its own is read apart where they size its block, a count of a table's
    /// rows as much as the bytes of its keys, and into the block taken ahead where they size nothing:
    /// a bound asked as an entity is served (`QUERIER_MAX_PENDING_QUERIES`) or a wait. Turned red by
    /// an open that refuses the first or reads it twice, or by a limit that sizes no table and moves
    /// the block.
    #[cfg(all(feature = "link-tcp", feature = "config-limits"))]
    #[test]
    fn a_session_of_limits_of_its_own_is_read_apart_where_they_size_its_block() {
        use crate::config_limits::ZEXT_CONFIG_LIMITS_KEY as LIMITS;
        const DIALS: (u8, &str) = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let of_limits = |limits| placed(&[DIALS, (LIMITS, limits)]);
        assert_eq!(of_limits("PICO_SOCKET_TIMEOUT_MS=0"), (None, vec![true]));
        assert_eq!(
            of_limits("QUERIER_MAX_PENDING_QUERIES=1"),
            (None, vec![true])
        );
        assert_eq!(of_limits("MAX_SUBSCRIPTIONS=1"), (None, vec![false]));
        let keys = alloc::format!("KEY_ARENA_BYTES={}", opening_limits().key_arena_bytes() / 2);
        assert_eq!(of_limits(&keys), (None, vec![false]), "{keys}");
    }

    /// A config refused as it is read is refused with a block taken and read once, and one whose mode
    /// is none before any is taken. Turned red by a refusal read again apart, or by a count made
    /// of a mode no session opens in.
    #[test]
    fn a_config_refused_as_it_is_read_is_read_once() {
        let (refused, reads) = placed(&[(Z_CONFIG_CONNECT_KEY, "no locator")]);
        assert!(refused.is_some());
        assert_eq!(reads, [true]);
        let (refused, reads) = placed(&[
            (Z_CONFIG_MODE_KEY, "neither"),
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
        ]);
        assert!(refused.is_some());
        assert_eq!(reads, [false]);
    }
}

/// The first step of the open: the config `placed` read, every refusal of it answered before
/// anything is acted on, then the engine's input made ([`state_input`]) and what else the session is
/// made of stated ([`state_open`]), and then the session assembled of it ([`assemble_stated`]). The
/// config is read once, by the reading `z_open` shares with the door that describes the open
/// ([`read_open`]). The limits are written at `places`, where the session keeps them or in its
/// caller's frame, and what the reading, the statement and the engine's prepare ([`prepare_stated`])
/// answer in the room beside them ([`OpenRoom`]). So this frame holds little more than their
/// addresses, and each of the five has returned before the next is made: the step is as deep as the
/// deepest of them, not as all. What
/// the steps after it read of the open is the [`AssembledOpen`] it answers, the session's engine made
/// after it has returned.
///
/// # Safety
/// As [`z_open`]'s for `zs` and `options`; the config `placed` lends is live and unchanged for
/// the call.
#[cfg_attr(wz_open_ahead, inline(never))]
#[cfg_attr(not(wz_open_ahead), inline(always))]
unsafe fn place_in<'a>(
    zs: *mut z_owned_session_t,
    placed: &OpenOf,
    open: &Result<OpenConfig<'_>, ZResult>,
    options: *const z_open_options_t,
    #[cfg(feature = "open-declared")] start_later: bool,
    places: wz_capi_coop::open_ahead::ReadPlaces<'a, OpenRoom>,
) -> Result<AssembledOpen<'a>, ZResult> {
    let ahead = places.ahead;
    let wz_capi_coop::open_ahead::LentPlaces {
        limits: limits_at,
        config,
        room,
    } = places.lent();
    // SAFETY: the room is places, none of which promises a value.
    let room = room.assume_init_mut();
    let limits: &mut SessionLimits = limits_at.write(opening_limits());
    #[cfg(feature = "config-limits")]
    let mut held = crate::process_pool::Held::LEAST;
    let mut endpoints =
        ValuePlace::new(place_within(&mut room.endpoints)).write(ReadEndpoints::unread());
    let read = read_open_in(
        placed,
        open,
        &mut endpoints,
        crate::config_limits::StatedAt {
            limits: &mut *limits,
            #[cfg(feature = "config-limits")]
            held: &mut held,
        },
        ValuePlace::new(place_within(&mut room.reading)),
    );
    let reading = or_refuse!(read, OpenRefused::answered);
    #[cfg(feature = "log-sink")]
    crate::unread_settings::tell(placed, &reading);
    #[cfg(all(feature = "log-sink", feature = "multi-thread"))]
    if !options.is_null() && !(*options).executor_task_attributes.is_null() {
        crate::unread_settings::tell_task_attributes("z_open");
    }
    let purpose = placed.purpose();
    // The process pools are one region the open reserves nothing of; an open that states more of
    // a held value than it holds is refused here, by name and counted, before it takes anything.
    #[cfg(feature = "config-limits")]
    let asked = &held;
    // No config of a build without `config-limits` states a held value.
    #[cfg(not(feature = "config-limits"))]
    let asked = &crate::process_pool::Held::LEAST;
    or_refuse!(
        purpose.admit_held(asked),
        crate::process_pool::OpenRefusal::code
    );
    let mut reading = reading;
    let judged = judge(
        placed,
        purpose,
        &mut reading,
        ValuePlace::new(place_within(&mut room.judged)),
    )?;
    let mut beside = ValuePlace::new(place_within(&mut room.beside)).write(OpenBeside::none());
    #[cfg(feature = "session-groups")]
    let mut listed = Vec::new();
    #[cfg(feature = "config-e2e")]
    let mut e2e = None;
    let engine_at = core::ptr::NonNull::from(&mut room.engine);
    // SAFETY: the room's own place, borrowed as long as the room is; its three parts are places, none
    // of which promises a value. Nothing reaches it but through these three until the engine is
    // prepared of them (`prepare_stated`).
    let engine = unsafe { (*engine_at.as_ptr()).assume_init_mut() };
    let under = OpenUnder {
        judged: &judged,
        // The policies and the limits the session runs under, read where the build or the reading
        // holds them.
        snapshots: OpenSnapshots::resolved(judged.reading.policy.get(), limits),
        // Whether the application drives the session, its opening thread its drive thread.
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        app_driven: judged.drive == crate::drive_mode::Drive::Application,
    };
    let input = state_input(
        InputAsk { purpose, under },
        &mut beside,
        #[cfg(feature = "session-groups")]
        &mut listed,
        #[cfg(feature = "config-e2e")]
        &mut e2e,
        (ValuePlace::new(config), ahead),
        ValuePlace::new(place_within(&mut engine.input)),
    )?;
    let (making, mut stated) = state_open(
        options,
        OpenStatement {
            under,
            purpose,
            #[cfg(feature = "open-declared")]
            start_later,
            input,
            parts: &mut engine.parts,
        },
        (
            ValuePlace::new(place_within(&mut engine.making)),
            ValuePlace::new(place_within(&mut room.stated)),
        ),
    )?;
    let prepared = prepare_stated(making, &stated, engine_at)?;
    Ok(assemble_stated(
        zs,
        &mut stated,
        prepared,
        #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
        e2e,
    ))
}

/// The engine of what the open `stated`, prepared of `making` in the session's arena with its links
/// held back and answered at `place`, where `making` and what it names lay: the last step of the open
/// that refuses. A frame of its own where the values lie in the session's block, so the open's deepest
/// step runs over none of the assembly's ([`assemble_stated`]).
///
/// # Safety
/// `place` is borrowed for `'a`, and nothing but `making` reaches it.
#[cfg_attr(wz_open_ahead, inline(never))]
#[cfg_attr(not(wz_open_ahead), inline(always))]
unsafe fn prepare_stated<'a>(
    making: ValueWritten<'_, EngineMaking<'_, '_>>,
    stated: &OpenStated<'_, '_>,
    place: core::ptr::NonNull<core::mem::MaybeUninit<EngineRoom>>,
) -> Result<ValueWritten<'a, PreparedSession>, ZResult> {
    let EngineMaking {
        clocked,
        entropy,
        input,
        key_ids,
        storage,
    } = ValueWritten::into_value(making);
    let policy = stated.under.snapshots.policy();
    match Engine::prepare_timed(clocked, entropy, input, policy, key_ids, storage) {
        Ok(prepared) => {
            // SAFETY: the caller's contract; `making` was taken out of the place, and the input and
            // the links' parts it named went into the engine, whose type borrows nothing of them.
            let place = unsafe { &mut *place.as_ptr() };
            Ok(ValuePlace::new(place_within(place)).write(prepared))
        }
        // Read where the answer holds it: a refusal is never moved out of it to be read.
        Err(ref refused) => {
            #[cfg(feature = "object-pool-region")]
            if let Some(code) = (stated.region_claim.as_ref()).and_then(|claim| claim.short()) {
                return Err(code);
            }
            Err(stated.purpose.refused(refused))
        }
    }
}

/// The engine of the `prepared` session of `handle`, made of its tables as they stand. Never
/// inlined: what the rows are read from again stands in this frame, and not under the declarations
/// made before it.
///
/// # Safety
/// `handle` holds the first holder of `prepared`, and nothing else reaches the session.
#[cfg(feature = "open-declared")]
#[inline(never)]
unsafe fn build_assembled(prepared: ValueWritten<'_, PreparedSession>, handle: &PicoSessionHandle) {
    ValueWritten::into_value(prepared).build_held(engine_held(handle));
    // Before any link is opened, so no call of the program's is made of a session that has not
    // been told.
    #[cfg(all(
        feature = "open-named",
        any(
            feature = "transfer-sender",
            feature = "segment-sender",
            feature = "publication-fallback"
        )
    ))]
    // A session just made has no link that calls into the program, so its value is read.
    if let Ok(value) = crate::session_value::SessionValue::of(engine_held(handle)) {
        value.withhold(handle.ext.unnamed);
    }
}

/// What the statement of an open ([`state_open`]) is made from, each value where the open keeps it,
/// and the places of the values the statement makes.
struct OpenStatement<'a, 't: 'a, 'cfg> {
    under: OpenUnder<'t, 'cfg>,
    purpose: crate::open_purpose::OpenPurpose,
    #[cfg(feature = "open-declared")]
    start_later: bool,
    /// The engine's input ([`state_input`]).
    input: ValueWritten<'a, wz_capi_coop::open_source::OpenInput<'a>>,
    parts: &'a mut core::mem::MaybeUninit<LinkParts<'static>>,
}

/// What a session's engine is prepared of ([`prepare_stated`]): its input and its links' parts,
/// each where the open keeps it, its source of random bytes, its key ids and its memory.
struct EngineMaking<'a, 't: 'a> {
    clocked: wz_capi_coop::session_time::Clocked<'a, 't, crate::coop_host::Clock, LinkSources<'t>>,
    #[cfg(feature = "entropy-source")]
    entropy: crate::entropy::SessionEntropy,
    #[cfg(not(feature = "entropy-source"))]
    entropy: crate::coop_host::Entropy,
    input: ValueWritten<'a, wz_capi_coop::open_source::OpenInput<'a>>,
    key_ids: wz_capi_coop::OpenKeyIds,
    storage: wz_capi_coop::arena::OpenStorage<OpenBy>,
}

/// What the config and the options state of a session beside its engine's making
/// ([`EngineMaking`]).
struct OpenStated<'t, 'cfg> {
    purpose: crate::open_purpose::OpenPurpose,
    /// The sets of links the session numbers, taken of the heap where the open still refuses.
    #[cfg(feature = "entity-link-table")]
    link_sets: crate::link_table::LinkSets,
    under: OpenUnder<'t, 'cfg>,
    #[cfg(wz_limits_told)]
    limits_told: crate::session_ext::LimitsTold,
    opening: Opening,
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    drive_thread: Option<crate::drive_mode::DriveThread>,
    /// The program's region the session's memory is asked of, taken for this open until it ends.
    #[cfg(feature = "object-pool-region")]
    region_claim: Option<crate::session_region::RegionClaim>,
}

/// What the session of the open judged is made of beside its engine's input, written at `places`:
/// the parts of its links and its memory among it. Every refusal but the input's and the engine's own
/// is answered here. Never inlined: its frame has returned before the
/// engine is prepared, whose own is the open's deepest ([`prepare_stated`]), and lies under no
/// reading of the input's texts.
///
/// # Safety
/// As [`z_open`]'s for `options`; the config `from.under` was judged of is live and unchanged for
/// as long as what is written.
#[inline(never)]
unsafe fn state_open<'a, 't: 'a, 'cfg: 't>(
    options: *const z_open_options_t,
    from: OpenStatement<'a, 't, 'cfg>,
    places: (
        ValuePlace<'a, EngineMaking<'a, 't>>,
        ValuePlace<'a, OpenStated<'t, 'cfg>>,
    ),
) -> Result<
    (
        ValueWritten<'a, EngineMaking<'a, 't>>,
        ValueWritten<'a, OpenStated<'t, 'cfg>>,
    ),
    ZResult,
> {
    let (making_at, stated_at) = places;
    let OpenStatement {
        under,
        purpose,
        #[cfg(feature = "open-declared")]
        start_later,
        input,
        parts: parts_at,
    } = from;
    let OpenUnder {
        judged,
        snapshots,
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        app_driven,
    } = under;
    let reading = judged.reading;
    // pico reads the options only when they are given and otherwise takes
    // `z_open_options_default`, whose read task starts.
    #[cfg(feature = "multi-thread")]
    let start_read_task = options.is_null() || (*options).auto_start_read_task;
    // A session the application drives starts no read task, whatever the options say: the
    // default options, which start it, are the ones a NULL hands the open.
    #[cfg(feature = "multi-thread")]
    let start_read_task = start_read_task && judged.drive == crate::drive_mode::Drive::Library;
    // Read only for the admin-space flag, which a build may not have.
    #[cfg(not(feature = "multi-thread"))]
    let _ = options;
    // And its admin space does not start unless asked to.
    #[cfg(feature = "admin-space")]
    let start_admin_space = !options.is_null() && (*options).auto_start_admin_space;
    #[cfg(feature = "app-transport")]
    let app_transport = judged.transport.cloned();
    let key_ids = crate::key_ids::coop_key_ids(
        #[cfg(feature = "key-wire-forms")]
        reading.take_key_ids(),
    );
    let (policy, limits) = (snapshots.policy(), snapshots.limits());
    // Read before the engine is assembled, whose own the limits are from then on.
    #[cfg(wz_limits_told)]
    let limits_told = crate::session_ext::LimitsTold::of(limits);
    // The links of a session the application drives are opened as the opening thread's, its drive
    // thread, over whichever transport the program hands it: the transport may carry the links of
    // other sessions, each called for where its own session is driven. A plan calls the transport
    // from no thread, so it has none.
    #[cfg(all(
        any(feature = "multi-thread", feature = "config-drive"),
        feature = "app-transport"
    ))]
    let drive_thread = if app_driven && purpose.opens() {
        Some(crate::drive_mode::DriveThread::bind(
            app_transport.as_ref(),
        )?)
    } else {
        None
    };
    #[cfg(all(
        any(feature = "multi-thread", feature = "config-drive"),
        not(feature = "app-transport")
    ))]
    let drive_thread = if app_driven && purpose.opens() {
        Some(crate::drive_mode::DriveThread::bind()?)
    } else {
        None
    };
    // The session's links are made over its clock as the engine is assembled (`LinkSources`'s
    // `parts` and `links`), once the drive thread is bound. What of them may be refused without the clock is
    // made here first, in the order the stage would meet it.
    // The TLS of the `quic/` links, of the material the config's keys name for its `tls/` links:
    // material that cannot make it fails the open, as a `tls/` link's does.
    #[cfg(feature = "transport-link-quic")]
    let quic = wz_capi_coop::quic::quic_tls_of_session(&reading.tls).map_err(|refused| {
        crate::tls_config::tell_refused_material::<wz_capi_coop::tls::RustlsTls>(
            judged.material,
            reading.open,
            reading.endpoints,
            reading.tls.session.refuse_empty_roots,
            false,
        );
        material_refused(refused.is_out_of_memory(), refused)
    })?;
    #[cfg(feature = "transport-link-quic")]
    let quic = alloc::boxed::Box::new(quic);
    // Where the arena and its rows come from is the build's (`PRESET_OPEN`), over the stack of
    // links the config chose, or over both, whose cells hold a link of either.
    #[cfg(feature = "app-transport")]
    let storage = match &app_transport {
        None => PRESET_OPEN.over_host(),
        #[cfg(feature = "link-settings")]
        Some(_) if judged.stacks == crate::link_settings::SessionStacks::Both => {
            PRESET_OPEN.over_both()
        }
        Some(_) => PRESET_OPEN.over_app(),
    };
    #[cfg(not(feature = "app-transport"))]
    let storage = PRESET_OPEN.over_host();
    // The region the build laid out for the session's kind, named here, where its config is made,
    // and taken by the open at that name: no region is searched for. Where a config may lay its
    // session out, the open holds the region to what the config lays out and walks it otherwise.
    #[cfg(wz_preset_regions)]
    let storage = wz_capi_coop::arena::OpenStorage {
        memory: storage.memory,
        plan: storage.plan.at(region_place(
            config_kind(reading.group.is_some(), &input.config, &input.asks, policy),
            policy,
        )),
    };
    // A config that names a region of the program's memory has the arena reserved there in place
    // of the build's memory, the region taken for this open until it ends (`crate::session_region`):
    // one held by another open or a session refuses this one before anything is bound or dialled.
    #[cfg(feature = "object-pool-region")]
    let (storage, region_claim) = match judged
        .region
        .filter(|_| purpose.opens())
        .map(|region| region.claim())
    {
        None => (storage, None),
        Some(Some((memory, claim))) => (
            wz_capi_coop::arena::OpenStorage {
                memory,
                plan: storage.plan,
            },
            Some(claim),
        ),
        Some(None) => return Err(crate::session_region::region_held()),
    };
    let storage = wz_capi_coop::arena::OpenStorage {
        memory: purpose.memory(storage.memory),
        plan: storage.plan,
    };
    // Every random byte of the session is drawn from the one source it is handed here: the one the
    // config names, or the system's generator.
    #[cfg(feature = "entropy-source")]
    let entropy = crate::entropy::session_entropy(judged.entropy.cloned());
    #[cfg(not(feature = "entropy-source"))]
    let entropy = crate::coop_host::entropy();
    // The time base the config names, which the session's clock reads and its word is watched
    // from, or none for the host's clock.
    #[cfg(feature = "time-base")]
    let time_base = judged.time_base;
    #[cfg(not(feature = "time-base"))]
    let time_base = None;
    // The session's clock and the parts of its links made over it, those a config may be refused
    // for among them, kept at `parts` until the links themselves are made of them as the engine
    // is assembled.
    let clocked = match (wz_capi_coop::session_time::TimedLinks {
        time_base,
        host: crate::coop_host::clock(),
        links: LinkSources {
            limits,
            #[cfg(any(
                feature = "tls-mbedtls",
                feature = "transport-link-tls",
                feature = "link-dtls"
            ))]
            tls: &reading.tls,
            #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
            carried: judged.carried,
            #[cfg(feature = "transport-link-quic")]
            quic,
            policy,
            #[cfg(feature = "transport-link-ws")]
            accept_pending: input.config.accept_pending,
            #[cfg(feature = "app-transport")]
            app_transport,
            #[cfg(all(
                any(feature = "multi-thread", feature = "config-drive"),
                feature = "app-transport"
            ))]
            drive: drive_thread
                .as_ref()
                .map_or(0, crate::drive_mode::DriveThread::word),
            #[cfg(all(feature = "app-transport", feature = "link-settings"))]
            both_stacks: judged.stacks == crate::link_settings::SessionStacks::Both,
        },
    })
    .clocked(place_within(parts_at))
    {
        Ok(clocked) => clocked,
        // Material that cannot make a link's channel, refused as its keys' malformed value is.
        Err(code) => {
            #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
            crate::tls_config::tell_refused_material::<wz_capi_coop::tls::DefaultChannel>(
                judged.material,
                reading.open,
                reading.endpoints,
                reading.tls.session.refuse_empty_roots,
                true,
            );
            return Err(code);
        }
    };
    // A session the application drives only begins its dial: its steps complete the handshake.
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    let until = if app_driven {
        wz_capi_coop::OpenUntil::DialBegun
    } else {
        wz_capi_coop::OpenUntil::LinkUp
    };
    #[cfg(not(any(feature = "multi-thread", feature = "config-drive")))]
    let until = wz_capi_coop::OpenUntil::LinkUp;
    let opening = Opening {
        until,
        #[cfg(feature = "multi-thread")]
        start_read_task,
        // A session `zext_open` leaves prepared opens no link and starts no read task: its start
        // does.
        #[cfg(feature = "open-declared")]
        start_later,
        #[cfg(feature = "open-declared")]
        declared: Z_OK,
        #[cfg(feature = "admin-space")]
        start_admin_space,
    };
    let making = making_at.write(EngineMaking {
        clocked,
        entropy,
        input,
        key_ids,
        storage,
    });
    let stated = stated_at.write(OpenStated {
        purpose,
        #[cfg(feature = "entity-link-table")]
        link_sets: judged.link_sets.take(),
        under,
        #[cfg(wz_limits_told)]
        limits_told,
        opening,
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        drive_thread,
        #[cfg(feature = "object-pool-region")]
        region_claim,
    });
    Ok((making, stated))
}

/// The session of what the open `stated`, its engine `prepared`: its handle made and written in its
/// place in the session's memory and in `zs`. Never inlined, or its frame would stand under the
/// config's reading, the statement and the prepare ([`place_in`]). It has returned, and the
/// config's place has been given back, before any link is opened.
///
/// # Safety
/// As [`z_open`]'s for `zs`; the config `stated` reads is live and unchanged for the call.
#[inline(never)]
unsafe fn assemble_stated<'a>(
    zs: *mut z_owned_session_t,
    stated: &mut OpenStated<'_, '_>,
    mut prepared: ValueWritten<'a, PreparedSession>,
    #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))] e2e: Option<
        wz_session_core::kept::Shared<crate::config_e2e::SessionE2e>,
    >,
) -> AssembledOpen<'a> {
    let OpenStated {
        // A measure ended at the session's memory: this session is opened.
        purpose: _,
        #[cfg(feature = "entity-link-table")]
        link_sets,
        under:
            OpenUnder {
                judged,
                snapshots,
                #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                app_driven,
            },
        #[cfg(wz_limits_told)]
        limits_told,
        opening,
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        drive_thread,
        #[cfg(feature = "object-pool-region")]
            region_claim: _,
    } = stated;
    use wz_session_core::policy::LinkActivation;
    let reading = judged.reading;
    let policy = snapshots.policy();
    // Nothing of the open refuses from here: what follows states on the session what its tables are
    // made with.
    // The config's closed key set, which every declaration from here on is asked of.
    #[cfg(feature = "key-set-closed")]
    if let Some(catalogue) = judged.key_set {
        prepared.hold_key_set(*catalogue);
    }
    // The engine is made with its links held back: the step that opens them runs once the session
    // is in its place, from a frame that holds none of this one's (`open_placed`).
    // An open that returns before its links hands them on to the first step made of the session,
    // stated on the session here, where the policy is at hand, and read off it by the open's step
    // that would open them (`open_session_links`): a build whose domain leaves the value out holds
    // neither. One the application drives is one before that step.
    let at_first_run = policy.link_activation() == LinkActivation::AtFirstRun;
    if policy.link_activation() != LinkActivation::AtOpen {
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        if *app_driven {
            prepared.driven_by_program();
        }
        if at_first_run {
            prepared.hold_links_to_first_step();
        } else {
            // The open's own step stands the ports and the groups, and leaves the dial.
            opening.until = wz_capi_coop::OpenUntil::PortsStand;
        }
    }
    // A prepared session's wait for its start, which then opens them as its open would have or
    // hands them on to the session's first step.
    #[cfg(feature = "open-declared")]
    if opening.start_later {
        prepared.hold_links_to_start(if at_first_run {
            wz_capi_coop::AfterStart::FirstStep
        } else {
            wz_capi_coop::AfterStart::Open(opening.until)
        });
    }
    let own = prepared.own();
    // The tables are made here for a session that waits for its start too: made at the first door
    // that came to one, every door of every session would ask whether they are, a program's step of
    // it among them, on each turn.
    #[cfg(not(feature = "open-declared"))]
    let engine = ValueWritten::into_value(prepared).build().engine;
    // SAFETY: the holder goes into the handle, whose engine is made before the open's next step
    // ([`build_assembled`]); until then its address and its reach alone are read, and weak holders
    // taken.
    #[cfg(feature = "open-declared")]
    let engine = unsafe { prepared.first_holder() };
    let drive = wz_capi_coop::Session::into_drive(engine);
    #[cfg(feature = "open-declared")]
    let mut handle = core::ptr::NonNull::dangling();
    // The handle is made where it lies, in the place of it the session's memory holds: never a
    // value in this frame.
    // SAFETY: the session handed the place, of `SessionPlace::LAYOUT` and aligned as a span starts,
    // to its one open, and it stands while the session's places do, so while the engine the handle
    // holds does; the handle is made there, and stays. The place of the session's value stands as
    // long.
    let place = unsafe {
        SessionPlace::fill_in(own.handle, |at| {
            PicoSessionHandle::make_in(
                at,
                drive,
                crate::session_ext::ExtParts {
                    mode: reading.open.dial_whatami,
                    stamps: reading.stamps,
                    policy,
                    #[cfg(wz_limits_told)]
                    limits: *limits_told,
                    #[cfg(feature = "entity-link-table")]
                    link_sets: core::mem::take(link_sets),
                    #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
                    e2e,
                    // Which endpoint pico's one transport is opened on, which its admin space
                    // reports as the transport's link.
                    #[cfg(feature = "admin-space")]
                    transport: crate::admin_space::TransportEnd::of(
                        reading.group,
                        reading.endpoints.listens.first().map(RowText::written),
                    ),
                    value: own.value,
                    #[cfg(feature = "open-named")]
                    unnamed: judged.unnamed,
                },
                #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                drive_thread.take(),
                #[cfg(all(feature = "open-declared", feature = "multi-thread"))]
                {
                    opening.start_later && opening.start_read_task
                },
            );
            #[cfg(feature = "open-declared")]
            {
                handle = at;
            }
        })
    };
    *zs = z_owned_session_t {
        _val: place as *mut c_void,
        _cnt: core::ptr::null_mut(),
    };
    AssembledOpen {
        opening: *opening,
        #[cfg(feature = "open-declared")]
        prepared,
        #[cfg(feature = "open-declared")]
        handle,
        _room: core::marker::PhantomData,
    }
}

/// The steps of an open past its session's place (`place_session`), each a frame of its own that
/// has returned before the next is made, so the open's deepest stack is its deepest step's and not
/// the sum of them: the links opened, or held back to the program's start or the session's first
/// step, then the read task and the admin space started. An open ended short, by a declaration of
/// `before`'s refused as the session was placed or by one of these, drops the session, what `before`
/// declared undone first.
///
/// # Safety
/// `zs` holds the session `place_session` placed there and answered `opening` of.
unsafe fn open_placed(
    zs: *mut z_owned_session_t,
    opening: Opening,
    #[cfg(feature = "open-declared")] before: Option<&mut dyn BeforeLinks>,
) -> ZResult {
    let code = steps_past_place(zs, &opening);
    if code == Z_OK {
        return code;
    }
    #[cfg(feature = "open-declared")]
    if let Some(before) = before {
        before.undo();
    }
    z_session_drop(z_session_move(zs));
    code
}

/// [`open_placed`]'s steps: the code of the first that ends the open short.
///
/// # Safety
/// As [`open_placed`]'s.
unsafe fn steps_past_place(zs: *mut z_owned_session_t, opening: &Opening) -> ZResult {
    #[cfg(feature = "open-declared")]
    if opening.declared != Z_OK {
        return opening.declared;
    }
    match open_session_links(zs, opening) {
        Z_OK => start_session(zs, opening),
        code => code,
    }
}

/// The step of an open that opens the placed session's links as far as `opening.until`, or holds
/// them back: a prepared session's to its start, which then opens them as this step would have or
/// hands them on to the session's first step; and to that step under `link-activation`
/// `at-first-run`, whoever makes it. The engine's refusal is answered here, as that of an open which
/// opens its session, so no refusal of the engine's leaves this step's frame.
///
/// # Safety
/// As [`open_placed`]'s.
unsafe fn open_session_links(zs: *mut z_owned_session_t, opening: &Opening) -> ZResult {
    if opening.starts_later() {
        return Z_OK;
    }
    let Some(handle) = session_handle(z_session_loan_mut(zs)) else {
        return Z_OK;
    };
    if handle.drive.opens_by_steps() {
        return Z_OK;
    }
    // Read where the answer holds it: a refusal is never moved out of it to be read.
    match &handle.drive.open_links(opening.until) {
        Ok(()) => Z_OK,
        Err(refused) => coop_open_refusal(refused),
    }
}

/// The step of an open that starts what the open was asked to start, its links opened or held
/// back: the multi-threaded arm's read task, unless the options say not to or the session is
/// prepared, as pico's `z_open` starts its executor
/// (`vendor/zenoh-pico/src/api/api.c` @ `_Z_CLEAN_RETURN_IF_ERR(_z_runtime_start(`), and the admin
/// space where the options ask for it. The code of the first that did not start.
///
/// # Safety
/// As [`open_placed`]'s.
unsafe fn start_session(zs: *mut z_owned_session_t, opening: &Opening) -> ZResult {
    #[cfg(feature = "multi-thread")]
    if opening.start_read_task && !opening.starts_later() {
        let code = read_task_start_code(ReadTaskStartRefused::of_an_open(
            session_handle(z_session_loan_mut(zs))
                .map_or(Ok(()), |handle| handle.drive.start_read_task()),
        ));
        if code != Z_OK {
            return code;
        }
    }
    #[cfg(feature = "admin-space")]
    if opening.start_admin_space {
        let code =
            crate::ffi::step(|| crate::admin_space::zp_start_admin_space(z_session_loan_mut(zs)));
        if code != Z_OK {
            return code;
        }
    }
    #[cfg(not(any(feature = "multi-thread", feature = "admin-space")))]
    let _ = (zs, opening);
    Z_OK
}

/// What the open makes its links of over the session's clock ([`session_links`]): borrowed, what
/// the open goes on to use after it, and moved, what of the request only the links take, the
/// parts a config may be refused for without the clock already made.
struct LinkSources<'a> {
    /// The session limits, whose batch a datagram link reads into.
    limits: &'a SessionLimits,
    /// The material the `tls/` links' secure channel and the `dtls/` links' sessions are made of.
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "link-dtls"
    ))]
    tls: &'a wz_platform::tls_material::SessionTls,
    /// What carries out the behaviours the open states (`crate::carried`), which the secure
    /// channels are made with.
    #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
    carried: crate::carried::Carried,
    /// The TLS the `quic/` links run under.
    // Behind a pointer: rustls' configs of the two roles are longer than all else the parts hold, which
    // lie in the open's room (`OpenRoom::MOST`).
    #[cfg(feature = "transport-link-quic")]
    quic: alloc::boxed::Box<wz_capi_coop::quic::QuicTls>,
    /// The session's policies, under which its `tcp/` sockets are kept alive and its groups are
    /// joined.
    policy: &'a SessionPolicy,
    #[cfg(feature = "transport-link-ws")]
    accept_pending: usize,
    /// The program's transport, whose links' opens wait on the session's clock (`app_clock`).
    #[cfg(feature = "app-transport")]
    app_transport: Option<wz_session_core::app_transport::TransportHold>,
    /// The word of the session's drive thread, on which alone the transport is called for its
    /// links (`SessionTransport::driven_on`); 0 for a session the library drives.
    #[cfg(all(
        any(feature = "multi-thread", feature = "config-drive"),
        feature = "app-transport"
    ))]
    drive: usize,
    #[cfg(all(feature = "app-transport", feature = "link-settings"))]
    both_stacks: bool,
}

/// The parts of a session's links that may be refused, made over its clock, beside what the rest
/// of them are made of ([`session_links`]).
struct LinkParts<'a> {
    stage: LinkSources<'a>,
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "link-dtls"
    ))]
    channels: HostChannels,
}

/// The secure channels of the links over the host's sockets, or their place left unwritten for a
/// session none of whose links takes one ([`LinkSources::parts`]).
#[cfg(any(
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "link-dtls"
))]
struct HostChannels {
    /// Whether the channels lie here whole. A build with no other transport always makes them.
    #[cfg(feature = "app-transport")]
    made: bool,
    /// The secure channel of the `tls/` links over the host's streams.
    #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
    tls: core::mem::MaybeUninit<
        wz_capi_coop::tls::HostTls<crate::coop_host::TcpDial, SessionClockOf>,
    >,
    /// The sessions of the `dtls/` links over the host's UDP sockets.
    #[cfg(feature = "link-dtls")]
    dtls: core::mem::MaybeUninit<crate::coop_host::HostDtls<SessionClockOf>>,
}

#[cfg(any(
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "link-dtls"
))]
impl HostChannels {
    /// Whether the channels lie here whole.
    #[inline(always)]
    fn are_made(&self) -> bool {
        #[cfg(feature = "app-transport")]
        {
            self.made
        }
        #[cfg(not(feature = "app-transport"))]
        {
            true
        }
    }
}

#[cfg(any(
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "link-dtls"
))]
impl Drop for HostChannels {
    #[inline(always)]
    fn drop(&mut self) {
        if self.are_made() {
            // SAFETY: made whole, as the check says, and read by nothing after this.
            #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
            unsafe {
                self.tls.assume_init_drop()
            };
            // SAFETY: as above.
            #[cfg(feature = "link-dtls")]
            unsafe {
                self.dtls.assume_init_drop()
            };
        }
    }
}

/// The code of an open whose TLS makes no channel, `refused` told in the library's log as the library
/// says it: that memory ran out where the library had none to start or to read the material in, and
/// one code for every refusal of the material. Which of the config's keys is at fault is told where
/// the config is read (`crate::tls_config::tell_refused_material`).
#[cfg(any(
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "transport-link-quic"
))]
#[cold]
#[inline(never)]
fn material_refused(out_of_memory: bool, refused: impl core::fmt::Display) -> ZResult {
    wz_session_core::diag_error!("z_open: {refused}");
    if out_of_memory {
        crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
    } else {
        crate::result::Z_EINVAL
    }
}

impl LinkSources<'_> {
    /// Whether a link of the session may ride the host's sockets: not where the program's
    /// transport carries every one.
    #[cfg(all(
        feature = "app-transport",
        any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "link-dtls"
        )
    ))]
    #[inline(always)]
    fn over_host(&self) -> bool {
        #[cfg(feature = "link-settings")]
        if self.both_stacks {
            return true;
        }
        self.app_transport.is_none()
    }

    /// The secure channels of the links over the host's sockets, written at `at`: `Err` with
    /// nothing left there where the material cannot make one.
    ///
    /// # Safety
    /// `at` is valid for writes of a [`HostChannels`], aligned for it and reached by nothing
    /// else.
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "link-dtls"
    ))]
    #[inline(always)]
    unsafe fn make_channels(
        &self,
        clock: &SessionClockOf,
        at: *mut HostChannels,
    ) -> Result<(), ZResult> {
        // The `tls/` link's secure channel over the host's streams, for the dial and the listen,
        // made from the material the config's keys named. A config whose material cannot make a
        // channel (half a listener, a key that is not its chain's) fails the open, as a malformed
        // value does at the keys, and never degrades to a session without the protection asked
        // for. An inbound handshake is timed on the session's clock, as the session's own is.
        #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
        wz_capi_coop::tls::HostTls::<crate::coop_host::TcpDial, SessionClockOf>::from_session_in(
            crate::coop_host::tcp_dial(self.policy),
            self.tls,
            self.carried.pre_shared_keys,
            self.limits.pico_accept_timeout_ms() as u64,
            clock,
            // SAFETY: a field of the caller's place, which nothing else reaches.
            unsafe { &mut *core::ptr::addr_of_mut!((*at).tls) },
        )
        .map_err(|refused| material_refused(refused.is_out_of_memory(), refused))?;
        // The sessions of the `dtls/` links, each of the key its endpoint states: a key the
        // library refuses fails the open, as a `tls/` link's does, and the channel written above
        // is let go of where it lies.
        #[cfg(feature = "link-dtls")]
        {
            let calls = self.carried.dtls;
            let dtls = crate::coop_host::dtls(self.tls, clock, calls).map_err(|refused| {
                // SAFETY: written whole above, reached by nothing else, and read by nothing after.
                unsafe { (*core::ptr::addr_of_mut!((*at).tls)).assume_init_drop() };
                material_refused(refused.is_out_of_memory(), refused)
            })?;
            // SAFETY: a field of the caller's place.
            unsafe { core::ptr::addr_of_mut!((*at).dtls).write(core::mem::MaybeUninit::new(dtls)) };
        }
        Ok(())
    }
}

// SAFETY: the clock goes to the `tls/` links' channel and the `dtls/` links' sessions made here,
// and with them into the links answered alone, and the program's transport's links count their
// waits on a copy of it (`app_clock`).
unsafe impl<'a> wz_capi_coop::session_time::MakeLinks<SessionClockOf> for LinkSources<'a> {
    type Parts = LinkParts<'a>;
    type Links = PicoLinks;
    type Refused = ZResult;

    // Inlined into the open, its one caller, where these parts were made before: they are written
    // at the place the open keeps them.
    #[inline(always)]
    fn parts(
        self,
        clock: &SessionClockOf,
        place: &mut core::mem::MaybeUninit<LinkParts<'a>>,
    ) -> Result<(), ZResult> {
        // Each part is written where the parts lie: no frame holds a copy of it on its way.
        let at = place.as_mut_ptr();
        // A session whose links all ride the program's transport takes no channel of the host's,
        // so one that states no material has none made; material it does state is judged as any
        // session's is.
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "link-dtls"
        ))]
        {
            // SAFETY: a field of the parts' place.
            let channels = unsafe { core::ptr::addr_of_mut!((*at).channels) };
            #[cfg(feature = "app-transport")]
            {
                let made = self.over_host() || self.tls.states_material();
                if made {
                    // SAFETY: the channels' place among the parts, which nothing else reaches.
                    unsafe { self.make_channels(clock, channels)? };
                }
                // SAFETY: as above.
                unsafe { core::ptr::addr_of_mut!((*channels).made).write(made) };
            }
            #[cfg(not(feature = "app-transport"))]
            // SAFETY: the channels' place among the parts, which nothing else reaches.
            unsafe {
                self.make_channels(clock, channels)?
            };
        }
        #[cfg(not(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "link-dtls"
        )))]
        let _ = clock;
        // SAFETY: the place of the parts' other field, valid for its write and reached by nothing
        // else: the parts lie whole once it is written.
        unsafe { core::ptr::addr_of_mut!((*at).stage).write(self) };
        Ok(())
    }

    #[inline(always)]
    fn links(
        parts: ValueWritten<'_, LinkParts<'a>>,
        clock: &SessionClockOf,
        place: &mut core::mem::MaybeUninit<PicoLinks>,
    ) {
        session_links(parts, clock, place);
    }
}

// The plan reads which stack the links are to be: the program's transport's where the config
// hands one, beside the host's where its links ride both, the host's otherwise.
impl wz_capi_coop::session_time::LinksOf<PicoLinks> for LinkParts<'_> {
    fn shape(&self) -> wz_capi_coop::LinksShape {
        #[cfg(feature = "app-transport")]
        {
            use wz_capi_coop::either_links::EitherSide;
            let side = match &self.stage.app_transport {
                None => EitherSide::Left,
                #[cfg(feature = "link-settings")]
                Some(_) if self.stage.both_stacks => EitherSide::Both,
                Some(_) => EitherSide::Right,
            };
            PicoLinks::shape_of::<wz_capi_coop::LinkCount>(side)
        }
        #[cfg(not(feature = "app-transport"))]
        wz_capi_coop::LinksShape::of_type::<PicoLinks, wz_capi_coop::LinkCount>()
    }
}

/// The links of [`place_session`], written at `place`, where the engine keeps them: the host's
/// ([`host_links`]), and the program's transport's beside them or in their place where the config
/// hands one. Each is made of the parts where they lie and written where it stays, so no frame
/// holds links or the secure channel they are made of. It cannot fail, every part a config may be
/// refused for made before it.
#[cfg_attr(
    any(
        feature = "transport-link-ws",
        feature = "transport-link-serial",
        feature = "transport-link-unixpipe",
        feature = "transport-link-quic",
        feature = "link-dtls",
        feature = "app-transport"
    ),
    inline(never)
)]
#[cfg_attr(
    not(any(
        feature = "transport-link-ws",
        feature = "transport-link-serial",
        feature = "transport-link-unixpipe",
        feature = "transport-link-quic",
        feature = "link-dtls",
        feature = "app-transport"
    )),
    inline(always)
)]
fn session_links(
    mut parts: ValueWritten<'_, LinkParts<'_>>,
    clock: &SessionClockOf,
    place: &mut core::mem::MaybeUninit<PicoLinks>,
) {
    // SAFETY: the parts' own fields, each asked once, and the parts are kept below.
    let stage = unsafe { parts.part(|at| core::ptr::addr_of_mut!((*at).stage)) };
    let stage = ValueWritten::into_value(stage);
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "link-dtls"
    ))]
    // SAFETY: as above.
    let mut channels = unsafe { parts.part(|at| core::ptr::addr_of_mut!((*at).channels)) };
    parts.keep();
    let LinkSources {
        limits,
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "link-dtls"
        ))]
            tls: _,
        #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
            carried: _,
        #[cfg(feature = "transport-link-quic")]
        quic,
        policy,
        #[cfg(feature = "transport-link-ws")]
        accept_pending,
        #[cfg(feature = "app-transport")]
        app_transport,
        #[cfg(all(
            any(feature = "multi-thread", feature = "config-drive"),
            feature = "app-transport"
        ))]
        drive,
        #[cfg(all(feature = "app-transport", feature = "link-settings"))]
        both_stacks,
    } = stage;
    // The channels of links that ride the program's transport alone, where its config stated
    // material to make them of, are let go of with this, where they lie.
    let system = move |at: core::ptr::NonNull<HostLinks>| {
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "link-dtls"
        ))]
        debug_assert!(channels.are_made(), "a link over the host has its channel");
        // SAFETY: made, as links over the host's sockets are asked for here alone, where
        // `LinkSources::over_host` answered so; a `MaybeUninit` is laid out as the value it
        // holds, each is asked once, and the channels are kept below.
        #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
        let tls = unsafe { channels.part(|at| core::ptr::addr_of_mut!((*at).tls).cast()) };
        // SAFETY: as above.
        #[cfg(feature = "link-dtls")]
        let dtls = unsafe { channels.part(|at| core::ptr::addr_of_mut!((*at).dtls).cast()) };
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "link-dtls"
        ))]
        channels.keep();
        host_links(
            at,
            policy,
            limits,
            #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
            tls,
            #[cfg(feature = "link-dtls")]
            ValueWritten::into_value(dtls),
            #[cfg(feature = "transport-link-ws")]
            accept_pending,
            #[cfg(feature = "transport-link-quic")]
            *quic,
        );
    };
    #[cfg(not(feature = "app-transport"))]
    {
        let _ = clock;
        system(core::ptr::NonNull::from(place).cast());
    }
    // A config that carries the program's transport opens the engine over its links, and over no
    // socket of the host's; `z_open` has refused a locator the transport does not carry. Either
    // way the session holds the key ids the config states (`crate::key_ids`). A session whose
    // links ride both stacks holds the host's beside the program's transport, each link opened
    // over the one its endpoint states.
    #[cfg(feature = "app-transport")]
    {
        use wz_capi_coop::either_links::EitherMaking;
        let making = match app_transport {
            None => EitherMaking::Left(system),
            Some(transport) => {
                let transport =
                    wz_session_core::app_transport::SessionTransport::new(transport, limits);
                #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                let transport = transport.driven_on(drive);
                let program = move |at| {
                    // SAFETY: the place the links are handed for the program's, valid for their
                    // write and aligned for them.
                    unsafe {
                        AppLinks::make_in(
                            at,
                            transport,
                            wz_capi_coop::app_link::AppMaking {
                                rx_capacity: limits.pico_unicast_batch_bytes(),
                                owner_waits: true,
                                clock: app_clock(clock),
                            },
                        );
                    }
                };
                #[cfg(feature = "link-settings")]
                if both_stacks {
                    EitherMaking::Both(system, program)
                } else {
                    EitherMaking::Right(program)
                }
                #[cfg(not(feature = "link-settings"))]
                EitherMaking::Right(program)
            }
        };
        // SAFETY: each maker writes its links whole at the place it is handed ([`host_links`],
        // `AppLinks::make_in`).
        unsafe { PicoLinks::make_in(place, making) };
    }
}

/// The links over the host, written whole at `at`: its sockets', over a secure channel and joining
/// groups where the build does either, and the stacks the build carries beside them (DTLS,
/// WebSocket, tty, FIFO and QUIC links), each of which wraps the one before it by value.
#[inline(always)]
fn host_links(
    at: core::ptr::NonNull<HostLinks>,
    policy: &SessionPolicy,
    limits: &SessionLimits,
    #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))] tls: ValueWritten<
        '_,
        wz_capi_coop::tls::HostTls<crate::coop_host::TcpDial, SessionClockOf>,
    >,
    #[cfg(feature = "link-dtls")] dtls: crate::coop_host::HostDtls<SessionClockOf>,
    #[cfg(feature = "transport-link-ws")] accept_pending: usize,
    #[cfg(feature = "transport-link-quic")] quic: wz_capi_coop::quic::QuicTls,
) {
    // A build with no secure channel has the dial of none in its place.
    #[cfg(not(any(feature = "tls-mbedtls", feature = "transport-link-tls")))]
    let mut no_tls = core::mem::MaybeUninit::uninit();
    #[cfg(not(any(feature = "tls-mbedtls", feature = "transport-link-tls")))]
    let tls = ValuePlace::new(&mut no_tls).write(wz_capi_coop::ip_links::NoDial);
    // A group is joined on the host's sockets, under the session's two link policies, as the
    // tokio engine's group sockets are, and a `reth/` group on a raw packet socket.
    #[cfg(feature = "multicast-transport")]
    let joiner =
        wz_capi_coop::host_group::HostGroups::<crate::coop_host::Multicast>::of_policy(policy);
    #[cfg(feature = "raweth-transport")]
    let joiner = crate::coop_host::with_raweth(joiner);
    #[cfg(not(feature = "multicast-transport"))]
    let joiner = wz_capi_coop::ip_links::NoGroups;
    let making = crate::coop_host::making(policy, joiner, limits.pico_unicast_batch_bytes());
    #[cfg(not(any(
        feature = "transport-link-ws",
        feature = "transport-link-serial",
        feature = "transport-link-unixpipe",
        feature = "transport-link-quic",
        feature = "link-dtls"
    )))]
    // SAFETY: the caller's place for the links, which are the host's sockets' alone in this build.
    unsafe {
        ReadSocketLinks::make_in(at, making, tls)
    };
    #[cfg(any(
        feature = "transport-link-ws",
        feature = "transport-link-serial",
        feature = "transport-link-unixpipe",
        feature = "transport-link-quic",
        feature = "link-dtls"
    ))]
    {
        let mut read = core::mem::MaybeUninit::<ReadSocketLinks>::uninit();
        // SAFETY: the place is this frame's, and the links are read out of it once, whole.
        let links = unsafe {
            ReadSocketLinks::make_in(core::ptr::NonNull::from(&mut read).cast(), making, tls);
            read.assume_init()
        };
        // The host's DTLS sessions are links beside its sockets, placed and listened over by the
        // host's stack as its `udp/` links are and waited for as those are; an outbound handshake
        // is bounded by the session's opening of its link.
        #[cfg(feature = "link-dtls")]
        let links: SealedLinks = wz_capi_coop::tls::dtls::with_dtls(links, dtls).waited_by_owner();
        // WebSocket links run over the host's TCP beside its sockets, waited for as those are,
        // each listener answering as many opening requests at once as the session admits
        // handshakes.
        #[cfg(feature = "transport-link-ws")]
        let links = crate::coop_host::with_ws(links, accept_pending, policy).waited_by_owner();
        // The host's ttys are links beside its sockets, waited for as those are: a `serial/`
        // locator is dialled and listened on over them, any other over the sockets.
        #[cfg(feature = "transport-link-serial")]
        let links = crate::coop_host::with_serial(links).waited_by_owner();
        // The host's named FIFOs are links beside those, waited for the same way: a `unixpipe/`
        // locator is dialled and listened on over them, on the hosts that open them.
        #[cfg(all(feature = "transport-link-unixpipe", unix))]
        let links = crate::coop_host::with_unixpipe(links).waited_by_owner();
        // The host's QUIC connections are links beside those, over its UDP sockets and waited for
        // the same way: a `quic/` locator is dialled and listened on over them.
        #[cfg(feature = "transport-link-quic")]
        let links = crate::coop_host::with_quic(links, quic).waited_by_owner();
        // SAFETY: the caller's place for the links.
        unsafe { at.as_ptr().write(links) };
    }
}

/// The code a refused open of the cooperative engine answers, as pico answers the same refusal.
/// An arena the memory cannot give is pico's out of memory, and so is a runtime whose task cells,
/// reserved at the open, have none for the session's link or group; a limit over the build's value
/// is a value the build refuses. A process whose table of engines has no row left for one more is
/// out of memory too, as zenoh-pico's `z_open` answers a session it cannot allocate
/// (`vendor/zenoh-pico/src/api/api.c` @ `(_z_session_t *)z_malloc(sizeof(_z_session_t));`).
/// Either way the engine
/// bound and dialled nothing, and reserved no place for the handle, which its arena holds.
///
/// Out of line: the open's steps each answer a refusal of the engine through it, each from a frame
/// of its own, and one body keeps one table of its arms.
#[inline(never)]
pub(crate) fn coop_open_refusal(refused: &wz_capi_coop::OpenError) -> ZResult {
    let code = open_refusal_code(refused);
    #[cfg(feature = "call-cause")]
    if let Some(why) = open_refusal_why(refused) {
        return crate::call_cause::because(code, why);
    }
    code
}

/// What a refused open says beside its code: which endpoint came to no link, and why. A refused
/// open leaves no session to ask of its endpoints (`zext_session_get_endpoint`).
#[cfg(feature = "call-cause")]
fn open_refusal_why(refused: &wz_capi_coop::OpenError) -> Option<crate::call_cause::Why> {
    use crate::call_cause::Why;
    use wz_capi_coop::OpenError;
    use wz_session_core::link::LinkCauseKind;
    match refused {
        OpenError::Unreachable(at) | OpenError::Listen(at) | OpenError::Group(at) => {
            Some(Why::of_endpoint(at))
        }
        OpenError::PartialConnectivity(at) => at.last.as_ref().map(Why::of_endpoint),
        OpenError::NoEndpoint => Some(Why::of(LinkCauseKind::Endpoint)),
        OpenError::EntropyUnavailable => Some(Why::of(LinkCauseKind::NoEntropy)),
        #[cfg(any(unix, windows))]
        OpenError::NoWait { code } => Some(Why::with_native(
            LinkCauseKind::NoSocket,
            i32::from_ne_bytes(code.to_ne_bytes()),
        )),
        _ => None,
    }
}

/// The code of [`coop_open_refusal`], for a call that tells it as a value of its own and does not
/// answer it.
pub(crate) fn open_refusal_code(refused: &wz_capi_coop::OpenError) -> ZResult {
    use wz_capi_coop::arena::ArenaRefused;
    use wz_capi_coop::OpenError;
    match refused {
        OpenError::EntropyUnavailable => crate::result::Z_ERR_GENERIC,
        // `z_open` judged the form before this (`crate::key_ids::admit_at_open`), and the engine
        // judges it again with the same rule.
        OpenError::KeyWireForm(_) => crate::result::Z_EINVAL,
        // A policy that paces a datagram link's fragments, by numbers the config left unstated, or in
        // a build that paces none.
        OpenError::FragmentPacing(wz_capi_coop::PacingRefused::Unstated(unstated)) => {
            wz_session_core::diag_warn!("z_open: {unstated}");
            crate::result::Z_ERR_CONFIG_INVALID_VALUE
        }
        OpenError::FragmentPacing(_) => crate::result::ZEXT_ERR_UNSUPPORTED,
        OpenError::Arena(ArenaRefused::Limit { .. })
        | OpenError::SnResolution(_)
        | OpenError::LeaseSpentSilent { .. } => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        // The session's clock could not be built over the bound stated for it: the tokio
        // engine's open fails the same way.
        #[cfg(any(feature = "advanced", feature = "clock-source"))]
        OpenError::ClockRefused(_) => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        // `z_open` judged the statements' endpoints before this
        // (`crate::link_settings::admit_at_open`); the engine judges each against its link's layer.
        #[cfg(feature = "link-settings")]
        OpenError::LinkSettings(_) => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        // A path's task the door held (`crate::link_settings`) that the session does not run: one
        // the host makes no owning thread for, or a session whose `concurrent-reads` policy is off.
        #[cfg(feature = "link-settings")]
        OpenError::PathTasks(wz_capi_coop::PathTaskRefused::Unsupported) => {
            crate::result::ZEXT_ERR_UNSUPPORTED
        }
        #[cfg(feature = "link-settings")]
        OpenError::PathTasks(_) => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        // A table of peers that gives a node a slot of the session's own links, which the door
        // could not judge before the open knew its ports and groups.
        #[cfg(feature = "peer-slots")]
        OpenError::PeerSlots(_) => crate::result::Z_ERR_CONFIG_INVALID_VALUE,
        OpenError::Arena(ArenaRefused::NoMemory { bytes }) => {
            wz_session_core::diag_warn!(
                "z_open: the system gave no {bytes} bytes for the session's block, which its \
                 limits size"
            );
            crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
        }
        OpenError::Arena(ArenaRefused::TooLarge | ArenaRefused::Lend(_))
        | OpenError::NoTask(_)
        | OpenError::NoEngineRow
        | OpenError::HeapRefused => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
        // The host made none of what the session's waits are made of: a refusal of the system's
        // that is no task's and no memory's.
        #[cfg(any(unix, windows))]
        OpenError::NoWait { .. } => crate::result::Z_ERR_SYSTEM_GENERIC,
        // A peer told to fail on a connect locator it did not reach, which opened something else.
        OpenError::PartialConnectivity(_) => {
            crate::result::Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY
        }
        // No address of the node's heads a derived zid: its listener names none (a wildcard, a
        // group). A config with no listener and no `zext/owned-address` was refused before this,
        // by the open's reading.
        OpenError::ZidDerivation(why) => {
            wz_session_core::diag_warn!("z_open: {why}");
            crate::result::ZEXT_ERR_NO_OWNED_ADDRESS
        }
        OpenError::Unreachable(at) | OpenError::Listen(at) | OpenError::Group(at) => {
            endpoint_code(&at.why)
        }
        _ => crate::result::Z_ERR_TRANSPORT_OPEN_FAILED,
    }
}

/// What pico's open answers for a handshake that ended in a way its own reads tell apart. The
/// link lost before the far end answered is pico's read of the answer that finds the link gone
/// (`vendor/zenoh-pico/src/transport/common/rx.c` @ `return _Z_ERR_TRANSPORT_RX_FAILED;`).
/// The far end's Close where its answer should come is the Close pico's open reads where it waits
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_MESSAGE_UNEXPECTED);`). A far end that held the link and did not answer
/// by the open's deadline is pico's read that runs out of its time
/// (`vendor/zenoh-pico/src/transport/common/rx.c` @
/// `ret = _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;`). A message this end's step does not wait for is
/// pico's unexpected one too, one of a standing session where the OpenAck was due among them, and an answer past the sizes offered is pico's own code for it
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `ret = _Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION;`), as one of a newer patch than was offered is its
/// generic one (there, `ret = _Z_ERR_GENERIC;`).
const fn handshake_code(how: wz_session_core::transport_refusal::HandshakeLoss) -> ZResult {
    use wz_session_core::transport_refusal::HandshakeLoss;
    match how {
        HandshakeLoss::LinkLost => crate::result::Z_ERR_TRANSPORT_RX_FAILED,
        HandshakeLoss::ClosedByPeer
        | HandshakeLoss::MessageRefused
        | HandshakeLoss::OpenAckLost
        | HandshakeLoss::SessionHeld => crate::result::Z_ERR_MESSAGE_UNEXPECTED,
        HandshakeLoss::Unanswered => crate::result::Z_ERR_TRANSPORT_RX_DURATION_EXPIRED,
        HandshakeLoss::SizesRefused => crate::result::Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION,
        HandshakeLoss::PatchRefused => Z_ERR_GENERIC,
    }
}

/// What `z_open` answers for an endpoint the open came to no link on, by why: one table of the
/// refusals pico's open answers apart, every other a failed transport, whichever endpoint it was
/// (one to dial, to listen on, or a group to join), as pico's code names the error, not the
/// locator. Handed the refusal where it lies, and read in [`coop_open_refusal`]'s frame and by the
/// door that tells of an open it does not make (`crate::device_requires`).
pub(crate) fn endpoint_code(why: &wz_capi_coop::Refusal) -> ZResult {
    use wz_capi_coop::Refusal;
    use wz_session_core::transport_refusal::LinkOpenError;
    match *why {
        // A link the memory had no room for is pico's out of memory, as its open answers a link
        // it cannot allocate (`vendor/zenoh-pico/src/transport/manager.c` @
        // `return _Z_ERR_SYSTEM_OUT_OF_MEMORY;`), and its retry ends there
        // (`UnicastLink::end_retry`). A build whose links meet no such refusal holds no arm of it.
        Refusal::Link(LinkOpenError::NoMemory) if wz_capi_coop::LINK_MEMORY_REFUSES => {
            crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
        }
        // Two groups the config states on one port over links that cannot tell their datagrams
        // apart, refused before either is joined, by a code of its own: the program can state the
        // datagram fact, or give each a port.
        // Only a build that holds more than one group states them.
        #[cfg(feature = "multicast-beside-unicast")]
        Refusal::Link(LinkOpenError::GroupPortShared) => {
            crate::result::ZEXT_ERR_GROUP_DESTINATION_UNKNOWN
        }
        // A handshake that ended in a way pico's open tells apart. A dial nothing answered in time
        // stays a failed open, as pico's open answers a link it could not open.
        Refusal::HandshakeEnded(how) => handshake_code(how),
        // An endpoint of a sealed link that states a key its link does not read is a config that
        // opens no link, as one its reading refuses.
        Refusal::KeyUnread => crate::result::Z_ERR_CONFIG_LOCATOR_INVALID,
        // A lookup that found no node in its window, as pico's open that scouted nobody
        // (`vendor/zenoh-pico/src/net/session.c` @ `ret = _Z_ERR_SCOUT_NO_RESULTS;`), and one whose
        // Scout did not leave, or whose sockets failed after it did, which pico's scout answers
        // with no Hello as well (`vendor/zenoh-pico/src/session/scout.c` @
        // `if (_z_scout_send(&scout, what, &zid) != _Z_RES_OK) {` and
        // `_Z_ERROR("Failed to receive scouting message from link %zu: %d", i, ret);`). The log
        // names which.
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        Refusal::NoNodeFound | Refusal::ScoutNotSent | Refusal::ScoutSocketsLost => {
            crate::result::Z_ERR_SCOUT_NO_RESULTS
        }
        // A node the lookup found whose locators name no link this build carries, or no address: the
        // addresses a config states are judged before the open (`crate::endpoint::checked`), so only
        // a found one reaches the walk so, and pico's open answers it as it answers a stated one,
        // its validators leaving an address with no host or no port to no link
        // (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;`),
        // and a host no resolver finds to the link of the scheme
        // (`crate::endpoint::address_judged`).
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        Refusal::Locator(
            wz_session_core::transport_refusal::DialRefused::Unsupported
            | wz_session_core::transport_refusal::DialRefused::BadAddress,
        ) => crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        // One past what the resolver's buffer holds is met here by a stated endpoint too.
        Refusal::Locator(wz_session_core::transport_refusal::DialRefused::NoHost {
            as_it_opens: false,
        }) => Z_ERR_GENERIC,
        // Every other, a value a key of an endpoint does not take among them: its link is known and
        // does not open as it was stated.
        _ => crate::result::Z_ERR_TRANSPORT_OPEN_FAILED,
    }
}

#[cfg(all(
    test,
    feature = "app-transport",
    any(feature = "tls-mbedtls", feature = "transport-link-tls")
))]
mod host_channel_tests {
    use super::*;
    use crate::app_transport as abi;
    use core::ffi::{c_char, c_void};
    use wz_platform::tls_material::CapiTlsConfig;
    use wz_session_core::app_transport::TransportHold;

    unsafe extern "C" fn refuse_open(
        _context: *mut c_void,
        _link: abi::zext_link_t,
        _kind: abi::zext_link_kind_t,
        _locator: *const c_char,
    ) -> abi::zext_link_result_t {
        abi::ZEXT_LINK_FAILED
    }

    unsafe extern "C" fn refuse_send(
        _context: *mut c_void,
        _link: abi::zext_link_t,
        _data: *const u8,
        _len: usize,
        _written: *mut usize,
    ) -> abi::zext_link_result_t {
        abi::ZEXT_LINK_FAILED
    }

    unsafe extern "C" fn ignore_close(_context: *mut c_void, _link: abi::zext_link_t) {}

    /// A hold of a transport of the program's, whose links are never asked for here.
    fn program_transport() -> TransportHold {
        let calls = abi::zext_transport_t {
            struct_size: core::mem::size_of::<abi::zext_transport_t>(),
            context: core::ptr::null_mut(),
            open: Some(refuse_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: None,
            datagram_facts: 0,
            reserved: [0; core::mem::size_of::<usize>() - 4],
        };
        let mut this = abi::zext_owned_transport_t {
            handle: core::ptr::null_mut(),
        };
        // The storage is the transport's for the test process: its last hold may go anywhere.
        let storage = wz_host_test_support::program_storage::ProgramStorage::leaked(
            abi::zext_transport_storage_size,
        );
        // SAFETY: a writable slot, a storage nothing else is given and a whole table.
        assert_eq!(
            unsafe { abi::zext_transport_new_in(&mut this, storage.at(), storage.bytes(), &calls) },
            crate::result::Z_OK
        );
        // SAFETY: the hold the door made, taken from its slot once.
        unsafe { TransportHold::from_raw(this.handle) }
    }

    /// Whether the channels were made for a session over `transport` of material `tls`, whose
    /// links ride the host's sockets too where `both` says so; the parts are let go of as a
    /// refused open lets go of them.
    fn made(
        transport: Option<TransportHold>,
        both: bool,
        tls: &SessionTls,
    ) -> Result<bool, ZResult> {
        #[cfg(not(feature = "link-settings"))]
        assert!(!both, "a build whose links ride one stack");
        let limits = SessionLimits::defaults();
        let policy = SessionPolicy::defaults();
        #[cfg(feature = "time-base")]
        // SAFETY: a clock over no time base reads the host's.
        let clock =
            unsafe { wz_capi_coop::time_base::TimeBaseClock::of(None, crate::coop_host::clock()) };
        #[cfg(not(feature = "time-base"))]
        let clock = crate::coop_host::clock();
        let sources = LinkSources {
            limits: &limits,
            tls,
            #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
            carried: crate::carried::Carried::every(),
            #[cfg(feature = "transport-link-quic")]
            quic: Box::new(
                wz_capi_coop::quic::quic_tls(&CapiTlsConfig::default())
                    .unwrap_or_else(|_| panic!("a session of no material has its quic")),
            ),
            policy: &policy,
            #[cfg(feature = "transport-link-ws")]
            accept_pending: 1,
            app_transport: transport,
            #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
            drive: 0,
            #[cfg(feature = "link-settings")]
            both_stacks: both,
        };
        let mut place = core::mem::MaybeUninit::uninit();
        wz_capi_coop::session_time::MakeLinks::parts(sources, &clock, &mut place)?;
        // SAFETY: `Ok` says the parts lie whole at their place, and they are dropped once.
        unsafe {
            let made = place.assume_init_ref().channels.are_made();
            place.assume_init_drop();
            Ok(made)
        }
    }

    /// A session whose links all ride the program's transport has no channel made where it states
    /// no material, whatever its switches say, and one with a link over the host's sockets has.
    /// Turned red by `LinkSources::parts` making the channels for every session, or for none over
    /// a program's transport.
    #[test]
    fn a_session_over_the_programs_transport_alone_makes_no_channel() {
        let none = crate::tls_config::unstated(true);
        assert_eq!(made(Some(program_transport()), false, &none), Ok(false));
        assert_eq!(made(None, false, &none), Ok(true));
        #[cfg(feature = "link-settings")]
        assert_eq!(made(Some(program_transport()), true, &none), Ok(true));
    }

    /// Material a session states is judged though no link of its takes it: half a listener's pair
    /// refuses the open over the program's transport as it does over the host's sockets, and
    /// material a channel can be made with is taken and let go of. Turned red by
    /// `LinkSources::parts` asking for a link over the host alone.
    #[test]
    fn stated_material_is_judged_over_the_programs_transport_too() {
        let half = SessionTls::from(CapiTlsConfig {
            listen_cert_pem: Some(b"a chain without its key".to_vec()),
            ..CapiTlsConfig::default()
        });
        for transport in [None, Some(program_transport())] {
            assert_eq!(made(transport, false, &half), Err(crate::result::Z_EINVAL));
        }
        let dial = SessionTls::from(CapiTlsConfig {
            connect_cert_pem: Some(b"a chain no mutual dial presents".to_vec()),
            ..CapiTlsConfig::default()
        });
        assert_eq!(made(Some(program_transport()), false, &dial), Ok(true));
    }
}

/// The node clock the cooperative engine's open asks for, read from the session's policy.
#[cfg(all(test, any(feature = "advanced", feature = "clock-source")))]
mod coop_node_clock_ask_tests {
    use super::coop_node_clock_ask;
    use crate::session_ext::holds_node_clock;
    use wz_node_time::node_clock::TimestampingEnabled;
    use wz_session_core::limits::RuntimeLimits;
    use wz_session_core::policy::{AdvancedNodeClock, SessionPolicy};
    use wz_session_core::process_limits::ProcessRows;

    /// The open asks for a clock exactly where the session holds one, a clock every role stamps
    /// with under the bound the process holds; off, a build without a registrable clock asks for
    /// none, and a sample takes the system clock's time. Turned red by an ask made whatever the policy says
    /// (`coop_node_clock_ask` without `holds_node_clock`), and by an ask that states no bound,
    /// which leaves it to the environment.
    #[test]
    fn the_open_asks_for_a_node_clock_only_where_the_session_holds_one() {
        for value in [AdvancedNodeClock::Off, AdvancedNodeClock::On] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_advanced_node_clock(value).is_err() {
                continue;
            }
            let ask = coop_node_clock_ask(&policy, &ProcessRows::BUILD);
            assert_eq!(ask.is_some(), holds_node_clock(&policy), "{}", value.id());
            if value == AdvancedNodeClock::Off {
                assert_eq!(
                    ask.is_some(),
                    cfg!(feature = "clock-source"),
                    "off: a registrable clock alone brings one"
                );
            }
            if let Some(ask) = ask {
                assert_eq!(
                    ask.enabled,
                    TimestampingEnabled::all(true),
                    "every role stamps"
                );
                assert_eq!(
                    ask.max_delta_ms,
                    Some(wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS),
                    "the build's bound, stated"
                );
            }
        }
    }

    /// The bound a program states for its runtime is the clock's. Turned red by an ask that states
    /// the build's bound whatever the process holds.
    #[test]
    fn the_clocks_bound_is_the_one_the_process_holds() {
        let mut policy = SessionPolicy::defaults();
        // A build that decides the policy refuses it; its clock, where it has one, is asked below.
        let _ = policy.select_advanced_node_clock(AdvancedNodeClock::On);
        let stated = wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS / 2 + 1;
        let mut limits = RuntimeLimits::defaults();
        if limits.select_clock_max_forward_step_ms(stated).is_err() {
            return;
        }
        let process = ProcessRows::of(&limits).expect("a bound lends no rows");
        let ask = coop_node_clock_ask(&policy, &process);
        assert_eq!(ask.is_some(), holds_node_clock(&policy));
        if let Some(ask) = ask {
            assert_eq!(ask.max_delta_ms, Some(stated));
        }
    }
}

#[cfg(test)]
mod coop_open_refusal_tests {
    use super::coop_open_refusal;
    use crate::result::{
        Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_ERR_TRANSPORT_OPEN_FAILED,
    };
    use wz_capi_coop::arena::ArenaRefused;
    use wz_capi_coop::OpenError;
    use wz_session_core::limit_binding::Quota;

    /// An open refused for one endpoint writes the thread's record with the endpoint's slot, why it came
    /// to no link and the stack's number: a dial refused, a name with no address, and a port another
    /// socket holds, each behind the one code, and as well behind partial connectivity's. Turned red by an arm that notes nothing
    /// (`super::open_refusal_why`).
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_refused_open_writes_its_endpoints_cause() {
        use crate::call_cause::{last, Why};
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        use wz_session_core::transport_refusal::LinkOpenError;
        let refused = |at, cause: LinkCause| {
            EndpointRefusal::new(at, Refusal::Link(LinkOpenError::Refused.told_by(|| cause)))
        };
        let partly = |refused| {
            OpenError::PartialConnectivity(wz_capi_coop::Unreached {
                last: Some(refused),
            })
        };
        let partial = crate::result::Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;
        for (at, cause) in [
            (
                EndpointAt::Dial(0),
                LinkCause::new(LinkCauseKind::Refused, 111),
            ),
            (
                EndpointAt::Dial(1),
                LinkCause::new(LinkCauseKind::NameNotFound, 0),
            ),
            (
                EndpointAt::Listen(0),
                LinkCause::new(LinkCauseKind::NoSocket, 98),
            ),
        ] {
            let refused = refused(at, cause);
            let open = match at {
                EndpointAt::Listen(_) => OpenError::Listen(refused),
                _ => OpenError::Unreachable(refused),
            };
            for (open, code) in [
                (open, Z_ERR_TRANSPORT_OPEN_FAILED),
                (partly(refused), partial),
            ] {
                let answered = crate::ffi::guarded(|| coop_open_refusal(&open));
                assert_eq!(answered, code, "{open:?}");
                assert_eq!(last().result, code);
                assert_eq!(
                    last().why,
                    Why {
                        kind: cause.kind,
                        native: cause.native,
                        links_failed: 0,
                        slot: at.slot().map(|slot| slot.get()),
                    },
                    "{open:?}"
                );
            }
        }
    }

    /// An engine that found no address of the node's to head a derived zid answers the code that
    /// names the missing own address, the code the open's reading answers a config with no
    /// listener and no `zext/owned-address`. Turned red by the arm falling to the failed open.
    #[test]
    fn a_derived_zid_with_no_address_names_the_missing_own_address() {
        use wz_session_core::zid_derivation::ZidDerivationError;
        for why in [
            ZidDerivationError::NoAddress,
            ZidDerivationError::Unspecified,
        ] {
            assert_eq!(
                coop_open_refusal(&OpenError::ZidDerivation(why)),
                crate::result::ZEXT_ERR_NO_OWNED_ADDRESS
            );
        }
    }

    /// A link the memory had no room for answers pico's out of memory wherever the open met it,
    /// as pico's open answers a link it cannot allocate
    /// (`vendor/zenoh-pico/src/transport/manager.c` @ `return _Z_ERR_SYSTEM_OUT_OF_MEMORY;`); a
    /// stack out of sockets stays a failed open, which pico retries
    /// (`vendor/zenoh-pico/src/transport/manager.c` @ `case _Z_ERR_TRANSPORT_OPEN_FAILED:`), the
    /// CONTROL. A build whose links meet no want of memory (`wz_capi_coop::LINK_MEMORY_REFUSES`)
    /// answers it as the failed open it never meets. Turned red by the arm of a link with no
    /// memory left to the failed open's in a build that meets one.
    #[test]
    fn a_link_the_memory_had_no_room_for_is_out_of_memory() {
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};
        use wz_session_core::transport_refusal::LinkOpenError;
        let refusal = |why| EndpointRefusal::new(EndpointAt::Dial(0), Refusal::Link(why));
        let no_room = if wz_capi_coop::LINK_MEMORY_REFUSES {
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        } else {
            Z_ERR_TRANSPORT_OPEN_FAILED
        };
        for open in [
            OpenError::Unreachable(refusal(LinkOpenError::NoMemory)),
            OpenError::Listen(refusal(LinkOpenError::NoMemory)),
            OpenError::Group(refusal(LinkOpenError::NoMemory)),
        ] {
            assert_eq!(coop_open_refusal(&open), no_room, "{open:?}");
        }
        assert_eq!(
            coop_open_refusal(&OpenError::Unreachable(refusal(LinkOpenError::Exhausted))),
            Z_ERR_TRANSPORT_OPEN_FAILED,
            "CONTROL"
        );
    }

    /// A handshake the far end closed answers pico's unexpected message
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `_Z_ERROR_RETURN(_Z_ERR_MESSAGE_UNEXPECTED);`), one whose link was lost before an answer
    /// pico's failed read (`vendor/zenoh-pico/src/transport/common/rx.c` @
    /// `return _Z_ERR_TRANSPORT_RX_FAILED;`), and one unanswered by its deadline pico's read past
    /// its time (`vendor/zenoh-pico/src/transport/common/rx.c` @
    /// `ret = _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;`); a message out of its step is pico's
    /// unexpected one, and an answer past the sizes offered pico's own
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `ret = _Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION;`), one of a newer patch its generic one (there,
    /// `ret = _Z_ERR_GENERIC;`). A dial nothing answered in time, and a
    /// handshake this end closed for another reason, stay a failed open (the CONTROL). Turned red
    /// by any of the six left to the failed open's arm, or a dial unanswered read as a handshake
    /// unanswered.
    #[test]
    fn a_handshakes_end_answers_as_picos_open_answers_it() {
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};
        use wz_session_core::transport_refusal::HandshakeLoss;
        let first = |why| {
            coop_open_refusal(&OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                why,
            )))
        };
        assert_eq!(
            first(Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer)),
            crate::result::Z_ERR_MESSAGE_UNEXPECTED
        );
        assert_eq!(
            first(Refusal::HandshakeEnded(HandshakeLoss::LinkLost)),
            crate::result::Z_ERR_TRANSPORT_RX_FAILED
        );
        assert_eq!(
            first(Refusal::HandshakeEnded(HandshakeLoss::Unanswered)),
            crate::result::Z_ERR_TRANSPORT_RX_DURATION_EXPIRED
        );
        assert_eq!(
            first(Refusal::HandshakeEnded(HandshakeLoss::MessageRefused)),
            crate::result::Z_ERR_MESSAGE_UNEXPECTED
        );
        assert_eq!(
            first(Refusal::HandshakeEnded(HandshakeLoss::SizesRefused)),
            crate::result::Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION
        );
        assert_eq!(
            first(Refusal::HandshakeEnded(HandshakeLoss::PatchRefused)),
            crate::result::Z_ERR_GENERIC
        );
        for control in [
            Refusal::NoAnswerInTime,
            Refusal::HandshakeClosed(wz_session_core::close_reason::CloseReason::Invalid),
        ] {
            assert_eq!(first(control), Z_ERR_TRANSPORT_OPEN_FAILED, "CONTROL");
        }
    }

    /// An open whose arena the memory cannot give, or that is past the address space, answers
    /// pico's out of memory, as a full pool of this ABI does.
    #[test]
    fn an_arena_that_cannot_be_reserved_is_out_of_memory() {
        assert_eq!(
            coop_open_refusal(&OpenError::Arena(ArenaRefused::NoMemory { bytes: 4096 })),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(
            coop_open_refusal(&OpenError::Arena(ArenaRefused::TooLarge)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(
            coop_open_refusal(&OpenError::Arena(ArenaRefused::Lend(
                wz_session_core::bounded::LendRefused::Exhausted {
                    asked: Some(4096),
                    left: 0,
                }
            ))),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
    }

    /// An open whose node clock was refused answers pico's code for a setting it cannot honour, as
    /// the tokio engine's open does. Turned red by the refusal answered as a failed transport.
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    #[test]
    fn an_open_whose_clock_was_refused_answers_an_invalid_setting() {
        let refused = wz_node_time::node_clock::MaxDeltaRefused::NotMilliseconds {
            stated: alloc::string::String::from("soon"),
        };
        assert_eq!(
            coop_open_refusal(&OpenError::ClockRefused(refused)),
            Z_ERR_CONFIG_INVALID_VALUE
        );
    }

    /// An open whose lookup found no node answers pico's code for a scout with no result, and one
    /// whose found node names no link the build carries, or no address, pico's unknown scheme;
    /// another refusal of the first dial stays a failed transport (the CONTROL). Turned red by any
    /// arm left to the arm of every other refusal.
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    #[test]
    fn a_lookups_refusals_are_answered_as_picos_open_answers_them() {
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};
        use wz_session_core::transport_refusal::DialRefused;
        let first = |why| {
            coop_open_refusal(&OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                why,
            )))
        };
        assert_eq!(
            first(Refusal::NoAnswerInTime),
            Z_ERR_TRANSPORT_OPEN_FAILED,
            "CONTROL"
        );
        assert_eq!(
            first(Refusal::Locator(DialRefused::BadValue)),
            Z_ERR_TRANSPORT_OPEN_FAILED,
            "a value on a link the build carries"
        );
        for none in [
            Refusal::NoNodeFound,
            Refusal::ScoutNotSent,
            Refusal::ScoutSocketsLost,
        ] {
            assert_eq!(
                first(none),
                crate::result::Z_ERR_SCOUT_NO_RESULTS,
                "{none:?}"
            );
        }
        assert_eq!(
            first(Refusal::Locator(DialRefused::Unsupported)),
            crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
        );
        assert_eq!(
            first(Refusal::Locator(DialRefused::BadAddress)),
            crate::endpoint::checked_endpoint("tcp/127.0.0.1")
                .expect_err("an address with no port"),
            "the code of the same endpoint stated"
        );
        for (as_it_opens, code) in [
            (false, crate::result::Z_ERR_GENERIC),
            (true, Z_ERR_TRANSPORT_OPEN_FAILED),
        ] {
            assert_eq!(
                first(Refusal::Locator(DialRefused::NoHost { as_it_opens })),
                code,
                "a host no resolver finds, looked up as its link opens: {as_it_opens}"
            );
        }
        assert_eq!(
            crate::endpoint::checked_endpoint("tcp/[::zz]:7447"),
            Err(crate::result::Z_ERR_GENERIC),
            "the code of the same endpoint stated"
        );
    }

    /// An open that reached something but not every connect locator it was told to reach answers
    /// pico's partial connectivity, not a failed transport. Turned red by the refusal left to the
    /// arm of every other one.
    #[test]
    fn partial_connectivity_is_answered_as_pico_answers_it() {
        assert_eq!(
            coop_open_refusal(&OpenError::PartialConnectivity(Default::default())),
            crate::result::Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY
        );
    }

    /// Waits the host made none of answer a refusal of the system's, told as the host's that gave no
    /// port, or no descriptor, with the system's number. Turned red by the refusal left to the arm of every other one, a
    /// failed transport, or told of a cause unknown.
    #[cfg(any(unix, windows))]
    #[test]
    fn waits_the_host_made_none_of_are_a_refusal_of_the_system() {
        assert_eq!(
            coop_open_refusal(&OpenError::NoWait { code: 1450 }),
            crate::result::Z_ERR_SYSTEM_GENERIC
        );
        #[cfg(feature = "call-cause")]
        {
            use wz_session_core::link::LinkCauseKind;
            let why = super::open_refusal_why(&OpenError::NoWait { code: 1450 });
            let why = why.expect("the host's refusal says why");
            assert_eq!((why.kind, why.native), (LinkCauseKind::NoSocket, 1450));
        }
    }

    /// A heap with no room for a link's shared handle answers pico's out of memory. Turned red by
    /// the refusal answered as a failed transport.
    #[test]
    fn a_heap_with_no_room_for_a_link_is_out_of_memory() {
        assert_eq!(
            coop_open_refusal(&OpenError::HeapRefused),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
    }

    /// A runtime with no task cell for the session's link, or none that fits its task, is out of
    /// memory as an arena that cannot be reserved is: the cells are the open's reservation.
    #[test]
    fn a_runtime_with_no_task_for_the_session_is_out_of_memory() {
        use wz_capi_coop::SpawnRefusal;
        assert_eq!(
            coop_open_refusal(&OpenError::NoTask(SpawnRefusal::NoTaskCell)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(
            coop_open_refusal(&OpenError::NoTask(SpawnRefusal::TooLarge)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
    }

    /// A process whose every row of engines holds an open session's answers one more open with
    /// pico's out of memory: the rows are what the process reserved for its sessions. Turned red by
    /// a full table answered as a failed transport.
    #[test]
    fn a_full_table_of_engines_is_out_of_memory() {
        assert_eq!(
            coop_open_refusal(&OpenError::NoEngineRow),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
    }

    /// A width of sequence numbers the build's domain leaves out is a value this build refuses,
    /// as a limit over the build's value is.
    #[test]
    fn a_width_outside_the_domain_is_an_invalid_value() {
        use wz_session_core::policy::SnResolution;
        use wz_session_core::policy_binding::OutsideDomain;
        assert_eq!(
            coop_open_refusal(&OpenError::SnResolution(OutsideDomain {
                value: SnResolution::Bits64,
            })),
            Z_ERR_CONFIG_INVALID_VALUE
        );
    }

    /// Too few keepalives in a lease for the session's pace are a value the open refuses, as a width
    /// outside the domain is.
    #[test]
    fn keepalives_too_few_for_the_lease_are_an_invalid_value() {
        assert_eq!(
            coop_open_refusal(&OpenError::LeaseSpentSilent { per_lease: 2 }),
            Z_ERR_CONFIG_INVALID_VALUE
        );
    }

    /// A limit the config states over the build's value is a value this build refuses; an open
    /// with nothing to dial stays a failed transport.
    #[test]
    fn a_limit_over_the_builds_value_is_an_invalid_value() {
        let why = Quota::at_most(9)
            .lent_under(Quota::at_most(8))
            .expect_err("nine is over eight");
        assert_eq!(
            coop_open_refusal(&OpenError::Arena(ArenaRefused::Limit {
                limit: wz_capi_coop::arena::ArenaLimit::MaxSubscriptions,
                why,
            })),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            coop_open_refusal(&OpenError::NoEndpoint),
            Z_ERR_TRANSPORT_OPEN_FAILED
        );
    }

    /// A refused endpoint, one to dial, to listen on or a group to join, answers pico's failed
    /// transport whichever row of the config it names: the code reads the refusal's kind, never
    /// its endpoint. Turned red by a code chosen by the endpoint, or a refused endpoint answered as
    /// another of the open's refusals.
    #[test]
    fn a_refused_endpoint_is_a_failed_transport_whichever_it_names() {
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};
        for at in [
            EndpointAt::Dial(0),
            EndpointAt::Listen(1),
            EndpointAt::Group(2),
            EndpointAt::Named,
            EndpointAt::Unnamed,
        ] {
            let refusal = EndpointRefusal::new(at, Refusal::TextTooLong);
            for refused in [
                OpenError::Unreachable(refusal),
                OpenError::Listen(refusal),
                OpenError::Group(refusal),
            ] {
                assert_eq!(
                    coop_open_refusal(&refused),
                    Z_ERR_TRANSPORT_OPEN_FAILED,
                    "{refused:?}"
                );
            }
        }
    }

    /// A dial the network refused, and one the host had no socket for, answer pico's failed transport
    /// whether the build tells why (`call-cause`) or not: the code a program branches on is the same,
    /// and the cause is read beside it. Turned red by a told refusal given a code of its own.
    #[test]
    fn a_refused_dial_answers_one_code_whether_or_not_it_is_told_why() {
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        use wz_session_core::transport_refusal::LinkOpenError;
        for (refused, kind) in [
            (LinkOpenError::Refused, LinkCauseKind::Refused),
            (LinkOpenError::Refused, LinkCauseKind::Unreachable),
            (LinkOpenError::Exhausted, LinkCauseKind::NoSocket),
        ] {
            for why in [refused, refused.told_by(|| LinkCause::new(kind, 7))] {
                let open = OpenError::Unreachable(EndpointRefusal::new(
                    EndpointAt::Dial(0),
                    Refusal::Link(why),
                ));
                assert_eq!(
                    coop_open_refusal(&open),
                    Z_ERR_TRANSPORT_OPEN_FAILED,
                    "{open:?}"
                );
            }
        }
    }

    /// Two groups on one port that the links cannot tell apart, refused at the later group's join,
    /// answer the code of their own; any other refusal of a group, a group's link the stack
    /// refused among them, is a transport that did not open. Red when the shared port is answered
    /// as a failed transport or the config's invalid value, or another refused link as the shared
    /// port.
    #[cfg(feature = "multicast-beside-unicast")]
    #[test]
    fn two_groups_on_one_port_answer_the_destination_unknown() {
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};
        use wz_session_core::transport_refusal::LinkOpenError;
        let group = |why| OpenError::Group(EndpointRefusal::new(EndpointAt::Group(1), why));
        assert_eq!(
            coop_open_refusal(&group(Refusal::Link(LinkOpenError::GroupPortShared))),
            crate::result::ZEXT_ERR_GROUP_DESTINATION_UNKNOWN
        );
        assert_eq!(
            coop_open_refusal(&group(Refusal::Link(LinkOpenError::Refused))),
            Z_ERR_TRANSPORT_OPEN_FAILED
        );
        assert_eq!(
            coop_open_refusal(&group(Refusal::GroupLinkDidNotOpen)),
            Z_ERR_TRANSPORT_OPEN_FAILED
        );
    }
}

/// Close a session (pico `z_close`): stop the drive loop and join the driver
/// thread. Does not free the owned struct — that is `z_session_drop`. A loan of no session (a
/// dropped one, or one never opened) has nothing to close and answers `Z_OK`, as zenoh-pico's
/// does (`vendor/zenoh-pico/src/api/api.c` @
/// `z_result_t z_close(z_loaned_session_t *zs, const z_close_options_t *options) {`); a null pointer, which
/// zenoh-pico reads through, answers `Z_ERR_NULL`. Returns once every drop of a closure of the
/// session is over, one that runs on another thread too, except when called from inside such a drop:
/// the caller must hold no lock that a drop waits for.
#[no_mangle]
pub unsafe extern "C" fn z_close(zs: *mut z_loaned_session_t, _options: *const c_void) -> ZResult {
    // SAFETY: the caller's: `zs` is null or a live loan, whose word is read here alone.
    if !zs.is_null() && unsafe { (*zs)._val.is_null() } {
        return Z_OK;
    }
    // The engine's close lets go of every closure the session held and returns once a call of
    // them still running on another thread finished and their drops ran (`SessionDrive::close`).
    close_by(zs, |drive| {
        drive.close();
        true
    })
}

/// [`z_close`] where the session owes its program nothing it asked for
/// ([`wz_capi_coop::Session::close_if_settled`]): `ZEXT_ERR_CLOSE_PENDING`, the session left
/// open, where it does.
///
/// # Safety
/// As [`z_close`]'s.
#[cfg(feature = "open-declared")]
pub(crate) unsafe fn close_settled(zs: *mut z_loaned_session_t) -> ZResult {
    close_by(zs, |drive| drive.close_if_settled().is_ok())
}

/// Mark the session `zs` closing and close nothing ([`wz_capi_coop::Session::begin_closing`]):
/// `zext_close` under `ZEXT_CLOSE_STAY_CLOSING`. Nothing for a null or vacant one, whose close
/// answers for it.
///
/// # Safety
/// As [`session_handle`].
#[cfg(all(feature = "open-declared", feature = "session-state"))]
pub(crate) unsafe fn begin_closing(zs: *const z_loaned_session_t) {
    if let Some(handle) = session_handle(zs) {
        handle.drive.begin_closing();
    }
}

/// Whether the calling thread is inside a call the links of the session `zs` make into the program
/// ([`wz_capi_coop::Shut::InCall`]): `false` for a null or vacant one.
///
/// # Safety
/// As [`session_handle`].
#[cfg(feature = "open-declared")]
pub(crate) unsafe fn is_in_program_call(zs: *const z_loaned_session_t) -> bool {
    session_handle(zs).is_some_and(|handle| engine_ref(handle).is_in_program_call())
}

/// State that the undeclarations of the session `zs` from here on are its close's, `begun`, or,
/// with `false`, that the close stopped and left it open
/// ([`wz_capi_coop::Session::begin_close_undeclarations`]): `zext_close`'s steps. Nothing for a
/// null or vacant one.
///
/// # Safety
/// As [`session_handle`].
#[cfg(feature = "open-declared")]
pub(crate) unsafe fn begin_close_undeclarations(zs: *const z_loaned_session_t, begun: bool) {
    if let Some(handle) = session_handle(zs) {
        handle.drive.begin_close_undeclarations(begun);
    }
}

/// Whether the session `zs` owes its program nothing it asked for
/// ([`wz_capi_coop::Session::is_settled`]); `true` for a null or closed one, whose close answers
/// for it.
///
/// # Safety
/// As [`session_handle`].
#[cfg(feature = "open-declared")]
pub(crate) unsafe fn is_settled(zs: *const z_loaned_session_t) -> bool {
    session_handle(zs).is_none_or(|handle| handle.drive.is_settled())
}

/// What the close of the session `zs` left ([`wz_capi_coop::Session::close_report`]): nothing told
/// where no close may be asked of it here either ([`closing_handle`]), as the reading takes the
/// session's lock.
///
/// # Safety
/// As [`session_handle`].
#[cfg(all(feature = "open-declared", feature = "link-facts"))]
pub(crate) unsafe fn close_report(zs: *const z_loaned_session_t) -> wz_capi_coop::CloseReport {
    closing_handle(zs).map_or(wz_capi_coop::CloseReport::Stands, |handle| {
        engine_ref(handle).close_report()
    })
}

/// Begin, or go on with, the close of the session `zs` that waits for its threads under one
/// deadline ([`wz_capi_coop::Session::hold_close`]): `ZEXT_ERR_BUSY` while another call of it is
/// under way, and from a callback of the session's own, nothing done; `ZEXT_ERR_CLOSE_PENDING`
/// where the session owes its program what `refusing` names, the session left closing. The
/// refusals of a handle a close is asked of are [`z_close`]'s.
///
/// # Safety
/// As [`z_close`]'s, the session standing while what this answers does.
#[cfg(feature = "close-keep-closing")]
pub(crate) unsafe fn hold_close<'a>(
    zs: *const z_loaned_session_t,
    refusing: wz_capi_coop::CloseRefusing,
    within: wz_capi_coop::CloseWithin,
) -> Result<wz_capi_coop::HeldClose<'a, PicoLinks, SessionClockOf, Callbacks>, ZResult> {
    use wz_capi_coop::HoldCloseRefused;

    engine_ref(closing_handle::<'a>(zs)?)
        .hold_close(refusing, within)
        .map_err(|refused| match refused {
            HoldCloseRefused::UnderWay | HoldCloseRefused::Inside => crate::result::ZEXT_ERR_BUSY,
            HoldCloseRefused::Unsettled => crate::result::ZEXT_ERR_CLOSE_PENDING,
        })
}

/// The handle of the session `zs` a close is asked of: `Z_ERR_NULL` for a null or gravestone
/// loan, `Z_ERR_SESSION_CLOSED` for a copy of a session kept past its drop, which finds its place
/// vacant, the refusal of a thread that is not the drive thread of a session the application
/// drives, which is closed there alone, where its links are called, and
/// `Z_ERR_TRANSPORT_TX_FAILED` inside such a call.
///
/// # Safety
/// As [`session_handle`].
// Out of line where the close that waits for its session's threads asks it too.
#[cfg_attr(feature = "close-keep-closing", inline(never))]
#[cfg_attr(not(feature = "close-keep-closing"), inline(always))]
unsafe fn closing_handle<'a>(
    zs: *const z_loaned_session_t,
) -> Result<&'a PicoSessionHandle, ZResult> {
    if zs.is_null() || (*zs)._val.is_null() {
        return Err(Z_ERR_NULL);
    }
    let handle = session_handle::<'a>(zs).ok_or(Z_ERR_SESSION_CLOSED)?;
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    if let Some(code) = handle
        .drive_thread
        .as_ref()
        .and_then(crate::drive_mode::DriveThread::refuses_call)
    {
        return Err(code);
    }
    // The close would wait for what the frames below this call hold.
    if engine_ref(handle).is_in_program_call() {
        return Err(refused_in_call());
    }
    Ok(handle)
}

/// The one body of the doors that close a session: `close` closes its engine and answers whether
/// it did, `ZEXT_ERR_CLOSE_PENDING` where it did not.
///
/// # Safety
/// As [`z_close`]'s.
#[inline(always)]
unsafe fn close_by(zs: *mut z_loaned_session_t, close: impl FnOnce(&HeldDrive) -> bool) -> ZResult {
    guarded(|| {
        // The ends of the session's links are among what a close tells.
        let _told = crate::ffi::HandsOn;
        let handle = match closing_handle(zs) {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        if !close(&handle.drive) {
            return crate::result::ZEXT_ERR_CLOSE_PENDING;
        }
        let_go_at_close(engine_held(handle), handle.ext.time);
        Z_OK
    })
}

// --- session ownership family (null/check/loan/loan_mut/move/take/drop) -----

/// Zero an owned session (pico `z_internal_session_null`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_session_null(obj: *mut z_owned_session_t) {
    crate::abi::owned_row!(null z_owned_session_t, z_internal_session_null);
    crate::abi::obj_null(obj.cast(), <z_owned_session_t>::facts());
}

/// `true` iff the owned session holds a live handle (pico
/// `z_internal_session_check`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_session_check(obj: *const z_owned_session_t) -> bool {
    crate::abi::owned_row!(check z_owned_session_t, z_internal_session_check);
    crate::abi::obj_check(obj.cast())
}

/// Borrow a session immutably (pico `z_session_loan`).
#[no_mangle]
pub unsafe extern "C" fn z_session_loan(
    obj: *const z_owned_session_t,
) -> *const z_loaned_session_t {
    obj as *const z_loaned_session_t
}

/// Borrow a session mutably (pico `z_session_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_session_loan_mut(
    obj: *mut z_owned_session_t,
) -> *mut z_loaned_session_t {
    obj as *mut z_loaned_session_t
}

/// Move-cast a session (pico `z_session_move`).
#[no_mangle]
pub unsafe extern "C" fn z_session_move(obj: *mut z_owned_session_t) -> *mut z_moved_session_t {
    obj as *mut z_moved_session_t
}

/// Take a session out of `src` into `dst` (pico `z_session_take`).
#[no_mangle]
pub unsafe extern "C" fn z_session_take(dst: *mut z_owned_session_t, src: *mut z_moved_session_t) {
    crate::abi::owned_row!(take z_owned_session_t, z_session_take);
    crate::abi::obj_move(dst.cast(), src.cast(), <z_owned_session_t>::facts());
}

/// Drop an owned session (pico `z_session_drop`): closes (if not already) and
/// frees the `SessionState`. Waits for the drops of the session's closures as [`z_close`] does.
#[no_mangle]
pub unsafe extern "C" fn z_session_drop(obj: *mut z_moved_session_t) {
    crate::abi::owned_row!(drop z_owned_session_t, z_session_drop);
    crate::abi::obj_drop(obj.cast(), <z_owned_session_t>::facts());
}

// --- zp_*_task: the session's background executor --------------------------
//
// pico 1.10.1 has ONE executor, and it runs the keep-alive, lease, read and
// accept tasks together. `zp_start_read_task` and `zp_stop_read_task` start and
// stop it (`vendor/zenoh-pico/src/api/api.c` @
// `z_result_t zp_stop_read_task(z_loaned_session_t *zs) {`), and while it is
// stopped the session reads nothing and sends no keep-alive; the lease pair starts
// and stops nothing (`zp_start_lease_task` returns `_Z_RES_OK` and touches nothing).
// The engine's read task answers all of it (`SessionDrive::start_read_task`). pico declares
// the family only in its multi-threaded arm (`Z_FEATURE_MULTI_THREAD == 1`), and so
// does this crate, under `multi-thread`.
//
// These used to be Z_OK shims on the ground that wz's session drives itself, and
// that held for every program that never stopped the task. A program that opens
// without it (`auto_start_read_task` false), declares its subscribers and then
// starts it found pico holding the traffic until the start and wz having
// delivered it to nobody.

/// Tell the library's log that `door`, the start of a task, does not read the attributes of a thread
/// its `options` state, where they state any.
///
/// # Safety
/// `options` is null or a `zp_task_read_options_t` or `zp_task_lease_options_t`, one layout.
#[cfg(feature = "multi-thread")]
unsafe fn tell_start_options(door: &str, options: *const c_void) {
    let options = options.cast::<zp_task_read_options_t>();
    if cfg!(feature = "log-sink") && !options.is_null() && !(*options).task_attributes.is_null() {
        #[cfg(feature = "log-sink")]
        crate::unread_settings::tell_task_attributes(door);
    }
    #[cfg(not(feature = "log-sink"))]
    let _ = door;
}

/// Start the session's read task (pico `zp_start_read_task`). Idempotent, as
/// pico's is. From inside one of the session's own callbacks it answers
/// `_Z_ERR_INVALID` and changes nothing, as pico's does from its executor's
/// thread. Made while another thread stops the task, it starts it anew once the
/// stop has ended, as pico's waits for its executor; a build with
/// `task-deadlines` answers `ZEXT_ERR_READ_TASK_RUNS` instead. A system that gives no thread
/// answers `_Z_ERR_SYSTEM_TASK_FAILED`, as `z_task_init` does on every host
/// (`crate::os::answers`), and the task is not running. A closed session answers `_Z_ERR_SESSION_CLOSED`, as its other
/// doors do (cell `zp_start_read_task 1 live-empty`). The task of a session whose open returned before its links
/// (`link-activation` `at-first-run`) opens them on its own thread, and the
/// start does not wait for them: a refusal of them closes the session.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_start_read_task(
    zs: *mut z_loaned_session_t,
    options: *const c_void,
) -> ZResult {
    tell_start_options("zp_start_read_task", options);
    guarded(|| match session_of(zs) {
        // No thread of the library drives a session the application drives.
        Ok(handle) if handle.drive_thread.is_some() => crate::result::ZEXT_ERR_APP_DRIVEN,
        // A prepared session starts no read task before its start (`zext_session_start`).
        Ok(handle) if handle.drive.waits_for_start() => crate::result::ZEXT_ERR_SESSION_NOT_STARTED,
        Ok(handle) => read_task_start_code(handle.drive.start_read_task()),
        Err(code) => code,
    })
}

/// Start the session `zs` a `zext_open` left prepared (`ZEXT_OPEN_START_LATER`): its links
/// opened on the calling thread as its open would have opened them, or handed on to the first
/// step made of it under `link-activation` `at-first-run`, and then its read task started where
/// the open's options asked for it. `Z_OK`; `Z_ERR_NULL` for no session; `Z_EINVAL` for one not
/// prepared or started already, which changes nothing; `Z_ERR_SESSION_CLOSED` for a closed one,
/// or one whose close began before the start took it; for links refused, the code `z_open`
/// answers them with, the session closed; for a read task that did not start,
/// `zp_start_read_task`'s code, the links open.
///
/// # Safety
/// `zs` is null or a loaned session of this library.
#[cfg(feature = "open-declared")]
pub(crate) unsafe fn start_prepared(zs: *const z_loaned_session_t) -> ZResult {
    let Some(handle) = session_handle(zs) else {
        return Z_ERR_NULL;
    };
    match handle.drive.start_held_links() {
        Ok(()) => {}
        Err(wz_capi_coop::StartRefused::NotPrepared) => return crate::result::Z_EINVAL,
        Err(wz_capi_coop::StartRefused::Closed) => return Z_ERR_SESSION_CLOSED,
        Err(wz_capi_coop::StartRefused::Links(ref refused)) => return coop_open_refusal(refused),
    }
    #[cfg(feature = "multi-thread")]
    if handle
        .start_task_at_start
        .swap(false, core::sync::atomic::Ordering::AcqRel)
    {
        return read_task_start_code(handle.drive.start_read_task());
    }
    Z_OK
}

/// The code a start of the read task answers with: zenoh-pico's start's, and for a thread the system
/// did not give the one code every host answers (`crate::os::answers`).
#[cfg(feature = "multi-thread")]
fn read_task_start_code(started: Result<(), ReadTaskStartRefused>) -> ZResult {
    match started {
        Ok(()) => Z_OK,
        Err(ReadTaskStartRefused::CalledFromReadTask) => Z_EINVAL,
        Err(ReadTaskStartRefused::Closed) => Z_ERR_SESSION_CLOSED,
        #[cfg(not(feature = "call-cause"))]
        Err(ReadTaskStartRefused::NoThread) => crate::os::answers::NO_THREAD,
        #[cfg(feature = "call-cause")]
        Err(ReadTaskStartRefused::NoThread) => crate::call_cause::because(
            crate::os::answers::NO_THREAD,
            crate::call_cause::Why::of(wz_session_core::link::LinkCauseKind::NoThread),
        ),
        Err(ReadTaskStartRefused::NoRoom) => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
        // What the program stated of the task's threads and the host did not take
        // (`task-attributes`): an attribute it has no form of, a value it does not take, or one
        // refused to the process, the task's thread then not started.
        Err(ReadTaskStartRefused::AttributesRefused(refused)) => match refused {
            wz_capi_port::AttributeRefusal::Unsupported => crate::result::ZEXT_ERR_UNSUPPORTED,
            wz_capi_port::AttributeRefusal::OutOfRange => crate::result::Z_EINVAL,
            wz_capi_port::AttributeRefusal::NotPermitted => {
                crate::result::Z_ERR_FAILED_TO_SPAWN_TASK
            }
        },
        // A thread of the task that did not begin by the start's deadline the program stated
        // (`task-deadlines`): the task is not running.
        #[cfg(feature = "task-deadlines")]
        Err(ReadTaskStartRefused::TimedOut) => crate::result::Z_ETIMEDOUT,
        // A stop that gave up at its deadline has not seen every thread of the task end: the
        // task's threads still run, as for an arm while the task runs.
        #[cfg(feature = "task-deadlines")]
        Err(ReadTaskStartRefused::Stopping) => crate::result::ZEXT_ERR_READ_TASK_RUNS,
    }
}

/// The code a stop of the read task answers with: zenoh-pico's `_Z_ERR_INVALID` from inside one
/// of the session's own callbacks, and `Z_ETIMEDOUT` for one that gave up at the deadline the
/// program stated (`task-deadlines`), the rest of the task's threads left to a later stop.
#[cfg(feature = "multi-thread")]
fn read_task_stop_code(stopped: Result<(), wz_capi_port::ReadTaskStopRefused>) -> ZResult {
    match stopped {
        Ok(()) => Z_OK,
        Err(wz_capi_port::ReadTaskStopRefused::CalledFromReadTask) => Z_EINVAL,
        #[cfg(feature = "task-deadlines")]
        Err(wz_capi_port::ReadTaskStopRefused::TimedOut) => crate::result::Z_ETIMEDOUT,
    }
}

/// Stop the session's read task (pico `zp_stop_read_task`). Idempotent, as
/// pico's is. The session reads nothing and sends no keep-alive until it is
/// started again; a put still writes, on the caller's thread as pico's does.
/// It returns once no callback is running, as pico's does after joining its
/// executor's thread, a call made while another thread stops the task as well.
/// From inside one of the session's own callbacks it answers
/// `_Z_ERR_INVALID` while the task runs, being stopped or not, and stops
/// nothing. In a build with
/// `task-deadlines`, with a stop deadline stated
/// (`zext_session_task_set_attributes`) it answers `Z_ETIMEDOUT` at the
/// deadline, and a later stop, or the close, waits for the rest. A loan that holds no session is
/// refused as every other door of a session refuses it (`session_of`).
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_stop_read_task(zs: *mut z_loaned_session_t) -> ZResult {
    guarded(|| match session_of(zs) {
        Ok(handle) => read_task_stop_code(handle.drive.stop_read_task()),
        Err(refused) => refused,
    })
}

/// pico `zp_start_lease_task`: starts nothing, as pico's does not, the lease being checked by the
/// executor `zp_start_read_task` starts. No session, and a closed one, are refused as that start
/// refuses them (cell `zp_start_lease_task 1 live-empty`). A session whose `lease-beside-read`
/// policy is on has a lease task, which the read task's start starts: there this starts the one
/// [`zp_stop_lease_task`] ended while the read task runs, answering a host that gives it no thread
/// as that start does, and nothing beside one that runs, or with no read task running.
///
/// # Safety
/// `zs` must be null or a live loaned session.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_start_lease_task(
    zs: *mut z_loaned_session_t,
    options: *const c_void,
) -> ZResult {
    tell_start_options("zp_start_lease_task", options);
    guarded(|| match session_of(zs) {
        Ok(handle) if handle.drive.is_closed() => Z_ERR_SESSION_CLOSED,
        #[cfg(feature = "lease-beside-read")]
        Ok(handle) => read_task_start_code(handle.drive.start_own_lease_task()),
        #[cfg(not(feature = "lease-beside-read"))]
        Ok(_) => Z_OK,
        Err(refused) => refused,
    })
}

/// pico `zp_stop_lease_task` — a no-op in pico 1.10.1 too. A session whose `lease-beside-read`
/// policy is on has its lease task ended once this returns, its read task left running, which sends
/// the keep-alives between its callbacks until [`zp_start_lease_task`] or the next start of the read
/// task. It may be called from a callback of the session. `Z_OK` whatever the session.
///
/// # Safety
/// `zs` must be null or a live loaned session.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_stop_lease_task(zs: *mut z_loaned_session_t) -> ZResult {
    guarded(|| {
        #[cfg(feature = "lease-beside-read")]
        if let Ok(handle) = session_of(zs) {
            handle.drive.stop_own_lease_task();
        }
        #[cfg(not(feature = "lease-beside-read"))]
        let _ = zs;
        Z_OK
    })
}

/// pico `zp_spin_once` — no-op (the drive loop IS the executor this pumps).
///
/// This is the export the SINGLE-THREADED example pair is built around.
/// `z_pub_st.c` / `z_sub_st.c` compile only under `Z_FEATURE_MULTI_THREAD == 0`,
/// where pico has no background executor thread and the application is
/// responsible for advancing the session by hand: each loop iteration sleeps and
/// then calls this to run ONE pending task (read, lease, keep-alive, accept,
/// connect) off pico's task queue
/// (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h:3336-3345`).
///
/// wz has no such queue to drain. Its session SELF-DRIVES — the face's drive
/// loop performs the read / lease / keep-alive work on its own runtime whether
/// or not the C thread ever calls in — so the faithful shim is to return
/// immediately, exactly as the `zp_start_read_task` / `zp_start_lease_task`
/// family above already does for the multi-threaded build.
///
/// The divergence is deliberate and one-directional: wz makes progress the
/// caller did not ask for, never less. A program written against the
/// single-threaded contract therefore behaves as its author intended (its
/// samples flow, its lease is held), while one that never called this would ALSO
/// work here — which is the honest statement of what wz's runtime model gives
/// up, not a claim that the call is meaningless.
///
/// R2528 — the return type is `bool`, and it CHANGED under us. zenoh-pico
/// 1.9.0 declared `void zp_spin_once(const z_loaned_session_t *zs);` and 1.10.1
/// declares `bool zp_spin_once(const z_loaned_session_t *zs);`. That single
/// declaration is the ENTIRE ABI delta of the public API headers between those
/// releases — measured by diffing them, not supposed — so a drop-in that kept
/// returning `void` would have been the one place the 1.10.1 bump made wz wrong.
///
/// Upstream's own words for the value: "Returns `false` if there are no more
/// tasks that can be executed immediately. This can only happen when
/// `Z_RUNTIME_IDLE_READ_TASK_SLEEP` is set to positive value; otherwise read
/// tasks always reschedule immediately, and `true` is always returned unless the
/// session is closed."
///
/// So under the default configuration the value reduces to "the session is
/// still alive", and that is what wz answers. It is a strictly BETTER answer
/// than the shim could give before: the previous doc here recorded, as a
/// limitation, that "pico reports no status here, so a null or dead session
/// cannot be signalled to the caller". Upstream has since given the call a
/// channel for exactly that, and wz now uses it.
///
/// wz never returns `false` for "no work to do", and that is the same
/// one-directional divergence the paragraphs above describe rather than a new
/// one: wz has no task queue to be empty. `Z_RUNTIME_IDLE_READ_TASK_SLEEP` is a
/// pico scheduling knob with no wz counterpart, so the branch that would return
/// `false` on a live session does not exist here.
///
/// A panic yields `false` — a spin that unwound made no progress, and claiming
/// otherwise is the direction that misleads.
#[cfg(not(feature = "multi-thread"))]
#[no_mangle]
pub unsafe extern "C" fn zp_spin_once(zs: *const z_loaned_session_t) -> bool {
    // Upstream: `if (!z_session_is_closed(zs)) { return _z_runtime_spin_once(..); } return
    // false;`, so a closed session answers `false` like a null one. The engine answers the
    // rest: one that drives itself answers "alive", one the program steps runs the turn.
    // A session the application drives spins on its drive thread alone; a refusal has no code
    // to answer with here, so it answers `false`, as a spin with nothing to do would.
    let spun = crate::ffi::guard_val(|| {
        session_handle(zs)
            .is_some_and(|handle| driven(handle, || handle.drive.spin_once()).unwrap_or(false))
    });
    // The turn is over: what it told the library's log is handed on, on the program's thread.
    wz_session_core::diag::flush();
    spun
}

// --- the single-threaded entry points (pico `Z_FEATURE_MULTI_THREAD == 0`) --
//
// A program compiled against pico's single-threaded headers advances its session
// by hand with these three and `zp_spin_once`, which upstream declares (and defines)
// only when `Z_FEATURE_MULTI_THREAD == 0` (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h`,
// `vendor/zenoh-pico/src/api/api.c` `zp_read` .. `zp_spin_once`), and so does this crate,
// without `multi-thread`. The two header arms are two builds: they differ in the size of
// structs the C program allocates (`z_open_options_t`, the channel collections), so one
// cdylib cannot serve both.
//
// The wz session drives itself, so each is the same one-directional divergence
// `zp_spin_once` documents: the work a call would trigger (a read, a keep-alive, a
// join) is done by the session on its own schedule whether or not the call is made,
// and the call answers what upstream answers for a live session.

/// Run `call`, one of this arm's calls that drive `handle`'s session (`zp_read`, `zp_spin_once`,
/// `zp_send_keep_alive`, `zp_send_join`): for a session the application drives, on its drive
/// thread alone and never inside its step (`crate::drive_mode::drive_call`), the code of the
/// refusal otherwise; for any other session, as it is. Inside a call of the session's own transport
/// none is made, whoever drives the session.
#[cfg(not(feature = "multi-thread"))]
#[inline(always)]
fn driven<R>(handle: &PicoSessionHandle, call: impl FnOnce() -> R) -> Result<R, ZResult> {
    if engine_ref(handle).is_in_program_call() {
        return Err(crate::result::ZEXT_ERR_STEP_REENTERED);
    }
    #[cfg(feature = "config-drive")]
    {
        crate::drive_mode::drive_call(handle.drive_thread.as_ref(), call)
    }
    #[cfg(not(feature = "config-drive"))]
    {
        let _ = handle;
        Ok(call())
    }
}

/// pico `zp_read_options_t` (`api/types.h`, `Z_FEATURE_MULTI_THREAD == 0`): one `bool`.
#[cfg(not(feature = "multi-thread"))]
#[repr(C)]
pub struct zp_read_options_t {
    pub single_read: bool,
}

/// pico `zp_send_keep_alive_options_t`: one byte so the struct is not empty.
#[cfg(not(feature = "multi-thread"))]
#[repr(C)]
pub struct zp_send_keep_alive_options_t {
    pub __dummy: u8,
}

/// pico `zp_send_join_options_t`: one byte so the struct is not empty.
#[cfg(not(feature = "multi-thread"))]
#[repr(C)]
pub struct zp_send_join_options_t {
    pub __dummy: u8,
}

/// The defaults [`zp_read_options_default`] writes: not a single read.
#[cfg(not(feature = "multi-thread"))]
const READ_DEFAULTS: Defaults = defaults!(zp_read_options_t);

/// pico `zp_read_options_default`: `single_read = false`.
#[cfg(not(feature = "multi-thread"))]
#[no_mangle]
pub unsafe extern "C" fn zp_read_options_default(options: *mut zp_read_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), READ_DEFAULTS) };
}

/// pico `zp_read`: read and process what the session's links hold. zenoh-pico's read answers by
/// its transport (`vendor/zenoh-pico/src/transport/common/read.c` @
/// `z_result_t _z_read(_z_transport_t *zt, bool single_read) {`), and so does this one:
///
/// - a session with no transport, one closed (its close let its links go) or a client's whose
///   link is gone, answers `_Z_ERR_TRANSPORT_NOT_AVAILABLE`, and reads nothing; one whose open
///   returned before its links (`link-activation` `at-first-run`) and whose links did not come up
///   answers the code `z_open` would have;
/// - one whose transport carries no peer and joined no group, a peer that listens and that no
///   peer dialled, as the read's own facts of its faces tell it, answers
///   `_Z_ERR_TRANSPORT_RX_FAILED`, the code of zenoh-pico's guard against
///   no peer (`vendor/zenoh-pico/src/transport/unicast/read.c` @
///   `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_RX_FAILED);`), and reads nothing. That guard never holds
///   upstream: the first peer of an empty list is not null
///   (`vendor/zenoh-pico/src/collections/list.c` @
///   `void *_z_slist_value(const _z_slist_t *node) { return _z_slist_node_value(node); }`), and
///   zenoh-pico's read goes through it, so upstream defines no answer there;
/// - a read that took input answers `Z_OK`, and one that found none `_Z_NO_DATA_PROCESSED`, or
///   for a single read, whose message never came, `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES` on a
///   stream and `_Z_ERR_TRANSPORT_RX_FAILED` on a link of datagrams, whose receive found none
///   (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `ret = _Z_ERR_TRANSPORT_RX_FAILED;`;
///   [`Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES`], [`Z_NO_DATA_PROCESSED`]).
///
/// A single read (`single_read`) takes one transport message, a link's batch or a datagram, and
/// leaves what came behind it to the next read, as the header states it
/// (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
/// `Read a single packet instead of the whole buffer`). Of several links that hold input it takes
/// the first's in the order the links were given places, and zenoh-pico's reads its first peer
/// alone (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_Z_RETURN_IF_ERR(_z_unicast_recv_t_msg(ztu, &t_msg));`).
///
/// A null session answers `_Z_ERR_SESSION_CLOSED`, where zenoh-pico reads through the pointer.
///
/// A session has one reader at a time. A `zp_read` made while another reads it (a second
/// program thread's `zp_read` or step, or a read from inside a callback) reads nothing and
/// answers as one that found no input does. Under the `concurrent-reads` policy it waits for the
/// reader to finish instead, for at most the session's wait for input (pico's socket timeout).
/// zenoh-pico's read waits on its receive mutex with no bound; to a program that reads its session
/// from one thread, as pico documents, the two are the same.
#[cfg(not(feature = "multi-thread"))]
#[no_mangle]
pub unsafe extern "C" fn zp_read(
    zs: *const z_loaned_session_t,
    options: *const zp_read_options_t,
) -> ZResult {
    guarded(|| {
        let single = !options.is_null() && (*options).single_read;
        let Some(handle) = session_handle(zs) else {
            return Z_ERR_SESSION_CLOSED;
        };
        let read = match driven(handle, || engine_ref(handle).read_took(single)) {
            Ok(read) => read,
            Err(code) => return code,
        };
        // The read is over: what it told the library's log is handed on, on the program's thread.
        wz_session_core::diag::flush();
        match read {
            Ok(ReadTook::Input) => Z_OK,
            Ok(ReadTook::NoLink) => Z_ERR_TRANSPORT_RX_FAILED,
            Ok(ReadTook::NoDatagram) if single => Z_ERR_TRANSPORT_RX_FAILED,
            Ok(ReadTook::Nothing | ReadTook::NoDatagram) if single => {
                Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES
            }
            Ok(ReadTook::Nothing | ReadTook::NoDatagram) => Z_NO_DATA_PROCESSED,
            // Closed before or while it read: its links went with the close.
            Ok(ReadTook::NoTransport) | Err(_) => handle.closed_code(Z_ERR_TRANSPORT_NOT_AVAILABLE),
        }
    })
}

/// The defaults [`zp_send_keep_alive_options_default`] writes.
#[cfg(not(feature = "multi-thread"))]
const SEND_KEEP_ALIVE_DEFAULTS: Defaults = defaults!(zp_send_keep_alive_options_t);

/// pico `zp_send_keep_alive_options_default`.
#[cfg(not(feature = "multi-thread"))]
#[no_mangle]
pub unsafe extern "C" fn zp_send_keep_alive_options_default(
    options: *mut zp_send_keep_alive_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), SEND_KEEP_ALIVE_DEFAULTS) };
}

/// pico `zp_send_keep_alive`: send a KeepAlive now, on each link that is up and in each group the
/// session joined. A session with no transport, one closed (its close let its links go) or a client's whose link is gone, answers
/// `_Z_ERR_TRANSPORT_NOT_AVAILABLE`, as zenoh-pico's does on a transport cleared
/// (`vendor/zenoh-pico/src/transport/common/lease.c` @
/// `z_result_t _z_send_keep_alive(_z_transport_t *zt) {`). A peer that listens sends one to each
/// node that dialled it, and has none to send while nobody did; zenoh-pico's writes it on its
/// listening socket, which takes no write, and answers that send's failure: the cell
/// `z_open 0 scene-listener-keep-alive`. A null session answers
/// `_Z_ERR_SESSION_CLOSED`, where zenoh-pico reads through the pointer.
#[cfg(not(feature = "multi-thread"))]
#[no_mangle]
pub unsafe extern "C" fn zp_send_keep_alive(
    zs: *const z_loaned_session_t,
    _options: *const zp_send_keep_alive_options_t,
) -> ZResult {
    guarded(|| {
        let Some(handle) = session_handle(zs) else {
            return Z_ERR_SESSION_CLOSED;
        };
        driven(handle, || {
            engine_ref(handle).make_first_step();
            if !engine_ref(handle).has_transport() {
                return handle.closed_code(Z_ERR_TRANSPORT_NOT_AVAILABLE);
            }
            match handle.drive.send_keep_alive() {
                Ok(()) => Z_OK,
                // Closed while it sent: its links went with the close.
                Err(_) => handle.closed_code(Z_ERR_TRANSPORT_NOT_AVAILABLE),
            }
        })
        .unwrap_or_else(|code| code)
    })
}

/// The defaults [`zp_send_join_options_default`] writes.
#[cfg(not(feature = "multi-thread"))]
const SEND_JOIN_DEFAULTS: Defaults = defaults!(zp_send_join_options_t);

/// pico `zp_send_join_options_default`.
#[cfg(not(feature = "multi-thread"))]
#[no_mangle]
pub unsafe extern "C" fn zp_send_join_options_default(options: *mut zp_send_join_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), SEND_JOIN_DEFAULTS) };
}

/// pico `zp_send_join`: send a Join now. zenoh-pico sends one only on a multicast or raw-ethernet
/// transport and answers `_Z_ERR_TRANSPORT_NOT_AVAILABLE` on any other: a unicast one, or one its
/// close or the loss of its link cleared (`vendor/zenoh-pico/src/transport/common/lease.c` @
/// `// Join task only applies to multicast transports`). A session that joined a group asks the
/// group's loop for its JOIN, which then keeps its cadence from it, and answers `Z_OK`; one that
/// joined none, or that is closed, its close having let its links go, has no such transport. A null
/// session answers `_Z_ERR_SESSION_CLOSED`, where zenoh-pico reads through the pointer.
#[cfg(not(feature = "multi-thread"))]
#[no_mangle]
pub unsafe extern "C" fn zp_send_join(
    zs: *const z_loaned_session_t,
    _options: *const zp_send_join_options_t,
) -> ZResult {
    guarded(|| {
        let Some(handle) = session_handle(zs) else {
            return Z_ERR_SESSION_CLOSED;
        };
        driven(handle, || {
            engine_ref(handle).make_first_step();
            // Either engine's groups, through the port's trait, named: the cooperative engine's own
            // method of that name is its crate's alone. A session closed meanwhile is refused there.
            #[cfg(feature = "multicast-transport")]
            if wz_capi_port::SessionApi::send_join_on_groups(engine_ref(handle))
                .is_ok_and(|asked| asked != 0)
            {
                return Z_OK;
            }
            handle.closed_code(Z_ERR_TRANSPORT_NOT_AVAILABLE)
        })
        .unwrap_or_else(|code| code)
    })
}

// --- TX batching (pico `zp_batch_*`) ---------------------------------------

/// Open a TX batching window (pico `zp_batch_start`).
///
/// pico drives ONE transport, so its batch control is a single call
/// (`src/api/api.c:2444-2450` into `_z_transport_start_batching`). wz holds N
/// faces, so the window opens on each — the same fan-out every other
/// session-level export here performs. Upstream's `z_pub_thr.c` brackets its
/// publish loop with `zp_batch_start` / `zp_batch_stop`, which is what makes it
/// a THROUGHPUT benchmark rather than a publish loop.
///
/// A window already open answers `_Z_ERR_GENERIC` (-128) and stands as it stood: `zp_batch_stop`
/// alone closes it, and a flush leaves it open.
#[no_mangle]
pub unsafe extern "C" fn zp_batch_start(zs: *const z_loaned_session_t) -> ZResult {
    batch_door(zs, BatchStep::Start)
}

/// Flush every open batch window without closing it (pico `zp_batch_flush`).
///
/// Exported alongside its two siblings even though no upstream example calls it:
/// an asymmetric family fails to link for the NEXT program rather than this one,
/// which is the lesson this crate already paid for once with
/// `z_put_options_default`.
#[no_mangle]
pub unsafe extern "C" fn zp_batch_flush(zs: *const z_loaned_session_t) -> ZResult {
    batch_door(zs, BatchStep::Flush)
}

/// Close every batch window, draining what it holds (pico `zp_batch_stop`).
#[no_mangle]
pub unsafe extern "C" fn zp_batch_stop(zs: *const z_loaned_session_t) -> ZResult {
    batch_door(zs, BatchStep::Stop)
}

/// The body the three batch doors share, out of line so that none of them holds a copy of the
/// session's lookup and the step. pico answers a loan of no session as a closed one for all
/// three (`if (_Z_RC_IS_NULL(zs)) _Z_ERROR_RETURN(_Z_ERR_SESSION_CLOSED);`), which reads through a
/// null pointer: that one is refused `Z_ERR_NULL`. It answers a session with no
/// transport `_Z_ERR_TRANSPORT_NOT_AVAILABLE`, a start whose window is open already
/// `_Z_ERR_GENERIC` (`vendor/zenoh-pico/src/transport/transport.c` @
/// `if (ztc->_batch_state == _Z_BATCHING_ACTIVE) {`), and a flush or a stop whose link did not write, or
/// failed, what the window held as the failed send (`wz_capi_coop::BatchStepped::written`). A
/// closed session, or one whose close has begun, is answered closed as at every write's door: its
/// close ended its links, where upstream's close leaves the transport standing and its batch doors
/// go on sending on it.
///
/// # Safety
/// `zs` must be null or a live loaned session.
#[inline(never)]
unsafe fn batch_door(zs: *const z_loaned_session_t, step: BatchStep) -> ZResult {
    guarded(|| match session_handle(zs) {
        Some(handle) => {
            let engine = engine_ref(handle);
            // Read by the one body every write's door reads the session's life in; a prepared
            // session holds no transport yet, which the next reading answers.
            let refused = crate::pubsub::life_refusal(engine);
            if refused == Z_ERR_SESSION_CLOSED {
                return Z_ERR_SESSION_CLOSED;
            }
            #[cfg(feature = "app-transport")]
            if refused == Z_ERR_TRANSPORT_TX_FAILED {
                return refused;
            }
            // The step reads the transport off the links and groups it reaches, and asks the
            // session only where none took it (`wz_capi_coop::Session::batch_door`). A client's
            // link that did not write what the step handed it is a send that failed, as
            // zenoh-pico's client answers a write its blocking socket did not take
            // (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`).
            match engine.batch_door(step) {
                Err(wz_capi_coop::BatchRefused::NoTransport) => Z_ERR_TRANSPORT_NOT_AVAILABLE,
                Err(wz_capi_coop::BatchRefused::AlreadyOpen) => Z_ERR_GENERIC,
                Ok(true) => Z_OK,
                Ok(false) => unwritten(engine),
            }
        }
        None => crate::abi::vacant_code(zs, Z_ERR_SESSION_CLOSED),
    })
}

/// The three batch doors share one body: each refuses a null pointer, and answers a loan of no
/// session as a closed one.
#[cfg(test)]
mod batch_door_tests {
    use super::*;

    #[test]
    fn every_batch_door_answers_no_session_as_a_closed_one() {
        // SAFETY: a null pointer and a loan holding no session are what the doors refuse.
        unsafe {
            let empty = z_owned_session_t::null_value();
            let loaned = z_session_loan(&empty);
            for door in [zp_batch_start, zp_batch_flush, zp_batch_stop] {
                assert_eq!(door(core::ptr::null()), Z_ERR_NULL);
                assert_eq!(door(loaned), Z_ERR_SESSION_CLOSED);
            }
        }
    }

    /// Turned red by a stop that answers a loan of no session as a null pointer.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_read_task_stop_tells_a_null_pointer_from_a_loan_of_no_session() {
        let mut empty = z_owned_session_t::null_value();
        // SAFETY: a null pointer and a loan holding no session are what the door refuses.
        unsafe {
            assert_eq!(zp_stop_read_task(core::ptr::null_mut()), Z_ERR_NULL);
            assert_eq!(zp_stop_read_task(z_session_loan_mut(&mut empty)), Z_EINVAL);
        }
    }
}

// --- R311y559: the entity-identity accessors --------------------------------
//
// Every zenoh entity a program declares has a GLOBAL id — the session's zid
// paired with a session-scope entity id — and upstream exports one accessor per
// entity kind. The census found the whole family missing, which is why they
// live together here rather than beside each handle type: they are one claim
// with five spellings, and splitting them across five modules is how the
// `zid` half ends up read from a different place in each.

/// The global id of an entity declared on `zs`, or the empty id when the
/// session is gone.
///
/// The `zid` half always comes from the SESSION, never from the handle: an
/// entity's identity is `(this session's zid, this entity's eid)`, and reading
/// the zid per-handle would be a second source for a fact that has one.
#[cfg(feature = "unstable-api")]
pub(crate) unsafe fn entity_global_id(
    zs: &PicoSessionHandle,
    eid: wz_session_core::wire_id::EntityId,
) -> crate::entity::z_entity_global_id_t {
    crate::entity::z_entity_global_id_t {
        zid: crate::zid::z_id_t { id: zs.drive.zid() },
        eid,
    }
}

/// The session's own global id (pico `z_session_id`) — its zid with entity id
/// 0, which is what upstream reports for the session entity itself.
///
/// # Safety
/// `zs` must be null or a live loaned session.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_session_id(
    zs: *const z_loaned_session_t,
) -> crate::entity::z_entity_global_id_t {
    crate::ffi::guard_val(|| match session_handle(zs) {
        Some(handle) => entity_global_id(handle, 0),
        None => crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t::empty(),
            eid: 0,
        },
    })
}

/// Whether the session has been closed (pico `z_session_is_closed`).
///
/// A NULL / spent handle reports CLOSED. That is the safe direction and it is
/// also the truthful one: a program holding a session it has already dropped
/// has no open session, and reporting "open" would invite it to publish
/// through a dead handle.
///
/// # Safety
/// `zs` must be null or a live loaned session.
#[no_mangle]
pub unsafe extern "C" fn z_session_is_closed(zs: *const z_loaned_session_t) -> bool {
    crate::ffi::guard_val(|| match session_handle(zs) {
        Some(handle) => handle.drive.is_closed(),
        None => true,
    })
}

/// Borrow a publisher's keyexpr (pico `z_publisher_keyexpr`): null once its session is gone, whose
/// engine kept the key in the publisher's row.
///
/// # Safety
/// `publisher` must be null or a live loaned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_keyexpr(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    crate::ffi::guard_val(|| {
        // SAFETY: the caller's: a null or live loaned publisher.
        unsafe { crate::write_filter::filtered_at(publisher.cast()) }.map_or(
            core::ptr::null(),
            crate::write_filter::FilterHandle::loaned_keyexpr,
        )
    })
}

/// A publisher's global entity id (pico `z_publisher_id`).
///
/// # Safety
/// `publisher` must be null or a live loaned publisher.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_publisher_id(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
) -> crate::entity::z_entity_global_id_t {
    // SAFETY: the caller's: a null or live loaned publisher.
    entity_id_of(
        unsafe { crate::write_filter::filtered_at(publisher.cast()) }
            .and_then(crate::write_filter::FilterHandle::global_id),
    )
}

/// Borrow a querier's keyexpr (pico `z_querier_keyexpr`).
///
/// # Safety
/// `querier` must be null or a live loaned querier.
#[cfg(feature = "query")]
#[no_mangle]
pub unsafe extern "C" fn z_querier_keyexpr(
    querier: *const crate::querier::z_loaned_querier_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    crate::ffi::guard_val(|| {
        // SAFETY: the caller's: a null or live loaned querier.
        unsafe { crate::write_filter::filtered_at(querier.cast()) }.map_or(
            core::ptr::null(),
            crate::write_filter::FilterHandle::loaned_keyexpr,
        )
    })
}

/// A querier's global entity id (pico `z_querier_id`).
///
/// # Safety
/// `querier` must be null or a live loaned querier.
#[cfg(all(feature = "query", feature = "unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_querier_id(
    querier: *const crate::querier::z_loaned_querier_t,
) -> crate::entity::z_entity_global_id_t {
    // SAFETY: the caller's: a null or live loaned querier.
    entity_id_of(
        unsafe { crate::write_filter::filtered_at(querier.cast()) }
            .and_then(crate::write_filter::FilterHandle::global_id),
    )
}

/// Borrow a subscriber's keyexpr (pico `z_subscriber_keyexpr`).
///
/// # Safety
/// `subscriber` must be null or a live loaned subscriber.
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_keyexpr(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    // The loan lies in the subscription's row, where its declaration wrote it.
    crate::ffi::guard_val(
        || match crate::entity_handle::entity_of(subscriber.cast()) {
            Some(handle) => handle.key_loan(),
            None => core::ptr::null(),
        },
    )
}

/// A subscriber's global entity id (pico `z_subscriber_id`).
///
/// The `eid` is read off the session's record of the subscription, which the handle names by its
/// row: the one id the session numbered it by, not a copy the handle keeps. A closed session
/// holds no record, and the null id is answered, as zenoh-pico answers a subscriber of a closed
/// session.
///
/// # Safety
/// `subscriber` must be null or a live loaned subscriber.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_id(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
) -> crate::entity::z_entity_global_id_t {
    row_entity_id(subscriber.cast())
}

/// The global id of an entity whose block holds its handle, its session's engine and its row
/// ([`crate::entity_handle::EntityHandle`]): a subscriber's, a liveliness subscriber's and a
/// queryable's. One body for every such door, the eid read off the session's record of the row and
/// the zid off the session, never a copy the handle keeps; a closed session holds no record, and
/// the null id is answered, as zenoh-pico answers an entity of a closed session.
///
/// # Safety
/// `loaned` is null or a live loaned subscriber or queryable.
#[cfg(feature = "unstable-api")]
#[inline(never)]
unsafe fn row_entity_id(loaned: *const c_void) -> crate::entity::z_entity_global_id_t {
    entity_id_of(
        // SAFETY: the caller's.
        unsafe { crate::entity_handle::entity_of(loaned) }.and_then(|handle| {
            let engine = handle.engine()?;
            let eid = wz_capi_port::SessionApi::entity_id_of(&*engine, handle.row())?;
            Some((engine, eid))
        }),
    )
}

/// A queryable's global entity id (pico `z_queryable_id`).
///
/// # Safety
/// `queryable` must be null or a live loaned queryable.
#[cfg(all(feature = "queryable", feature = "unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_queryable_id(
    queryable: *const crate::query::z_loaned_queryable_t,
) -> crate::entity::z_entity_global_id_t {
    row_entity_id(queryable.cast())
}

/// An advanced publisher's global entity id (pico `ze_advanced_publisher_id`).
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher.
#[cfg(feature = "advanced")]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_id(
    pub_: *const crate::advanced::ze_loaned_advanced_publisher_t,
) -> crate::entity::z_entity_global_id_t {
    entity_id_of(crate::advanced::advanced_publisher_identity(pub_))
}

/// Borrow an advanced publisher's keyexpr (pico
/// `ze_advanced_publisher_keyexpr`).
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher.
#[cfg(feature = "advanced")]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_keyexpr(
    pub_: *const crate::advanced::ze_loaned_advanced_publisher_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    crate::advanced::advanced_publisher_keyexpr(pub_)
}

/// An advanced subscriber's global entity id (pico
/// `ze_advanced_subscriber_id`).
///
/// # Safety
/// `sub` must be null or a live loaned advanced subscriber.
#[cfg(feature = "advanced")]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_id(
    sub: *const crate::advanced::ze_loaned_advanced_subscriber_t,
) -> crate::entity::z_entity_global_id_t {
    entity_id_of(crate::advanced::advanced_subscriber_identity(sub))
}

/// Borrow an advanced subscriber's keyexpr (pico
/// `ze_advanced_subscriber_keyexpr`).
///
/// # Safety
/// `sub` must be null or a live loaned advanced subscriber.
#[cfg(feature = "advanced")]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_keyexpr(
    sub: *const crate::advanced::ze_loaned_advanced_subscriber_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    crate::advanced::advanced_subscriber_keyexpr(sub)
}

/// Project an optional `(zid, eid)` into the ABI's global id, with the empty id
/// standing for a null / spent handle.
///
/// One projection for all seven accessors above so the "what does a dead handle
/// report" answer cannot differ between them — the class of asymmetry this
/// crate has already paid for. The zid is the session's alone, so a door hands the engine it
/// holds and its entity's `eid`.
// Out of line: each door inlined the read of the session's zid and the engine's let go.
#[cfg(feature = "unstable-api")]
#[inline(never)]
fn entity_id_of(
    entity: Option<(EngineHold, wz_session_core::wire_id::EntityId)>,
) -> crate::entity::z_entity_global_id_t {
    match entity {
        // A closed session's entity has the null id, whichever of its records still keeps an eid.
        Some((engine, eid)) if !engine.is_closed() => crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t {
                id: wz_capi_port::SessionApi::zid(&*engine),
            },
            eid,
        },
        _ => crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t::empty(),
            eid: 0,
        },
    }
}

// --- R311y559: the remaining option defaults + the two `zp_` task probes -----

/// pico `z_subscriber_options_t`.
///
/// The struct is `{ z_locality_t allowed_origin; }` under
/// `Z_FEATURE_LOCAL_SUBSCRIBER` (4 B) and `{ uint8_t __dummy; }` without it (1 B
/// MEASURED), and this crate follows the switch with `locality-options-sub`. Without
/// it the field a caller could set does not exist and the subscriber takes the
/// locality of every entity of the build: remote only without `local-subscriber`,
/// as pico's is with no local path compiled in, and every one with it.
#[repr(C)]
pub struct z_subscriber_options_t {
    #[cfg(feature = "locality-options-sub")]
    pub allowed_origin: crate::locality::z_locality_t,
    #[cfg(not(feature = "locality-options-sub"))]
    pub __dummy: u8,
}

crate::locality::locality_option_field!(
    z_subscriber_options_t,
    allowed_origin,
    "locality-options-sub",
    "local-subscriber"
);

/// pico `z_open_options_t`, 16 B measured:
/// `{ bool auto_start_read_task; bool auto_start_lease_task; z_task_attr_t* }`.
///
/// `auto_start_read_task` is READ: pico starts its executor in `z_open` only
/// `if (opts.auto_start_read_task)`
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (opts.auto_start_read_task) {`), and
/// so does `z_open` here; a session opened with it off is connected or bound and
/// reads nothing until `zp_start_read_task`.
///
/// `auto_start_lease_task` is not read by pico 1.10.1's `z_open` either (its
/// header calls both flags deprecated and the lease task is a no-op), so its only
/// observable part is the DEFAULT `z_open_options_default` writes, which the
/// options-default leg compares. `executor_task_attributes` are the attributes of
/// pico's executor thread, which this session has no such thread to apply to.
///
/// With `admin-space` the struct gains pico's trailing `bool
/// auto_start_admin_space` (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
/// `bool auto_start_admin_space;`), at offset 16 for 24 B, which is the layout a
/// program compiled with `Z_FEATURE_ADMIN_SPACE=1` writes.
///
/// Without `multi-thread` the three task fields do not exist, as they do not in pico's
/// single-threaded header (`#if Z_FEATURE_MULTI_THREAD == 1` around them): the struct is
/// the admin-space flag alone, or with no admin space pico's one-byte `__dummy` that keeps
/// it from being empty. One byte either way, where the multi-threaded struct is 16; a
/// default written as 16 bytes into a single-threaded program's struct overran it.
#[repr(C)]
pub struct z_open_options_t {
    #[cfg(feature = "multi-thread")]
    pub auto_start_read_task: bool,
    #[cfg(feature = "multi-thread")]
    pub auto_start_lease_task: bool,
    #[cfg(feature = "multi-thread")]
    pub executor_task_attributes: *mut crate::sync::z_task_attr_t,
    #[cfg(feature = "admin-space")]
    pub auto_start_admin_space: bool,
    #[cfg(not(any(feature = "multi-thread", feature = "admin-space")))]
    pub __dummy: u8,
}

/// pico `z_close_options_t` — a one-byte dummy, 1 B measured.
#[repr(C)]
pub struct z_close_options_t {
    pub __dummy: u8,
}

/// pico `zp_task_read_options_t`, 8 B measured.
#[cfg(feature = "multi-thread")]
#[repr(C)]
pub struct zp_task_read_options_t {
    pub task_attributes: *mut crate::sync::z_task_attr_t,
}

/// pico `zp_task_lease_options_t`, 8 B measured.
#[cfg(feature = "multi-thread")]
#[repr(C)]
pub struct zp_task_lease_options_t {
    pub task_attributes: *mut crate::sync::z_task_attr_t,
}

// The LP64 header's numbers (the crate root says how a 32-bit image is pinned).
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(
        core::mem::size_of::<z_subscriber_options_t>()
            == if cfg!(feature = "locality-options-sub") {
                4
            } else {
                1
            }
    );
    assert!(
        core::mem::size_of::<z_open_options_t>()
            == match (
                cfg!(feature = "multi-thread"),
                cfg!(feature = "admin-space")
            ) {
                (true, true) => 24,
                (true, false) => 16,
                (false, _) => 1,
            }
    );
    assert!(core::mem::size_of::<z_close_options_t>() == 1);
};

#[cfg(all(feature = "multi-thread", target_pointer_width = "64"))]
const _: () = {
    assert!(core::mem::size_of::<zp_task_read_options_t>() == 8);
    assert!(core::mem::size_of::<zp_task_lease_options_t>() == 8);
};

// The flag follows the two task flags and the attributes pointer, which the flags' padding
// aligns: two words in on any host (16 B on a 64-bit one).
#[cfg(feature = "admin-space")]
const _: () = assert!(
    core::mem::offset_of!(z_open_options_t, auto_start_admin_space)
        == if cfg!(feature = "multi-thread") {
            core::mem::size_of::<[*mut c_void; 2]>()
        } else {
            0
        }
);

/// The defaults [`z_subscriber_options_default`] writes: with `locality-options-sub` an
/// `allowed_origin` of `z_locality_default()`, `Z_LOCALITY_ANY`.
const SUBSCRIBER_DEFAULTS: Defaults = defaults!(
    z_subscriber_options_t,
    &[
        #[cfg(feature = "locality-options-sub")]
        crate::option_defaults::preset!(z_subscriber_options_t, allowed_origin: crate::locality::z_locality_t = crate::locality::Z_LOCALITY_ANY),
    ]
);

/// Fill default subscriber options (pico `z_subscriber_options_default`).
///
/// # Safety
/// `options` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_options_default(options: *mut z_subscriber_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), SUBSCRIBER_DEFAULTS) };
}

/// The defaults [`z_open_options_default`] writes: with `multi-thread` the read task started and
/// the lease task not, no task attributes, and no admin space.
const OPEN_DEFAULTS: Defaults = defaults!(
    z_open_options_t,
    &[
        #[cfg(feature = "multi-thread")]
        crate::option_defaults::preset!(z_open_options_t, auto_start_read_task: bool = true),
    ]
);

/// Fill default open options (pico `z_open_options_default`): the read task
/// starts and the lease task does not (`vendor/zenoh-pico/src/api/api.c` @
/// `options->auto_start_lease_task = false;`). The lease flag was written TRUE
/// here, which nothing observed while `z_open` ignored the options and a
/// byte-for-byte comparison with the real library found.
///
/// # Safety
/// `options` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_open_options_default(options: *mut z_open_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), OPEN_DEFAULTS) };
}

/// The defaults [`z_close_options_default`] writes.
const CLOSE_DEFAULTS: Defaults = defaults!(z_close_options_t);

/// Fill default close options (pico `z_close_options_default`).
///
/// # Safety
/// `options` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_close_options_default(options: *mut z_close_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), CLOSE_DEFAULTS) };
}

/// The defaults [`zp_task_read_options_default`] writes: no task attributes.
#[cfg(feature = "multi-thread")]
const TASK_READ_DEFAULTS: Defaults = defaults!(zp_task_read_options_t);

/// Fill default read-task options (pico `zp_task_read_options_default`).
///
/// # Safety
/// `options` must be null or valid and writable.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_task_read_options_default(options: *mut zp_task_read_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), TASK_READ_DEFAULTS) };
}

/// The defaults [`zp_task_lease_options_default`] writes: no task attributes.
#[cfg(feature = "multi-thread")]
const TASK_LEASE_DEFAULTS: Defaults = defaults!(zp_task_lease_options_t);

/// Fill default lease-task options (pico `zp_task_lease_options_default`).
///
/// # Safety
/// `options` must be null or valid and writable.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_task_lease_options_default(options: *mut zp_task_lease_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), TASK_LEASE_DEFAULTS) };
}

#[cfg(test)]
mod option_default_tests {
    use super::*;
    use crate::option_defaults::defaulted;
    use crate::option_fields::zeroed_with;

    /// Each session door's default is written by its own row through the one writer, as pico's
    /// defaults by name: the origin a subscriber hears from, the read task started and the lease
    /// task not, and every other field zero. Turned red by a default door that writes its struct
    /// itself or by another door's row, or a default laid at another field's offset.
    #[test]
    fn each_session_default_is_written_by_its_row() {
        let zero = |bytes: std::vec::Vec<u8>| bytes.iter().all(|byte| *byte == 0);
        // SAFETY: each door fills a struct of its own type; each expected value is a zeroed
        // struct given pico's defaults by name.
        unsafe {
            #[allow(unused_variables)]
            let want = zeroed_with(|want: &mut z_subscriber_options_t| {
                #[cfg(feature = "locality-options-sub")]
                {
                    want.allowed_origin = crate::locality::Z_LOCALITY_ANY;
                }
            });
            let subscriber = defaulted(SUBSCRIBER_DEFAULTS, |at| {
                z_subscriber_options_default(at.cast());
            });
            assert_eq!(subscriber, want, "a subscriber hears from anywhere");

            #[allow(unused_variables)]
            let want = zeroed_with(|want: &mut z_open_options_t| {
                #[cfg(feature = "multi-thread")]
                {
                    want.auto_start_read_task = true;
                }
            });
            let open = defaulted(OPEN_DEFAULTS, |at| z_open_options_default(at.cast()));
            assert_eq!(open, want, "the read task started, the lease task not");

            assert!(zero(defaulted(CLOSE_DEFAULTS, |at| {
                z_close_options_default(at.cast());
            })));
            #[cfg(not(feature = "multi-thread"))]
            {
                assert!(zero(defaulted(READ_DEFAULTS, |at| {
                    zp_read_options_default(at.cast());
                })));
                assert!(zero(defaulted(SEND_KEEP_ALIVE_DEFAULTS, |at| {
                    zp_send_keep_alive_options_default(at.cast());
                })));
                assert!(zero(defaulted(SEND_JOIN_DEFAULTS, |at| {
                    zp_send_join_options_default(at.cast());
                })));
            }
            #[cfg(feature = "multi-thread")]
            {
                assert!(zero(defaulted(TASK_READ_DEFAULTS, |at| {
                    zp_task_read_options_default(at.cast());
                })));
                assert!(zero(defaulted(TASK_LEASE_DEFAULTS, |at| {
                    zp_task_lease_options_default(at.cast());
                })));
            }
        }
    }
}

/// Whether the session's READ task is running (pico `zp_read_task_is_running`):
/// whether its executor is started, which `auto_start_read_task` and
/// `zp_start_read_task` / `zp_stop_read_task` decide, and which a closed session
/// is not.
///
/// pico answers the lease task's question from the same flag
/// (`vendor/zenoh-pico/src/api/api.c` @ `bool zp_lease_task_is_running(`), so
/// [`zp_lease_task_is_running`] is this function: its executor runs both.
///
/// # Safety
/// `zs` must be null or a live loaned session.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_read_task_is_running(zs: *const z_loaned_session_t) -> bool {
    session_handle(zs).is_some_and(|handle| handle.drive.read_task_is_running())
}

/// Whether the session's LEASE task is running (pico
/// `zp_lease_task_is_running`). See [`zp_read_task_is_running`]; the session's own lease task where
/// its `lease-beside-read` policy is on.
///
/// # Safety
/// `zs` must be null or a live loaned session.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zp_lease_task_is_running(zs: *const z_loaned_session_t) -> bool {
    #[cfg(feature = "lease-beside-read")]
    if let Some(runs) = session_handle(zs).and_then(|handle| handle.drive.own_lease_task_runs()) {
        return runs;
    }
    zp_read_task_is_running(zs)
}

/// pico's default priority (pico `z_priority_default`) — `Z_PRIORITY_DATA`.
#[no_mangle]
pub extern "C" fn z_priority_default() -> crate::qos::z_priority_t {
    crate::qos::Z_PRIORITY_DEFAULT
}

/// pico's default reliability (pico `z_reliability_default`) —
/// `Z_RELIABILITY_RELIABLE`, which is 0 on this ABI and 1 in wz's own enum.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub extern "C" fn z_reliability_default() -> crate::pubsub::z_reliability_t {
    crate::pubsub::Z_RELIABILITY_RELIABLE
}

#[cfg(test)]
mod build_numbers {
    use super::*;
    use wz_session_core::caps;
    use wz_session_core::limit_binding::{OutsideLimitDomain, Quota};

    /// A value other than `build`, inside the range every limit of these tests declares.
    fn another(build: usize) -> usize {
        if build > 1 {
            build - 1
        } else {
            build + 1
        }
    }

    /// `check` run on the build's snapshot with one limit stated through `select`. A build that
    /// keeps the build's value alone refuses the statement itself and leaves the snapshot as it
    /// was, and that refusal is what such a build is checked for.
    fn stated(
        select: impl FnOnce(&mut SessionLimits) -> Result<(), OutsideLimitDomain>,
        check: impl FnOnce(SessionLimits),
    ) {
        let mut limits = SessionLimits::defaults();
        match select(&mut limits) {
            Ok(()) => check(limits),
            Err(refused) => {
                assert!(
                    refused.domain.is_singleton(),
                    "{} refused {}",
                    refused.limit,
                    refused.value
                );
                assert_eq!(limits, SessionLimits::defaults());
            }
        }
    }

    /// `PICO_UNICAST_BATCH_BYTES` with nothing stated: an open advertises zenoh-pico's CMake
    /// default, 2048, in its InitSyn, or the build's bound where that is less, whatever bound the
    /// build holds its links' buffers for. Turned red by a session that opens at the bound (a host
    /// build's 65535), which advertises what zenoh-pico's own default build does not.
    #[test]
    fn pico_unicast_batch_bytes_with_nothing_stated_opens_at_picos_cmake_default() {
        assert_eq!(
            usize::from(pico_unicast_batch(&SessionLimits::defaults())),
            wz_session_core::limit_binding::opening_value(2048, caps::PICO_UNICAST_BATCH_BYTES)
        );
    }

    /// `PICO_UNICAST_BATCH_BYTES` stated at the build's bound: an open advertises the bound, so a
    /// build that holds more than zenoh-pico's default for a session that states it gives that
    /// session all of it. Turned red by a ceiling of what a session opens with, which refuses the
    /// bound in a build whose bound is past the opening.
    #[test]
    fn pico_unicast_batch_bytes_stated_at_the_builds_bound_is_advertised() {
        let bound = caps::PICO_UNICAST_BATCH_BYTES;
        stated(
            |limits| limits.select_pico_unicast_batch_bytes(bound),
            |limits| {
                assert_eq!(usize::from(pico_unicast_batch(&limits)), bound);
            },
        );
    }

    /// `PICO_UNICAST_BATCH_BYTES` stated: the batch size an open advertises is the stated one.
    #[test]
    fn pico_unicast_batch_bytes_stated_is_the_batch_an_open_advertises() {
        let value = another(caps::PICO_UNICAST_BATCH_BYTES);
        stated(
            |limits| limits.select_pico_unicast_batch_bytes(value),
            |limits| {
                assert_eq!(usize::from(pico_unicast_batch(&limits)), value);
            },
        );
    }

    /// `PICO_MULTICAST_BATCH_BYTES` with nothing stated: a group's Join states zenoh-pico's CMake
    /// default, 2048, or the build's capacity where that is less, so a session joins a group of
    /// zenoh-pico built with its CMake defaults whatever capacity the build has. Turned red by a
    /// session that opens at the capacity (a host profile's 8192), whose Join such a group refuses.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn pico_multicast_batch_bytes_with_nothing_stated_opens_at_picos_cmake_default() {
        let profile = pico_group(SnResolution::Bits32, &SessionLimits::defaults());
        assert_eq!(
            usize::from(profile.batch_size),
            wz_session_core::limit_binding::opening_value(2048, caps::PICO_MULTICAST_BATCH_BYTES)
        );
    }

    /// The shape a group's session is laid out by holds the session's group batch, which sizes
    /// the buffer its group's datagrams are read into (`wz_capi_coop::arena`, the least of it and
    /// the session's value), and not the build's capacity: zenoh-pico's CMake default with nothing
    /// stated, the capacity once the config states it. Turned red by a group shape sized by the
    /// capacity (`caps::PICO_MULTICAST_BATCH_BYTES`), which in a build whose capacity is past the
    /// opening (a host profile's 8192) lays a session out with a buffer its batch never fills.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn a_groups_receive_buffer_is_laid_out_at_the_sessions_batch() {
        let policy = opening_policy();
        let told = group_declarations(&policy);
        let Ok(opened) = group_shape(&SessionLimits::BUILD, told, &policy) else {
            panic!("a session that joins a group has a shape");
        };
        assert_eq!(
            opened.group_batch,
            wz_session_core::limit_binding::opening_value(2048, caps::PICO_MULTICAST_BATCH_BYTES)
        );
        stated(
            |limits| limits.select_pico_multicast_batch_bytes(caps::PICO_MULTICAST_BATCH_BYTES),
            |limits| {
                let Ok(raised) = group_shape(&limits, told, &policy) else {
                    panic!("a session that joins a group has a shape");
                };
                assert_eq!(raised.group_batch, caps::PICO_MULTICAST_BATCH_BYTES);
            },
        );
    }

    /// A group's session is laid out by what its policy tells the group: a build that opens by its
    /// regions alone and whose config may select `multicast-declarations` holds the shape of the
    /// group's member under each value the build allows, each once, and any other build the
    /// opening policy's alone. Turned red by a build whose session that selects the other value
    /// finds no region, or by one that holds rows for the members' keyexprs whatever the policy.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn the_build_holds_a_groups_shape_for_each_multicast_declarations_a_config_selects() {
        let (limits, policy) = (opening_limits(), opening_policy());
        let shapes = preset_shapes(&limits, &policy);
        let held = |told| {
            let shape =
                group_shape(&limits, told, &policy).map(|shape| as_built(RegionKind::Group, shape));
            shapes.iter().filter(|held| **held == shape).count()
        };
        let opening = group_declarations(&policy);
        // A build without the capability names no other value a group could be told by.
        assert_eq!(held(opening), 1, "the opening policy's");
        #[cfg(feature = "multicast-declarations")]
        {
            use wz_capi_port::group::GroupDeclarations;
            use wz_session_core::policy::MulticastDeclarations;
            use wz_session_core::policy_binding::PolicyValue;
            let other = match opening {
                GroupDeclarations::Mapped => GroupDeclarations::Entities,
                _ => GroupDeclarations::Mapped,
            };
            let selectable = cfg!(all(
                wz_preset_regions,
                not(wz_config_lays_out),
                feature = "config-policy"
            )) && <MulticastDeclarations as PolicyValue>::DOMAIN.len() > 1;
            assert_eq!(held(other), usize::from(selectable), "the other value's");
        }
    }

    /// `PICO_MULTICAST_BATCH_BYTES` stated: a group's Join states the stated batch size, and the
    /// unicast batch keeps the one a session opens at.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn pico_multicast_batch_bytes_stated_is_the_batch_the_join_states() {
        let value = another(caps::PICO_MULTICAST_BATCH_BYTES);
        stated(
            |limits| limits.select_pico_multicast_batch_bytes(value),
            |limits| {
                assert_eq!(
                    usize::from(pico_group(SnResolution::Bits32, &limits).batch_size),
                    value
                );
                assert_eq!(
                    usize::from(pico_unicast_batch(&limits)),
                    wz_session_core::limit_binding::opening_value(
                        2048,
                        caps::PICO_UNICAST_BATCH_BYTES
                    )
                );
            },
        );
    }

    /// With nothing stated a client whose link was lost dials again at once and then every
    /// second, as pico's lease task spawns its client reopen task on the loss
    /// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `f._fut_fn = _z_client_reopen_task_fn;`),
    /// which wakes up again after 1000 ms while the reopen fails, and a peer dials a lost node no
    /// more, as pico's lease task only takes an expired peer out of its list
    /// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `_zp_unicast_report_disconnected_peers(ztu, &dropped_peers);`). Turned red by
    /// `pico_reconnect` giving another wait, a wait before the first dial, or the mode unread.
    #[test]
    fn a_client_redials_at_once_then_every_second_and_a_peer_not_with_nothing_stated() {
        let (policy, limits) = (SessionPolicy::defaults(), SessionLimits::defaults());
        let (wait, pace) =
            pico_reconnect(&policy, &limits, WhatAmI::Client).expect("a client dials again");
        assert_eq!(
            (wait.get(), pace),
            (1000, wz_capi_coop::Reconnect::AT_ONCE),
            "at once, then every second; a Close a loss like any other; the open's timeout"
        );
        assert_eq!(limits.reconnect_attempt_timeout_ms(), 0);
        assert_eq!(pico_reconnect(&policy, &limits, WhatAmI::Peer), None);
    }

    /// Under after-peer-lease a session waits the lease this ABI states before its first dial
    /// after a loss, a stated lease included. Turned red by `pico_reconnect` waiting another
    /// lease than the one an open advertises.
    #[cfg(feature = "reconnect-pace")]
    #[test]
    fn after_peer_lease_waits_the_lease_this_abi_states() {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_reconnect(wz_session_core::policy::Reconnect::AfterPeerLease)
            .expect("a test build's domain holds after-peer-lease");
        let value = another(caps::PICO_LEASE_MS);
        stated(
            |limits| limits.select_pico_lease_ms(value),
            |limits| {
                let (wait, pace) =
                    pico_reconnect(&policy, &limits, WhatAmI::Peer).expect("any mode dials again");
                assert_eq!((wait.get(), pace.first_ms), (1000, value as u64));
            },
        );
    }

    /// `PICO_LEASE_MS` with nothing stated: an open advertises the build's lease, and so does a
    /// group's Join.
    #[test]
    fn pico_lease_ms_with_nothing_stated_holds_the_builds_value() {
        let limits = SessionLimits::defaults();
        assert_eq!(pico_lease_ms(&limits), caps::PICO_LEASE_MS as u64);
        #[cfg(feature = "multicast-transport")]
        assert_eq!(
            pico_group(SnResolution::Bits32, &limits).lease_ms,
            caps::PICO_LEASE_MS as u64
        );
    }

    /// `PICO_LEASE_MS` stated: the lease an open advertises, and a group's Join states, is the
    /// stated one.
    #[test]
    fn pico_lease_ms_stated_is_the_lease_an_open_advertises() {
        let value = another(caps::PICO_LEASE_MS);
        stated(
            |limits| limits.select_pico_lease_ms(value),
            |limits| {
                assert_eq!(pico_lease_ms(&limits), value as u64);
                #[cfg(feature = "multicast-transport")]
                assert_eq!(
                    pico_group(SnResolution::Bits32, &limits).lease_ms,
                    value as u64
                );
            },
        );
    }

    /// `PICO_SOCKET_TIMEOUT_MS` with nothing stated: a read step of the cooperative engine waits
    /// the build's time on its links.
    #[test]
    fn pico_socket_timeout_ms_with_nothing_stated_holds_the_builds_value() {
        assert_eq!(
            pico_socket_timeout(&SessionLimits::defaults()) as usize,
            caps::PICO_SOCKET_TIMEOUT_MS
        );
    }

    /// `PICO_SOCKET_TIMEOUT_MS` stated: a read step of the cooperative engine waits the stated
    /// time.
    #[test]
    fn pico_socket_timeout_ms_stated_is_the_wait_of_a_read_step() {
        let value = another(caps::PICO_SOCKET_TIMEOUT_MS);
        stated(
            |limits| limits.select_pico_socket_timeout_ms(value),
            |limits| {
                assert_eq!(pico_socket_timeout(&limits) as usize, value);
            },
        );
    }

    /// `PICO_CONNECT_TIMEOUT_MS` with nothing stated: each open of an endpoint, its handshake
    /// within it, is bounded by the build's time.
    #[test]
    fn pico_connect_timeout_ms_with_nothing_stated_holds_the_builds_value() {
        let limits = SessionLimits::defaults();
        let build = caps::PICO_CONNECT_TIMEOUT_MS as u64;
        assert_eq!(pico_open_timeout_ms(&limits), build);
    }

    /// `PICO_CONNECT_TIMEOUT_MS` stated: each open of an endpoint, and its handshake, is bounded
    /// by the stated time.
    #[test]
    fn pico_connect_timeout_ms_stated_is_the_bound_of_an_open() {
        let value = another(caps::PICO_CONNECT_TIMEOUT_MS);
        stated(
            |limits| limits.select_pico_connect_timeout_ms(value),
            |limits| {
                assert_eq!(pico_open_timeout_ms(&limits), value as u64);
            },
        );
    }

    /// `PICO_ACCEPT_TIMEOUT_MS` with nothing stated: a listening session gives an inbound link the
    /// build's time to complete its handshake.
    #[test]
    fn pico_accept_timeout_ms_with_nothing_stated_holds_the_builds_value() {
        let limits = SessionLimits::defaults();
        let build = caps::PICO_ACCEPT_TIMEOUT_MS as u64;
        assert_eq!(
            pico_session_timeouts(&limits).accepting_inactivity_ms,
            build
        );
    }

    /// `PICO_ACCEPT_TIMEOUT_MS` stated: a listening session gives an inbound link the stated time,
    /// and the count of pending accepts stays upstream's.
    #[test]
    fn pico_accept_timeout_ms_stated_is_the_time_an_inbound_link_is_given() {
        let value = another(caps::PICO_ACCEPT_TIMEOUT_MS);
        stated(
            |limits| limits.select_pico_accept_timeout_ms(value),
            |limits| {
                assert_eq!(
                    pico_session_timeouts(&limits).accepting_inactivity_ms,
                    value as u64
                );
            },
        );
    }

    /// `PICO_KEEPALIVES_PER_LEASE` with nothing stated: the keepalive divides the adopted lease
    /// by the build's factor.
    #[test]
    fn pico_keepalives_per_lease_with_nothing_stated_holds_the_builds_value() {
        let keep_alive = pico_keep_alive(&SessionLimits::defaults());
        assert_eq!(
            keep_alive.per_lease as usize,
            caps::PICO_KEEPALIVES_PER_LEASE
        );
    }

    /// `PICO_KEEPALIVES_PER_LEASE` stated: the keepalive divides the adopted lease by the stated
    /// factor.
    #[test]
    fn pico_keepalives_per_lease_stated_is_the_factor_the_keepalive_divides_by() {
        let value = another(caps::PICO_KEEPALIVES_PER_LEASE);
        stated(
            |limits| limits.select_pico_keepalives_per_lease(value),
            |limits| {
                assert_eq!(
                    pico_keep_alive(&limits).interval_ms(6_000),
                    6_000 / value as u64
                );
            },
        );
    }

    /// `PICO_FRAG_MAX_BYTES` with nothing stated: an open's links rejoin a chain up to the build's
    /// size, as they did while they read the build's constant.
    #[test]
    fn pico_frag_max_bytes_with_nothing_stated_admits_what_the_build_admitted() {
        assert_eq!(
            pico_link_rx(&SessionPolicy::defaults(), &SessionLimits::defaults()).max_message_size,
            caps::PICO_FRAG_MAX_BYTES
        );
    }

    /// `PICO_FRAG_MAX_BYTES` stated as two: an open's links rejoin a chain of two bytes and end
    /// one of three, which the session's reassembly holds to the bound it is handed; the rest of
    /// what the links are told is unchanged.
    #[test]
    fn pico_frag_max_bytes_stated_as_two_refuses_the_next() {
        stated(
            |limits| limits.select_pico_frag_max_bytes(Quota::at_most(2)),
            |limits| {
                let policy = SessionPolicy::defaults();
                let link_rx = pico_link_rx(&policy, &limits);
                assert_eq!(link_rx.max_message_size, 2);
                assert_eq!(
                    LinkRxConf {
                        max_message_size: caps::PICO_FRAG_MAX_BYTES,
                        ..link_rx
                    },
                    pico_link_rx(&policy, &SessionLimits::defaults())
                );
            },
        );
    }

    /// An open's links read the handshake's region extensions only under the session's
    /// `handshake-regions` policy, off by default as zenoh-pico's transport has none, and the
    /// policy moves nothing else they are told. Turned red by `pico_link_rx` reading anything but
    /// the policy for them, the build or zenoh's default among them.
    #[test]
    fn an_opens_links_read_the_regions_only_under_the_policy() {
        use wz_session_core::policy::HandshakeRegions;
        let limits = SessionLimits::defaults();
        let defaults = SessionPolicy::defaults();
        assert_eq!(
            pico_link_rx(&defaults, &limits).handshake_regions,
            defaults.handshake_regions()
        );
        for (value, reads) in [(HandshakeRegions::On, true), (HandshakeRegions::Off, false)] {
            let mut policy = SessionPolicy::defaults();
            // A build without the capability has `on` outside its domain; one that carries it
            // admits both, so a refusal there is a defect and not a value passed over.
            let selected = policy.select_handshake_regions(value);
            if !cfg!(feature = "handshake-regions") && selected.is_err() {
                continue;
            }
            selected.expect("a build carrying handshake-regions admits each value");
            let link_rx = pico_link_rx(&policy, &limits);
            assert_eq!(link_rx.handshake_regions, reads, "under {value:?}");
            assert_eq!(
                LinkRxConf {
                    handshake_regions: defaults.handshake_regions(),
                    ..link_rx
                },
                pico_link_rx(&defaults, &limits),
                "the policy moves the regions alone"
            );
        }
    }

    /// An open's links judge their peers' extension chains by the rules zenoh-pico's reader does not
    /// have only under the session's `ext-body-rules` policy, off by default, and the policy moves
    /// nothing else they are told. Turned red by `pico_link_rx` stating the build's rules
    /// (`ChainRules::BUILD`) or zenoh's default.
    #[test]
    fn an_opens_links_judge_chains_by_the_rules_the_policy_states() {
        use wz_session_core::ext_admit::ChainRules;
        use wz_session_core::policy::ExtBodyRules;
        let limits = SessionLimits::defaults();
        let defaults = SessionPolicy::defaults();
        assert_eq!(
            pico_link_rx(&defaults, &limits).chain_rules,
            ChainRules::under(&defaults)
        );
        for value in [ExtBodyRules::On, ExtBodyRules::Off] {
            let mut policy = SessionPolicy::defaults();
            // A build without the capability has `on` outside its domain; one that carries it
            // admits both, so a refusal there is a defect and not a value passed over.
            let selected = policy.select_ext_body_rules(value);
            if !cfg!(feature = "ext-body-rules") && selected.is_err() {
                continue;
            }
            selected.expect("a build carrying ext-body-rules admits each value");
            let link_rx = pico_link_rx(&policy, &limits);
            // Whether the session core this library links has the rules to turn on.
            let has_rules = ChainRules::BUILD.adds_body_rules();
            assert_eq!(
                !link_rx.chain_rules.adds_body_rules(),
                !(value == ExtBodyRules::On && has_rules),
                "under {value:?}"
            );
            assert_eq!(
                LinkRxConf {
                    chain_rules: ChainRules::under(&defaults),
                    ..link_rx
                },
                pico_link_rx(&defaults, &limits),
                "the policy moves the rules alone"
            );
        }
    }

    /// What an open is given of its links follows the snapshot it is handed and not the build:
    /// the width its handshake advertises and the policies its transmit queue carries. A session
    /// that states nothing tells the peer of each link its end, and one that states
    /// `close-tells-peers` off, where the build admits it, tells none, as zenoh-pico's close.
    /// Turned red by a queue that reads the build and not the snapshot (`pico_link_policy`).
    #[test]
    fn the_links_of_an_open_follow_the_snapshot_it_is_handed() {
        assert!(
            pico_link_policy(&SessionPolicy::defaults(), &SessionLimits::defaults())
                .0
                .tells_its_end,
            "a close is told unless the session states otherwise"
        );
        let mut silent = SessionPolicy::defaults();
        let admitted = silent
            .select_close_tells_peers(wz_session_core::policy::CloseTellsPeers::Off)
            .is_ok();
        assert_eq!(
            pico_link_policy(&silent, &SessionLimits::defaults())
                .0
                .tells_its_end,
            !admitted,
            "a snapshot that turns the policy off tells no peer"
        );
        let build = SessionPolicy::defaults();
        let other = if build.sn_resolution() == SnResolution::Bits16 {
            SnResolution::Bits8
        } else {
            SnResolution::Bits16
        };
        let mut handed = SessionPolicy::defaults();
        if handed.select_sn_resolution(other).is_err() {
            // The build allows one width: there is no other snapshot to hand.
            return;
        }
        let limits = SessionLimits::defaults();
        let (queue, width) = pico_link_policy(&handed, &limits);
        assert_eq!(width, other);
        assert_eq!(queue, TxQueueConf::pico_of_snapshot(&handed, &limits));
        // Control: the open that resolves its own snapshot is given the build's width.
        let config = ConfigState::default();
        let resolved = resolve_policy(&config.policies).unwrap();
        assert_eq!(
            pico_link_policy(&resolved.policy, &resolved.limits.session).1,
            build.sn_resolution()
        );
    }

    /// A wait the document states takes the place of the queue's own, zero among them, and one it
    /// does not state leaves it, or, before a drop, is this library's. Turned red by an open that keeps pico's waits whatever is stated.
    #[test]
    fn the_queue_waits_as_the_document_states() {
        let limits = SessionLimits::defaults();
        let (queue, _) = pico_link_policy(&SessionPolicy::defaults(), &limits);
        let over = |before_drop_us, before_close_us| {
            StatedWaits {
                before_drop_us,
                before_close_us,
                ..StatedWaits::default()
            }
            .over(queue, &limits, None)
        };
        let unstated = TxQueueConf {
            wait_before_drop_us: wz_session_core::caps::WAIT_BEFORE_DROP_US as u64,
            ..queue
        };
        assert_eq!(over(None, None), unstated);
        assert_eq!(
            over(Some(500_000), None),
            TxQueueConf {
                wait_before_drop_us: 500_000,
                ..queue
            }
        );
        assert_eq!(
            over(Some(0), Some(700_000)),
            TxQueueConf {
                wait_before_drop_us: 0,
                wait_before_close_us: 700_000,
                ..queue
            }
        );
        let fragments = StatedWaits {
            drop_fragments_us: Some(70_000),
            ..StatedWaits::default()
        };
        assert_eq!(
            fragments.over(queue, &limits, None),
            TxQueueConf {
                max_wait_before_drop_fragments_us: 70_000,
                ..unstated
            }
        );
    }

    /// A `wait_before_close` the document states is before the window the build has, longer or
    /// shorter, and beside one the session states; one it does not state leaves either window. Turned
    /// red by a window of the build that ends a longer wait the document states, or by a window the
    /// session states that is let go.
    #[test]
    fn a_documents_wait_is_before_the_builds_window() {
        let (queue, _) = pico_link_policy(&SessionPolicy::defaults(), &SessionLimits::defaults());
        const BUILD_US: u64 = 400_000;
        const SESSION_US: u64 = 300_000;
        let bounds = |window_us, before_close_us| {
            let session_us = (window_us != BUILD_US).then_some(window_us);
            let stated = StatedWaits {
                before_close_us,
                ..StatedWaits::default()
            };
            let queue = TxQueueConf {
                no_progress_us: Some(window_us),
                ..queue
            };
            let queue = stated.over(queue, &SessionLimits::defaults(), session_us);
            (queue.wait_before_close_us, queue.no_progress_us)
        };
        let unstated_us = queue.wait_before_close_us;
        assert_eq!(bounds(BUILD_US, None), (unstated_us, Some(BUILD_US)));
        assert_eq!(bounds(SESSION_US, None), (unstated_us, Some(SESSION_US)));
        for wait_us in [200_000, 500_000] {
            assert_eq!(bounds(BUILD_US, Some(wait_us)), (wait_us, None));
            assert_eq!(
                bounds(SESSION_US, Some(wait_us)),
                (wait_us, Some(SESSION_US))
            );
        }
    }

    /// The window a session states is that of its limits where its policy is on, unless both are the
    /// build's. Turned red by the build's own window taken for one the session states, which would end
    /// a longer wait of the document.
    #[test]
    fn the_window_a_session_states_is_not_its_builds() {
        use wz_session_core::policy::TxNoProgressDeadline;
        let (policy, limits) = (opening_policy(), opening_limits());
        assert_eq!(stated_window_us(&policy, &limits), None);
        let mut on = policy;
        let mut stated = limits;
        if on
            .select_tx_no_progress_deadline(TxNoProgressDeadline::On)
            .is_err()
            || stated.select_tx_no_progress_window_us(300_000).is_err()
        {
            return;
        }
        assert_eq!(stated_window_us(&on, &stated), Some(300_000));
    }

    /// Pico's group Join states the width the `sn-resolution` policy states, each value its own
    /// code, and nothing else of pico's Join moves with it: pico refuses a member whose Join
    /// states another batch size or width than its own.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn the_join_states_the_width_the_sn_resolution_policy_states() {
        use wz_session_core::policy::SnResolution;
        let limits = SessionLimits::defaults();
        let default = pico_group(SnResolution::Bits32, &limits);
        for (width, code) in [
            (SnResolution::Bits32, 0x02),
            (SnResolution::Bits8, 0x00),
            (SnResolution::Bits16, 0x01),
            (SnResolution::Bits64, 0x03),
        ] {
            let profile = pico_group(width, &limits);
            assert_eq!(profile.seq_num_res.wire_code(), code, "{}", width.id());
            assert_eq!(profile.req_id_res, default.req_id_res);
            assert_eq!(profile.batch_size, default.batch_size);
            assert_eq!(profile.lease_ms, default.lease_ms);
        }
    }

    /// Pico states no cap on a group's members, and neither does its preset, whatever the width:
    /// the face it joins then holds the rows of its table and no more, which is where the preset
    /// departs from pico by decision (`docs/upstream-parity.md` section 7).
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn the_pico_group_states_no_member_cap() {
        use wz_session_core::policy::SnResolution;
        let limits = SessionLimits::defaults();
        assert_eq!(
            pico_group(SessionPolicy::defaults().sn_resolution(), &limits).max_sessions,
            None
        );
        for width in [SnResolution::Bits8, SnResolution::Bits64] {
            assert_eq!(
                pico_group(width, &limits).max_sessions,
                None,
                "{}",
                width.id()
            );
        }
    }

    /// A session tells a group it joins its entities alone while its `multicast-declarations`
    /// policy is off, zenoh-pico's default, and its keyexprs and write filters as well once a
    /// build carrying the capability turns the policy on; a build without it refuses on. Turned
    /// red by a join that reads the build rather than the policy (`group_declarations`).
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn a_group_is_told_the_sessions_keyexprs_only_under_its_policy() {
        use wz_capi_port::group::GroupDeclarations;
        use wz_session_core::policy::MulticastDeclarations;
        let mut policy = SessionPolicy::defaults();
        policy
            .select_multicast_declarations(MulticastDeclarations::Off)
            .expect("every build admits multicast-declarations off");
        assert_eq!(
            group_declarations(&policy),
            GroupDeclarations::Entities,
            "off, as zenoh-pico's default build"
        );
        #[cfg(feature = "multicast-declarations")]
        {
            policy
                .select_multicast_declarations(MulticastDeclarations::On)
                .expect("a build carrying multicast-declarations admits it on");
            assert_eq!(group_declarations(&policy), GroupDeclarations::Mapped);
        }
        #[cfg(not(feature = "multicast-declarations"))]
        assert!(
            policy
                .select_multicast_declarations(MulticastDeclarations::On)
                .is_err(),
            "a build without the capability refuses it on"
        );
    }
}

#[cfg(all(test, feature = "multi-thread"))]
mod read_task_start_codes {
    use super::*;

    /// Each answer of a start of the read task by zenoh-pico's own numbers: a start made from the
    /// task's own thread `_Z_ERR_INVALID`, a system that gave no thread
    /// `_Z_ERR_SYSTEM_TASK_FAILED`
    /// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_SYSTEM_TASK_FAILED = -79,`),
    /// as `z_task_init` answers it, and a heap with no room for the thread's record its out of
    /// memory. Turned red by a refusal answered as another.
    #[test]
    fn each_answer_of_a_start_is_picos_code() {
        assert_eq!(read_task_start_code(Ok(())), Z_OK);
        assert_eq!(
            read_task_start_code(Err(ReadTaskStartRefused::CalledFromReadTask)),
            Z_EINVAL
        );
        assert_eq!(
            read_task_start_code(Err(ReadTaskStartRefused::NoThread)),
            -79
        );
        assert_eq!(read_task_start_code(Err(ReadTaskStartRefused::Closed)), -73);
        assert_eq!(read_task_start_code(Err(ReadTaskStartRefused::NoRoom)), -78);
        #[cfg(feature = "task-deadlines")]
        assert_eq!(
            read_task_start_code(Err(ReadTaskStartRefused::TimedOut)),
            crate::result::Z_ETIMEDOUT
        );
        #[cfg(feature = "task-deadlines")]
        assert_eq!(
            read_task_start_code(Err(ReadTaskStartRefused::Stopping)),
            crate::result::ZEXT_ERR_READ_TASK_RUNS
        );
    }

    /// A start that got no thread says so to a program that asks the cause of its last call. Turned
    /// red by a start whose cause is not said beside its code.
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_start_that_got_no_thread_says_so() {
        let code =
            crate::ffi::guarded(|| read_task_start_code(Err(ReadTaskStartRefused::NoThread)));
        let told = crate::call_cause::last();
        assert_eq!((code, told.result), (-79, -79));
        assert_eq!(
            told.why.kind,
            wz_session_core::link::LinkCauseKind::NoThread
        );
    }

    /// Each answer of a stop of the read task: from a callback `_Z_ERR_INVALID`, as zenoh-pico's,
    /// and with `task-deadlines` past the deadline the program stated `Z_ETIMEDOUT`. Turned red by
    /// a stop given up answered as one from a callback.
    #[test]
    fn each_answer_of_a_stop_is_its_code() {
        use wz_capi_port::ReadTaskStopRefused;
        assert_eq!(read_task_stop_code(Ok(())), Z_OK);
        assert_eq!(
            read_task_stop_code(Err(ReadTaskStopRefused::CalledFromReadTask)),
            Z_EINVAL
        );
        #[cfg(feature = "task-deadlines")]
        assert_eq!(
            read_task_stop_code(Err(ReadTaskStopRefused::TimedOut)),
            crate::result::Z_ETIMEDOUT
        );
    }
}

/// A session that listens on a port of the loopback the system picks, opened from a config as a
/// program opens one: it opens with no peer, so a test of the cooperative engine needs no other
/// node. Its owner lets go of it with `z_session_drop`.
#[cfg(all(test, feature = "peer"))]
#[cfg(feature = "link-tcp")]
pub(crate) fn listening_on_loopback() -> z_owned_session_t {
    listening_on_loopback_with(|_| {})
}

/// [`listening_on_loopback`] with no read task: no thread but its caller's ever holds the session, so
/// a call that asks whether it is held is answered as the test decides and not as threads meet.
#[cfg(all(test, feature = "peer"))]
#[cfg(feature = "link-tcp")]
pub(crate) fn listening_unread_on_loopback() -> z_owned_session_t {
    let mut options = core::mem::MaybeUninit::<z_open_options_t>::uninit();
    // SAFETY: the defaults are written whole into this frame's block, which the open reads.
    let session = unsafe {
        z_open_options_default(options.as_mut_ptr());
        // The single-threaded arm's options have no read task to leave off.
        #[cfg(feature = "multi-thread")]
        {
            (*options.as_mut_ptr()).auto_start_read_task = false;
        }
        listening_opened(|_| {}, options.as_ptr())
    };
    #[cfg(feature = "multi-thread")]
    // SAFETY: the session is live and owned by this frame.
    assert!(!unsafe { zp_read_task_is_running(z_session_loan(&session)) });
    session
}

/// What `open` answers for a listen locator on a loopback port of the host's choosing, which the
/// kernel keeps for the test until the open is answered (`wz_host_test_support::kept_port`), so no
/// other process is there before it: the one way a test listens on such a port, which a session of
/// zenoh-pico's own `listen-port-zero` does not bind for a port of 0. A kernel that lets no second
/// socket bind a kept port is asked for one no bind of 0 is handed and no other test takes.
#[cfg(all(
    test,
    feature = "peer",
    any(feature = "link-tcp", feature = "device-requires")
))]
pub(crate) fn on_a_kept_port(open: impl FnOnce(&str) -> ZResult) -> ZResult {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let kept = wz_host_test_support::kept_port::KeptPort::take();
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let port = kept.port();
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let port = wz_host_test_support::free_port();
    open(&format!("tcp/127.0.0.1:{port}"))
}

/// [`listening_on_loopback`] from a config `amend` wrote to before the open, as a program states
/// what its session opens under, its limits among them.
#[cfg(all(test, feature = "peer"))]
#[cfg(feature = "link-tcp")]
pub(crate) fn listening_on_loopback_with(
    amend: impl FnOnce(*mut crate::abi::z_loaned_config_t),
) -> z_owned_session_t {
    // SAFETY: null options are zenoh-pico's defaults.
    unsafe { listening_opened(amend, core::ptr::null()) }
}

/// The open of [`listening_on_loopback_with`], by `options`.
///
/// # Safety
/// `options` is null or a live `z_open_options_t`.
#[cfg(all(test, feature = "peer"))]
#[cfg(feature = "link-tcp")]
unsafe fn listening_opened(
    amend: impl FnOnce(*mut crate::abi::z_loaned_config_t),
    options: *const z_open_options_t,
) -> z_owned_session_t {
    use crate::config::{z_config_default, z_config_loan_mut, z_config_move, zp_config_insert};
    let mut session = z_owned_session_t::null_value();
    let code = on_a_kept_port(|endpoint| {
        let endpoint = std::ffi::CString::new(endpoint).expect("a locator holds no NUL");
        // SAFETY: every pointer is to a live owned value of this frame, and the open consumes the
        // config.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    Z_CONFIG_LISTEN_KEY,
                    endpoint.as_ptr()
                ),
                Z_OK
            );
            amend(z_config_loan_mut(&mut config));
            z_open(&mut session, z_config_move(&mut config), options)
        }
    });
    assert_eq!(code, Z_OK);
    session
}

/// What `z_open` answers for the endpoints it refuses as it reads them, alone and among others.
#[cfg(all(test, feature = "link-tcp"))]
mod endpoint_refusal_order_tests {
    use super::*;
    use crate::config::{z_config_default, z_config_loan_mut, z_config_move, zp_config_insert};
    #[cfg(any(
        feature = "link-settings",
        all(unix, feature = "link-udp", feature = "config-policy")
    ))]
    use crate::result::Z_ERR_TRANSPORT_OPEN_FAILED;
    use crate::result::{
        Z_ERR_CONFIG_LOCATOR_INVALID, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        Z_ERR_SYSTEM_OUT_OF_MEMORY,
    };
    use wz_session_core::caps::MAX_LOCATOR_LEN;

    /// An endpoint of a link the build has.
    const TAKEN: &str = "tcp/127.0.0.1:7447";
    /// A scheme no build has a link for.
    const UNKNOWN: &str = "vsock/2:7447";

    /// A text a byte longer than a row that starts with `head`.
    fn past_a_row(head: &str) -> String {
        let mut text = String::from(head);
        text.extend(core::iter::repeat_n('7', MAX_LOCATOR_LEN + 1 - head.len()));
        text
    }

    /// What `z_open` answers a config that states `entries`, in their order; a session it opens is
    /// dropped.
    fn answered(entries: &[(u8, &str)]) -> ZResult {
        answered_by(entries, |_| {})
    }

    /// [`answered`], the config told more by `tell`.
    fn answered_by(
        entries: &[(u8, &str)],
        tell: impl FnOnce(*mut crate::abi::z_loaned_config_t),
    ) -> ZResult {
        let mut session = z_owned_session_t::null_value();
        // SAFETY: every pointer is to a live owned value of this frame, the open consumes the
        // config, and the session is dropped once, a null one being no session.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            for (key, value) in entries {
                let value = std::ffi::CString::new(*value).expect("a locator holds no NUL");
                assert_eq!(
                    zp_config_insert(z_config_loan_mut(&mut config), *key, value.as_ptr()),
                    Z_OK
                );
            }
            tell(z_config_loan_mut(&mut config));
            let code = z_open(&mut session, z_config_move(&mut config), core::ptr::null());
            z_session_drop(z_session_move(&mut session));
            code
        }
    }

    /// An endpoint of a link the build has that states a value its key does not take is refused as
    /// a link that does not open, whichever reader of the open meets the value, to dial and to
    /// listen on, and never as a scheme the build has no link for. The CONTROL is that code. Turned
    /// red by a refused value told as an address that names no link.
    #[cfg(all(feature = "link-settings", feature = "link-tcp"))]
    #[test]
    fn a_value_an_endpoints_key_does_not_take_opens_no_link() {
        assert_eq!(
            answered(&[(Z_CONFIG_CONNECT_KEY, UNKNOWN)]),
            crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            "CONTROL"
        );
        let mut apart = Vec::new();
        for tail in [
            "batch_size=0",
            "batch_size=70000",
            "batch_size=2k",
            "batching=on",
            "so_rcvbuf=x",
            "so_sndbuf=-1",
            #[cfg(feature = "link-times")]
            "wait_before_close_ms=0",
        ] {
            let endpoint = format!("{TAKEN}#{tail}");
            for entries in [
                &[(Z_CONFIG_CONNECT_KEY, endpoint.as_str())][..],
                #[cfg(feature = "peer")]
                &[
                    (Z_CONFIG_MODE_KEY, "peer"),
                    (Z_CONFIG_LISTEN_KEY, endpoint.as_str()),
                ],
            ] {
                let answer = answered(entries);
                if answer != Z_ERR_TRANSPORT_OPEN_FAILED {
                    apart.push(format!("{entries:?}: {answer}"));
                }
            }
        }
        assert!(apart.is_empty(), "{}", apart.join("\n"));
    }

    /// A name no interface may have is refused by the open whoever comes to use it: an open that
    /// leaves its links to the session's first step answers what one that opens them itself does, a
    /// client's as a peer's, for a dialled endpoint and for a group. No socket is opened out of such
    /// a name. Turned red by a name left to the dial or the join, which an open that returns before
    /// it does not hear.
    #[cfg(all(unix, feature = "link-udp", feature = "config-policy"))]
    #[test]
    fn an_interface_no_host_may_have_is_answered_alike_whoever_dials() {
        let long = "a".repeat(24);
        let mut apart = Vec::new();
        for name in [".", "..", "", "a/b", long.as_str()] {
            let dial = (
                Z_CONFIG_CONNECT_KEY,
                format!("udp/127.0.0.1:7447#iface={name}"),
            );
            #[cfg(feature = "multicast-transport")]
            let join = (
                Z_CONFIG_LISTEN_KEY,
                format!("udp/224.0.0.224:7447#iface={name}"),
            );
            for (role, (key, endpoint)) in [
                ("client", &dial),
                ("peer", &dial),
                #[cfg(feature = "multicast-transport")]
                ("peer", &join),
            ] {
                let entries = [(Z_CONFIG_MODE_KEY, role), (*key, endpoint.as_str())];
                let under = |value: &core::ffi::CStr| {
                    answered_by(&entries, |config| {
                        // SAFETY: the config the open is about to consume, loaned, and C strings.
                        let told = unsafe {
                            crate::config_policy::zext_config_set_policy(
                                config,
                                c"link-activation".as_ptr(),
                                value.as_ptr(),
                            )
                        };
                        assert_eq!(told, Z_OK, "a test build's domain holds {value:?}");
                    })
                };
                let answers = [c"at-open", c"dials-at-first-run", c"at-first-run"].map(under);
                if answers != [Z_ERR_TRANSPORT_OPEN_FAILED; 3] {
                    apart.push(format!("{role} {endpoint}: {answers:?}"));
                }
            }
        }
        assert!(apart.is_empty(), "{}", apart.join("\n"));
    }

    /// A group of a name no interface may have is refused by the open beside a listener that opens
    /// and with no listener the open requires, by its own slot and for its endpoint, as it is alone;
    /// one of a name an interface may yet have opens beside that listener and waits. Turned red by a
    /// name judged only where the session has no other link or requires the group, or by an open that
    /// does not say which endpoint it refused.
    #[cfg(all(
        unix,
        feature = "link-udp",
        feature = "config-document",
        feature = "session-groups",
        feature = "listen-set"
    ))]
    #[test]
    fn an_interface_no_host_may_have_is_refused_beside_a_listener_that_opens() {
        const GROUP: &str = "udp/224.0.0.224:7447#iface=";
        let opened = |list: &str| {
            let text = std::ffi::CString::new(format!(
                r#"{{ mode: "peer", listen: {{ endpoints: [{list}], exit_on_failure: false }} }}"#
            ))
            .expect("the document holds no NUL");
            answered_by(&[], |config| {
                // SAFETY: the config the open is about to consume, loaned, and a C string.
                let told = unsafe {
                    crate::config_policy::zext_config_apply_document(config, text.as_ptr())
                };
                assert_eq!(told, Z_OK, "{text:?}");
            })
        };
        let long = "a".repeat(16);
        for name in ["", ".", "..", "/", "a/b", " ", "a b", long.as_str()] {
            for beside in [true, false] {
                let answer = on_a_kept_port(|port| {
                    if beside {
                        opened(&format!(r#""{port}", "{GROUP}{name}""#))
                    } else {
                        opened(&format!(r#""{GROUP}{name}""#))
                    }
                });
                let case = format!("{name:?}, beside a listener: {beside}");
                assert_eq!(answer, Z_ERR_TRANSPORT_OPEN_FAILED, "{case}");
                #[cfg(feature = "call-cause")]
                {
                    use wz_session_core::link::LinkCauseKind;
                    use wz_session_core::link_restriction::LinkSlot;
                    let told = crate::call_cause::last();
                    assert_eq!(told.result, answer, "{case}");
                    assert_eq!(told.why.kind, LinkCauseKind::Endpoint, "{case}");
                    assert_eq!(
                        told.why.slot,
                        LinkSlot::group(0).map(LinkSlot::get),
                        "{case}"
                    );
                }
            }
        }
        for name in ["fifteen-bytes-0", "veh:icle"] {
            let answer = on_a_kept_port(|port| opened(&format!(r#""{port}", "{GROUP}{name}""#)));
            assert_eq!(answer, Z_OK, "CONTROL: {name}");
        }
    }

    /// The open's reading refuses only what no try could open: a name no interface has now is left
    /// to the dial and to the join, and an address names a group's interface. An endpoint no try
    /// could open is refused whichever other the session has, by the slot of its row. Nothing here
    /// is opened. Turned red by a name judged only where the session has no other link, by a length
    /// that refuses an address, or by a name looked up as the config is read.
    #[cfg(all(unix, feature = "link-udp"))]
    #[test]
    fn a_name_an_interface_may_yet_have_is_left_to_its_link() {
        const REFUSED: Option<ZResult> = Some(crate::result::Z_ERR_TRANSPORT_OPEN_FAILED);
        const NEVER: &str = "udp/127.0.0.1:7447#iface=.";
        let read = |entries: &[(u8, &str)]| {
            let mut cfg = ConfigState::default();
            for (key, value) in entries {
                assert_eq!(cfg.insert(*key, value), Z_OK);
            }
            let mut stated = crate::config_limits::Stated::OPENING;
            let mut endpoints = ReadEndpoints::unread();
            read_open(&cfg, &open_config(&cfg), &mut endpoints, stated.at())
                .err()
                .map(OpenRefused::code)
        };
        let dial = |endpoint| (Z_CONFIG_CONNECT_KEY, endpoint);
        assert_eq!(read(&[dial(NEVER)]), REFUSED, "CONTROL");
        assert_eq!(read(&[dial(NEVER), dial(NEVER)]), REFUSED, "CONTROL: each");
        assert_eq!(read(&[dial("udp/127.0.0.1:7447#iface=absent0")]), None);
        assert_eq!(read(&[dial("udp/127.0.0.1:7447")]), None);
        assert_eq!(read(&[dial(NEVER), dial(TAKEN)]), REFUSED, "one of two");
        assert_eq!(read(&[dial(TAKEN), dial(NEVER)]), REFUSED, "the other");

        #[cfg(all(feature = "multicast-transport", feature = "peer"))]
        {
            const PEER: (u8, &str) = (Z_CONFIG_MODE_KEY, "peer");
            let join = |iface: &str| {
                let endpoint = format!("udp/[ff02::1]:7447#iface={iface}");
                read(&[PEER, (Z_CONFIG_LISTEN_KEY, &endpoint)])
            };
            assert_eq!(join("."), REFUSED, "CONTROL: a group");
            assert_eq!(join("absent0"), None);
            assert_eq!(join("fe80::1:2:3:4:5"), None, "an address of 15 bytes");
            assert_eq!(join("2001:db8:0:1:2:3:4:5"), None, "a longer address");
            #[cfg(feature = "unstable-api")]
            if GROUP_HOLDS_LINKS {
                let beside = |required: &str| {
                    read(&[
                        PEER,
                        (Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=."),
                        dial(TAKEN),
                        (crate::config::Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, required),
                    ])
                };
                assert_eq!(beside("true"), REFUSED, "a group the session needs");
                assert_eq!(beside("false"), REFUSED, "one it was told to go on without");
            }
        }
    }

    /// What `z_open` answers a client that connects to `dials`, in the order it walks them, which
    /// is the last inserted first, as pico's is.
    fn dialling(dials: &[&str]) -> ZResult {
        let entries: Vec<(u8, &str)> = dials
            .iter()
            .rev()
            .map(|dial| (Z_CONFIG_CONNECT_KEY, *dial))
            .collect();
        answered(&entries)
    }

    /// An endpoint is refused by its form, then its scheme, then its length: one with no scheme as
    /// one pico's reading refuses, whatever its length, one of no link of the build by its scheme,
    /// and one of a link past a row as pico's reading that has no memory to hold it. Of several the
    /// first is answered, and one the reading takes is dialled neither before it nor after it. Turned
    /// red by a text of no scheme left to the engine, by a length judged before a scheme, by a later
    /// endpoint's code, or by an open that goes on to the endpoint it takes.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
    )]
    fn a_refused_endpoint_is_answered_by_its_form_its_scheme_and_its_length() {
        let stream = past_a_row("tcp/127.0.0.1:");
        let unknown = past_a_row("vsock/2:");
        let unnamed = past_a_row("unnamed");
        for (dials, code) in [
            (&[stream.as_str()][..], Z_ERR_SYSTEM_OUT_OF_MEMORY),
            (&[unknown.as_str()], Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            (&[unnamed.as_str()], Z_ERR_CONFIG_LOCATOR_INVALID),
            (&["unnamed"], Z_ERR_CONFIG_LOCATOR_INVALID),
            (&[stream.as_str(), UNKNOWN], Z_ERR_SYSTEM_OUT_OF_MEMORY),
            (
                &[UNKNOWN, stream.as_str()],
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
            (
                &[UNKNOWN, unnamed.as_str()],
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
            (&[unnamed.as_str(), UNKNOWN], Z_ERR_CONFIG_LOCATOR_INVALID),
            (&[TAKEN, UNKNOWN], Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            (&[UNKNOWN, TAKEN], Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            (&["tcp/[::1:7447"], Z_ERR_GENERIC),
            (&["tcp/127.0.0.256:7447"], Z_ERR_GENERIC),
        ] {
            let heads: Vec<&str> = dials.iter().map(|dial| &dial[..7]).collect();
            assert_eq!(dialling(dials), code, "{heads:?}");
        }
    }

    /// A session whose dials begin at its first run is refused, as its open is asked, a host no try
    /// of its links would find. The CONTROL is a name that may be one, which opens there. Turned
    /// red by a host left to the dials, which are tried for as long as the session stands.
    #[cfg(feature = "config-policy")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
    )]
    fn a_host_no_dial_finds_is_refused_where_the_dials_begin_at_the_first_run() {
        for (dial, code) in [
            ("tcp/[::1:7447", Z_ERR_GENERIC),
            ("tcp/127.0.0.256:7447", Z_ERR_GENERIC),
            ("tcp/localhost:7447", Z_OK),
        ] {
            let dials = [(Z_CONFIG_CONNECT_KEY, dial)];
            assert_eq!(
                answered_by(&dials, |config| {
                    // SAFETY: the config the open is about to consume, loaned, and C strings.
                    let told = unsafe {
                        crate::config_policy::zext_config_set_policy(
                            config,
                            c"link-activation".as_ptr(),
                            c"dials-at-first-run".as_ptr(),
                        )
                    };
                    assert_eq!(told, Z_OK, "a test build's domain holds it");
                }),
                code,
                "{dial}"
            );
        }
    }

    /// A client told more endpoints than the build dials is refused, as a value of the config, and
    /// not opened on those it has rows for. Turned red by an endpoint past the rows dropped.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
    )]
    fn more_endpoints_than_the_build_dials_are_refused() {
        assert_eq!(
            dialling(&[TAKEN; OPEN_DIALS + 1]),
            crate::result::Z_ERR_CONFIG_INVALID_VALUE
        );
    }

    /// A peer told to join a group on a host no resolver finds is answered as pico's listen answers
    /// it, and one on a port of 0 as one that names no link, before the open makes anything. Turned
    /// red by a group left to the join, which answers a link that did not open.
    #[cfg(all(feature = "peer", feature = "multicast-transport"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
    )]
    fn a_group_on_an_address_no_link_opens_on_is_answered_as_picos_listen_answers_it() {
        for (group, code) in [
            ("udp/[::zz]:7447#iface=lo", Z_ERR_GENERIC),
            (
                "udp/224.0.0.224:0#iface=lo",
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
        ] {
            let entries = [(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, group)];
            assert_eq!(answered(&entries), code, "{group}");
        }
    }

    /// The listen locator is judged before the connect locators, by the same order, and one that is
    /// no address refuses the open beside a locator it takes. Turned red by the connect locators
    /// judged first, a listen text of no scheme left to the engine, or an open that goes on without
    /// its listener.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
    )]
    fn a_refused_listen_locator_is_answered_before_the_dials() {
        let stream = past_a_row("tcp/127.0.0.1:");
        let unnamed = past_a_row("unnamed");
        for (listen, dial, code) in [
            (stream.as_str(), UNKNOWN, Z_ERR_SYSTEM_OUT_OF_MEMORY),
            (UNKNOWN, &stream, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            (&unnamed, UNKNOWN, Z_ERR_CONFIG_LOCATOR_INVALID),
            ("127.0.0.1:7447", TAKEN, Z_ERR_CONFIG_LOCATOR_INVALID),
            ("tcp/127.0.0.1", TAKEN, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/[::zz]:7447", TAKEN, Z_ERR_GENERIC),
            (
                "udp/127.0.0.1:70000",
                TAKEN,
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
        ] {
            assert_eq!(
                answered(&[(Z_CONFIG_CONNECT_KEY, dial), (Z_CONFIG_LISTEN_KEY, listen)]),
                code,
                "{}",
                &listen[..7]
            );
        }
    }
}

/// A `tcp/` endpoint that states zenoh-pico's link timeout, opened over the simulated world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod link_timeout_key_tests {
    use crate::sim_world::World;

    /// A listener and a client of a `tcp/` endpoint that states `tout` open, the client's link
    /// on the listener, as zenoh-pico's do: its TCP link reads the key
    /// (`vendor/zenoh-pico/src/link/unicast/tcp.c` @
    /// `tout_as_str = _z_str_intmap_get(&zl->_endpoint._config, TCP_CONFIG_TOUT_KEY);`) and the
    /// engine takes it. Turned red by an engine that refuses a config part naming the key.
    #[test]
    fn a_tcp_endpoint_that_states_a_link_timeout_opens() {
        let world = World::streams_stating(c"tcp/192.0.2.1:7447#tout=1000");
        let listener = world.listening();
        let client = world.dialling();
        world.end([listener, client]);
    }
}

#[cfg(all(
    test,
    feature = "peer",
    feature = "queryable",
    feature = "unstable-api"
))]
#[cfg(feature = "link-tcp")]
mod row_entity_id_tests {
    use super::*;
    use crate::abi::z_loaned_keyexpr_t;
    use crate::pubsub::{
        z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_owned_closure_sample_t,
        z_owned_subscriber_t, z_subscriber_drop, z_subscriber_loan, z_subscriber_move,
    };
    use crate::query::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
        z_owned_queryable_t, z_queryable_drop, z_queryable_loan, z_queryable_move,
    };

    /// A subscriber's and a queryable's ids are read by the one body over their rows
    /// (`row_entity_id`): each carries the session's zid and an eid of its own, the two told
    /// apart, a door answers the body's id for its handle, and a null pointer or a block whose
    /// entity went answers the null id. The CONTROL is the session's own id, whose zid both share.
    /// Turned red by a door that reads its id anywhere but its row, or a body that answers one
    /// entity's eid for the other's handle.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_subscriber_and_a_queryable_are_named_by_their_rows_through_one_body() {
        let mut session = listening_on_loopback();
        let key = "demo/row/id";
        let keyexpr = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: every pointer is to a live value of this frame; the closures call nothing, and
        // each entity declared is let go of once below.
        unsafe {
            let zs = z_session_loan(&session);
            let own = z_session_id(zs);
            assert_ne!(own.zid.id, [0u8; 16], "CONTROL: the session has a zid");

            let mut sample: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut sample, None, None, core::ptr::null_mut()),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    zs,
                    &mut subscriber,
                    &keyexpr,
                    z_closure_sample_move(&mut sample),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let mut query: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut query, None, None, core::ptr::null_mut()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    zs,
                    &mut queryable,
                    &keyexpr,
                    z_closure_query_move(&mut query),
                    core::ptr::null(),
                ),
                Z_OK
            );

            let sub_id = z_subscriber_id(z_subscriber_loan(&subscriber));
            let qbl_id = z_queryable_id(z_queryable_loan(&queryable));
            assert_eq!(sub_id.zid.id, own.zid.id, "the session's zid");
            assert_eq!(qbl_id.zid.id, own.zid.id, "the session's zid");
            assert_ne!(sub_id.eid, qbl_id.eid, "each its own row's eid");
            let body = row_entity_id(z_queryable_loan(&queryable).cast());
            assert_eq!(
                (body.zid.id, body.eid),
                (qbl_id.zid.id, qbl_id.eid),
                "the door answers the body's id"
            );
            let null = row_entity_id(core::ptr::null());
            assert_eq!((null.zid.id, null.eid), ([0u8; 16], 0), "a null pointer");

            z_queryable_drop(z_queryable_move(&mut queryable));
            let gone = z_queryable_id(z_queryable_loan(&queryable));
            assert_eq!(
                (gone.zid.id, gone.eid),
                ([0u8; 16], 0),
                "an entity that went"
            );
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_session_drop(z_session_move(&mut session));
        }
    }
}

#[cfg(all(test, feature = "peer"))]
#[cfg(feature = "link-tcp")]
mod session_place_tests {
    use super::*;

    /// A copy of an owned session kept past `z_session_drop`, while the session's memory still
    /// stands (here a hold on the engine the test keeps, as a declared entity keeps one), finds the
    /// handle's place vacant: it is refused by `z_close` and by every door that reads the handle,
    /// and dropping it again lets go of nothing. The emptied session itself is closed with `Z_OK`,
    /// as zenoh-pico closes a loan of no session; turned red by a `z_close` that reads the empty
    /// loan as a null pointer.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_kept_past_its_drop_is_refused_not_read() {
        // SAFETY: every pointer is to a live owned value of this frame, and the copy is read only
        // while the engine the test holds keeps the session's arena standing.
        unsafe {
            let mut session = listening_on_loopback();
            let engine = engine_held(
                session_handle(z_session_loan(&session)).expect("an open session has its handle"),
            )
            .clone();
            let mut copy = z_owned_session_t {
                _val: session._val,
                _cnt: session._cnt,
            };
            z_session_drop(z_session_move(&mut session));
            assert!(session._val.is_null(), "the owned session is emptied");
            assert!(engine.is_closed(), "the drop closed the session");
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK,
                "a loan of no session has nothing to close"
            );
            assert_eq!(
                z_close(core::ptr::null_mut(), core::ptr::null()),
                Z_ERR_NULL,
                "a null pointer"
            );
            assert!(
                session_handle(z_session_loan(&copy)).is_none(),
                "the copy finds the handle's place vacant"
            );
            assert_eq!(
                z_close(z_session_loan_mut(&mut copy), core::ptr::null()),
                Z_ERR_SESSION_CLOSED
            );
            z_session_drop(z_session_move(&mut copy));
            assert!(copy._val.is_null(), "dropping the copy lets go of nothing");
            drop(engine);
        }
    }

    /// A task of a closed session is refused as closed by the read task's start and by the lease
    /// task's, and runs in neither's sight; no session is refused by the lease task's as by every
    /// other door. The CONTROL is each start on the open session. Turned red by a start that answers
    /// 0 for a task that does not run.
    #[cfg(feature = "multi-thread")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closed_session_starts_no_task_and_says_so() {
        // SAFETY: the session is live and owned by this frame, and let go of once at the end.
        unsafe {
            let starts = [
                zp_start_read_task
                    as unsafe extern "C" fn(*mut z_loaned_session_t, *const c_void) -> ZResult,
                zp_start_lease_task,
            ];
            let mut session = listening_on_loopback();
            for start in starts {
                assert_eq!(
                    start(z_session_loan_mut(&mut session), core::ptr::null()),
                    Z_OK,
                    "CONTROL"
                );
            }
            assert!(zp_read_task_is_running(z_session_loan(&session)), "CONTROL");
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK
            );
            for start in starts {
                assert_eq!(
                    start(z_session_loan_mut(&mut session), core::ptr::null()),
                    Z_ERR_SESSION_CLOSED
                );
                assert_eq!(start(core::ptr::null_mut(), core::ptr::null()), Z_ERR_NULL);
            }
            assert!(!zp_read_task_is_running(z_session_loan(&session)));
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// The engine a door reaches for one call is the session's own: the engine one kept is, the
    /// same each time it is asked. Turned red by a hold that hands out an engine other than the one
    /// the session's entities keep.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_engine_held_for_a_call_is_the_one_its_entities_keep() {
        // SAFETY: the session is live and owned by this frame, and let go of once at the end.
        unsafe {
            let mut session = listening_on_loopback();
            let handle =
                session_handle(z_session_loan(&session)).expect("an open session has its handle");
            let kept = engine_held(handle).clone();
            assert!(
                EngineHold::ptr_eq(&kept, engine_held(handle)),
                "the engine kept is the one held"
            );
            assert!(
                core::ptr::eq(engine_held(handle), engine_held(handle)),
                "the session's own hold, the same each time"
            );
            drop(kept);
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A get's callback made of its closure holds the session it was asked under past the
    /// session's drop: the closure's C drop runs with the session's place still standing, and the
    /// hold let go of after it gives the place back. Turned red by a hold let go of before the
    /// closure's drop, or never.
    #[cfg(feature = "query")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_gets_callback_holds_its_session_until_after_its_closures_drop() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        /// What the closure's drop saw: how many held the engine as it ran.
        struct Seen {
            engine: crate::session::EngineHold,
            holders_at_drop: AtomicUsize,
        }

        unsafe extern "C" fn seen_drop(context: *mut c_void) {
            // SAFETY: the test hands the address of its own record, which outlives the closure.
            let seen = unsafe { &*context.cast::<Seen>() };
            seen.holders_at_drop.store(
                crate::session::EngineHold::holders(&seen.engine),
                Ordering::SeqCst,
            );
        }

        // SAFETY: every pointer is to a live owned value of this frame.
        unsafe {
            let mut session = listening_on_loopback();
            // A holder of the test's own, through which it reads how many the engine has.
            let seen = Seen {
                engine: engine_held(
                    session_handle(z_session_loan(&session))
                        .expect("an open session has its handle"),
                )
                .clone(),
                holders_at_drop: AtomicUsize::new(0),
            };
            let closure = crate::get::CReplyClosure::uncounted(
                core::ptr::from_ref(&seen).cast_mut().cast(),
                None,
                Some(seen_drop),
            );
            let callback = crate::get::reply_callback(
                closure,
                Some(EngineHold::into_let_go(seen.engine.clone())),
            );
            z_session_drop(z_session_move(&mut session));
            assert!(
                crate::session::EngineHold::holders(&seen.engine) > 1,
                "the callback keeps the session's place, which holds the engine"
            );
            drop(callback);
            assert!(
                seen.holders_at_drop.load(Ordering::SeqCst) > 1,
                "the closure's drop ran with the session's place standing"
            );
            assert_eq!(
                crate::session::EngineHold::holders(&seen.engine),
                1,
                "the hold let go of after the drop gave the place back"
            );
        }
    }

    /// A door that declares an entity reads the session, then the key, through one body: on an
    /// open session the key is judged whichever way the door treats a close; once the session is
    /// closed, a door that refuses a close answers `_Z_ERR_SESSION_CLOSED` before its key is read,
    /// and one that leaves the close to the declaration reads the session and judges the key as
    /// before. A null key is `Z_ERR_NULL` and one of no text `Z_EINVAL`. Turned red by
    /// `declaration_prologue` judging the key before the close, or refusing a closed session for a
    /// door that leaves it to the declaration.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_declaration_reads_the_session_then_the_key() {
        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_empty, z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::result::{Z_EINVAL, Z_ERR_NULL};
        // SAFETY: every pointer is to a live owned value of this frame, or null.
        unsafe {
            let mut view: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, c"demo/prologue".as_ptr()),
                Z_OK
            );
            let key = z_view_keyexpr_loan(&view);
            let mut textless: z_view_keyexpr_t = core::mem::zeroed();
            z_view_keyexpr_empty(&mut textless);
            let mut session = listening_on_loopback();
            for on_closed in [OnClosed::Refuse, OnClosed::Declare] {
                let (_, read) = prologue_of_no_entity(z_session_loan(&session), key, on_closed)
                    .expect("an open session and a canon key");
                assert_eq!(read, "demo/prologue");
                for (refused, code) in [
                    (core::ptr::null(), Z_ERR_NULL),
                    (z_view_keyexpr_loan(&textless), Z_EINVAL),
                ] {
                    assert_eq!(
                        prologue_of_no_entity(z_session_loan(&session), refused, on_closed).err(),
                        Some(code)
                    );
                }
            }
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK
            );
            assert_eq!(
                prologue_of_no_entity(
                    z_session_loan(&session),
                    core::ptr::null(),
                    OnClosed::Refuse,
                )
                .err(),
                Some(Z_ERR_SESSION_CLOSED)
            );
            assert_eq!(
                prologue_of_no_entity(
                    z_session_loan(&session),
                    core::ptr::null(),
                    OnClosed::Declare,
                )
                .err(),
                Some(Z_ERR_NULL)
            );
            let (_, read) = prologue_of_no_entity(z_session_loan(&session), key, OnClosed::Declare)
                .expect("a closed session is read where the declaration meets the close");
            assert_eq!(read, "demo/prologue");
            z_session_drop(z_session_move(&mut session));
        }
    }
}

#[cfg(test)]
mod no_session_tests {
    use super::*;

    /// No session is `Z_ERR_NULL` to a declaration whichever way it treats a close, before its
    /// key is read: a null key beside it is not judged. Turned red by `declaration_prologue`
    /// judging the key first.
    #[test]
    fn a_declaration_on_no_session_is_refused_as_null_before_its_key() {
        // SAFETY: null pointers, which the prologue reads as no session and no key.
        unsafe {
            for on_closed in [OnClosed::Refuse, OnClosed::Declare] {
                assert_eq!(
                    prologue_of_no_entity(core::ptr::null(), core::ptr::null(), on_closed).err(),
                    Some(Z_ERR_NULL)
                );
            }
        }
    }
}

#[cfg(test)]
mod static_dispatch_tests {
    use core::any::TypeId;

    use super::{Engine, HeldDrive, PicoLinks, SessionClockOf};
    use crate::callbacks::PicoCallbacks;

    /// The cooperative engine is reached as its own type: the engine an entity keeps and the drive
    /// the handle holds are the engine over the links the open composes and this ABI's one callback
    /// set, not the port's trait objects nor the port's set, so no table of the engine's functions
    /// is made and the engine is built once. Turned red by an alias that takes the port's set.
    #[test]
    fn a_build_of_one_engine_reaches_it_as_its_own_type() {
        assert_eq!(
            TypeId::of::<Engine>(),
            TypeId::of::<wz_capi_coop::Session<PicoLinks, SessionClockOf, PicoCallbacks>>()
        );
        assert_ne!(
            TypeId::of::<Engine>(),
            TypeId::of::<wz_capi_coop::Session<PicoLinks, SessionClockOf>>(),
            "the port's set is not the engine's"
        );
        assert_ne!(
            TypeId::of::<Engine>(),
            TypeId::of::<wz_capi_port::PortEngine>()
        );
        assert_eq!(
            TypeId::of::<HeldDrive>(),
            TypeId::of::<wz_capi_coop::CoopDrive<PicoLinks, SessionClockOf, PicoCallbacks>>()
        );
    }

    /// A build that opens over the host's sockets or the program's transport opens both over one
    /// type of links, so its engine is built once and not once for each.
    #[cfg(feature = "app-transport")]
    #[test]
    fn both_transports_open_one_engine() {
        assert_eq!(
            TypeId::of::<PicoLinks>(),
            TypeId::of::<wz_capi_coop::either_links::EitherLinks<super::HostLinks, super::AppLinks>>(
            )
        );
    }
}

/// The sizes of the links a session of the host or the program's transport holds, which the
/// replacement of the choosing type must not grow (`docs/size/steps/stated-app-transport.md`).
#[cfg(all(
    test,
    target_pointer_width = "64",
    feature = "app-transport",
    feature = "time-base",
    not(feature = "transport-link-quic")
))]
mod stated_transport_size_tests {
    use super::{AppLinks, HostLinks, PicoLinks};
    use core::mem::size_of;
    use wz_capi_coop::LinkCount;
    use wz_runtime_coop::session_drive::SessionLinks;

    /// The bytes of the links' type, the host's, the program's, a listener and the waits. Turned
    /// red by a word added to a link, a listener or the waits to find the program's behaviour by.
    #[test]
    fn the_links_listener_and_waits_hold_no_word_more_than_they_did() {
        type Listener = <PicoLinks as SessionLinks<LinkCount>>::Listener;
        type Waits = <PicoLinks as SessionLinks<LinkCount>>::Waits;
        let measured = [
            size_of::<PicoLinks>(),
            size_of::<HostLinks>(),
            size_of::<AppLinks>(),
            size_of::<Listener>(),
            size_of::<Waits>(),
        ];
        let stated = match (
            cfg!(feature = "transport-link-tls"),
            cfg!(feature = "link-settings"),
        ) {
            (false, false) => [200, 144, 192, 168, 48],
            (false, true) => [360, 160, 192, 168, 64],
            (true, false) => [328, 320, 192, 1504, 48],
            (true, true) => [568, 368, 192, 1504, 64],
        };
        assert_eq!(measured, stated);
    }

    /// The bytes of the other values that hold a transport of the program's: a link, the place of
    /// its socket, a dial, a group and its receiving half. Turned red by a word added to any of them.
    #[test]
    fn the_parts_of_a_link_hold_no_word_more_than_they_did() {
        type Links = PicoLinks;
        type Body = <Links as SessionLinks<LinkCount>>::Body;
        type Dial = <Links as SessionLinks<LinkCount>>::Dial;
        type Group = <Links as SessionLinks<LinkCount>>::Group;
        type Receive = <Group as wz_runtime_coop::group_transport::SplitGroup>::Receive;
        let measured = [
            size_of::<super::BuildPlace>(),
            size_of::<Body>(),
            size_of::<Dial>(),
            size_of::<Group>(),
            size_of::<Receive>(),
        ];
        let stated = match (
            cfg!(feature = "transport-link-tls"),
            cfg!(feature = "link-settings"),
        ) {
            (false, _) => [112, 472, 248, 48, 224],
            (true, _) => [1312, 1672, 1416, 48, 224],
        };
        assert_eq!(measured, stated);
    }
}

/// The place the links of the build hold their sockets in, measured on the target the test runs.
#[cfg(test)]
mod socket_place_tests {
    use super::*;
    use core::mem::{align_of, size_of};

    /// The place is the longest and the most aligned of the sockets the build's links hold, and no
    /// more: the host's (its datagram socket, its plain stream and, with a secure channel, the
    /// channel over that stream), the line of a `serial/` link and the FIFOs of a `unixpipe/` one
    /// where the build has them, and, with the program's transport, its stream and datagram
    /// sockets. Turned red by a place stated wider than the sockets need, or by a socket the
    /// place leaves out, which would not compile where the link holds it.
    #[test]
    fn the_build_place_is_the_longest_socket_of_its_links() {
        type Host = <SocketLinks as wz_capi_coop::ComposedLinks>::Place;
        #[cfg(feature = "app-transport")]
        use wz_capi_coop::app_link::{AppDatagramSocket, AppStreamSocket};
        let parts = [
            ("host sockets", size_of::<Host>(), align_of::<Host>()),
            #[cfg(feature = "transport-link-serial")]
            (
                "serial line",
                size_of::<crate::coop_host::SerialStream>(),
                align_of::<crate::coop_host::SerialStream>(),
            ),
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            (
                "unixpipe FIFOs",
                size_of::<crate::coop_host::PipeStream>(),
                align_of::<crate::coop_host::PipeStream>(),
            ),
            #[cfg(feature = "link-dtls")]
            (
                "dtls sockets",
                size_of::<crate::coop_host::DtlsSockets<SessionClockOf>>(),
                align_of::<crate::coop_host::DtlsSockets<SessionClockOf>>(),
            ),
            #[cfg(all(feature = "raweth-transport", not(windows)))]
            (
                "raw packet socket",
                size_of::<crate::coop_host::RawethSocket>(),
                align_of::<crate::coop_host::RawethSocket>(),
            ),
            #[cfg(feature = "app-transport")]
            (
                "program stream",
                size_of::<AppStreamSocket>(),
                align_of::<AppStreamSocket>(),
            ),
            #[cfg(feature = "app-transport")]
            (
                "program datagram",
                size_of::<AppDatagramSocket>(),
                align_of::<AppDatagramSocket>(),
            ),
        ];
        for (name, bytes, align) in &parts {
            std::eprintln!("socket place: {name}: {bytes} bytes, aligned to {align}");
        }
        std::eprintln!(
            "socket place: every link: {} bytes, aligned to {}",
            size_of::<BuildPlace>(),
            align_of::<BuildPlace>()
        );
        let align = parts.iter().map(|part| part.2).max().unwrap_or(1);
        let longest = parts.iter().map(|part| part.1).max().unwrap_or(0);
        assert_eq!(align_of::<BuildPlace>(), align);
        assert_eq!(size_of::<BuildPlace>(), longest.next_multiple_of(align));
    }

    /// Every socket the build's links hold has a rank in the place they hold it in, each read off
    /// the stack or the family that holds it: no link of the build is refused at its open as one
    /// the build cannot open. Turned red by a family composed beside the host's links whose socket
    /// the place leaves out.
    #[test]
    fn every_socket_the_builds_links_hold_has_a_rank_in_its_place() {
        use wz_capi_coop::held_sockets as held;
        use wz_capi_coop::held_sockets::{Held, HeldSockets};
        let host = SocketLinks::held();
        let beside: &[Held] = &[
            #[cfg(feature = "transport-link-serial")]
            Held::of::<crate::coop_host::SerialStream>("a serial/ line", held::Flow::Line),
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            Held::of::<crate::coop_host::PipeStream>("a unixpipe/ FIFO pair", held::Flow::Stream),
            #[cfg(feature = "transport-link-quic")]
            Held::of::<crate::coop_host::QuicStream>("a quic/ connection", held::Flow::Stream),
            #[cfg(all(feature = "raweth-transport", not(windows)))]
            Held::of::<crate::coop_host::RawethSocket>(
                "a reth/ group's socket",
                held::Flow::Datagram,
            ),
        ];
        #[cfg(feature = "link-dtls")]
        let dtls =
            wz_capi_coop::tls::dtls::held::<crate::coop_host::DtlsDatagram, SessionClockOf>();
        #[cfg(not(feature = "link-dtls"))]
        let dtls: [Held; 0] = [];
        #[cfg(feature = "app-transport")]
        let app = held::app();
        #[cfg(not(feature = "app-transport"))]
        let app: [Held; 0] = [];
        let every = [host.as_ref(), beside, &dtls, &app].concat();
        let unranked: std::vec::Vec<_> = held::unranked::<BuildPlace>(&every).collect();
        assert!(
            unranked.is_empty(),
            "sockets the place gives no rank: {unranked:?}"
        );
    }
}

/// Where the words of a step lie in this build's own layout, over the simulated world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
mod step_words_tests {
    use super::*;
    use crate::sim_world::World;

    /// The words a call of the program's that finds nothing reads lie in seven lines of 64 bytes at
    /// most, and on a target of 64-bit words, whose layout keeps them so, no two of the lines in one
    /// set of a cache of 64 sets, which a page of 4 KiB covers:
    /// the handle's, the session's and the dialling face's, each counted by how far into the
    /// session's block it lies, so what the memory answered decides nothing. A block of the host's
    /// pages starts at a page, so its lines are the cache's own and the sets of one step stay apart
    /// however many sessions the program steps. Turned red by a field put among those words of the
    /// session (`Session::step_words`) or of the row, by a place of the arena that lays the row a
    /// whole number of pages past the session's words, or by a host's block that starts within a
    /// page.
    #[test]
    fn the_words_of_a_step_that_finds_nothing_share_no_set_of_the_cache() {
        const LINE: usize = 64;
        const SETS: usize = 64;
        const PAGE: usize = LINE * SETS;
        let world = World::new();
        let listener = world.listening();
        let client = world.driven();
        let (block, runs) = {
            // SAFETY: a session of the world's, whose handle stands while the test holds the node.
            let (place, handle) = unsafe {
                (
                    (*client.place())._val.addr(),
                    session_handle(z_session_loan(client.place()))
                        .expect("an open session has its handle"),
                )
            };
            let (block, [engine, face]) = engine_ref(handle)
                .step_words()
                .expect("a dialling session has its face's row");
            let drive = core::ptr::from_ref(&handle.drive).addr() + size_of::<usize>();
            let runs = [
                ("handle", (place - block, drive - place)),
                ("session", engine),
                ("face", face),
            ];
            (block, runs)
        };
        world.end([listener, client]);
        if cfg!(feature = "os-host") {
            assert_eq!(block % PAGE, 0, "a session's block is the host's pages");
        }
        let mut lines = std::vec::Vec::new();
        for (name, (at, bytes)) in runs {
            std::eprintln!("step words {name}: {at:#x}, {bytes} bytes");
            lines.extend((at / LINE..=(at + bytes - 1) / LINE).map(|line| line % SETS));
        }
        let count = lines.len();
        lines.sort_unstable();
        lines.dedup();
        if cfg!(target_pointer_width = "64") {
            assert_eq!(lines.len(), count, "two lines lie in one set: {runs:x?}");
        }
        assert!(count <= 7, "the words lie in {count} lines: {runs:x?}");
    }
}

#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod open_step_tests {
    use super::*;
    use crate::result::Z_ERR_TRANSPORT_OPEN_FAILED;
    use crate::sim_world::World;

    /// An open whose dial is refused ends at its links step, after the session was placed: the
    /// placed session is dropped, so `zs` is left empty, and the open answers the dial's
    /// refusal. The dial is the simulated world's, which no listening session answers, so the
    /// program answers it closed at once. Turned red by an open that leaves the placed session in
    /// `zs` (the drop in `open_placed`), or that answers a code other than the links' own.
    #[test]
    fn a_dial_refused_at_the_links_step_leaves_no_session_and_answers_why() {
        let world = World::new();
        let mut left_empty = None;
        let opened = world.try_dialling_by(|session, config, options| {
            // SAFETY: the world's place, config and options, handed on whole.
            let code = unsafe { z_open(session, config, options) };
            // SAFETY: the world's place, which stands across the call.
            left_empty = Some(unsafe { (*session)._val.is_null() });
            code
        });
        assert_eq!(world.dials(), 1, "CONTROL: the program was asked to dial");
        assert_eq!(opened.as_ref().err(), Some(&Z_ERR_TRANSPORT_OPEN_FAILED));
        assert_eq!(left_empty, Some(true), "the placed session was dropped");
        world.end(opened.ok());
    }

    /// What `before` declared is undone when the links are refused after it and when a declaration
    /// of its own is, over the engine made since, once either way; the placed session is dropped
    /// and the open answers the step that ended it. The declarations refused, no link is dialled.
    /// Turned red by an undo left out of either end (`open_placed`), by one run before the engine is
    /// made, or by links opened past a refused declaration (`steps_past_place`).
    #[cfg(feature = "open-declared")]
    #[test]
    fn an_open_ended_short_undoes_the_declarations_over_the_engine_made_since() {
        struct Counting {
            answer: ZResult,
            engine: Option<EngineWeak>,
            undone: usize,
        }
        impl BeforeLinks for Counting {
            unsafe fn declare(&mut self, handle: &PicoSessionHandle) -> ZResult {
                let engine = EngineHold::weak(engine_held(handle));
                assert!(engine.hold().is_none(), "declared before the engine");
                assert!(self.engine.replace(engine).is_none(), "declared once");
                self.answer
            }
            unsafe fn undo(&mut self) {
                let engine = self.engine.as_ref().and_then(EngineWeak::hold);
                assert!(engine.is_some(), "undone over the engine");
                self.undone += 1;
            }
            fn starts_later(&self) -> bool {
                false
            }
        }
        let refused_declaration = crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        for (answer, dials, code) in [
            (Z_OK, 1, Z_ERR_TRANSPORT_OPEN_FAILED),
            (refused_declaration, 0, refused_declaration),
        ] {
            let world = World::new();
            let mut before = Counting {
                answer,
                engine: None,
                undone: 0,
            };
            let mut left_empty = None;
            let opened = world.try_dialling_by(|session, config, options| {
                // SAFETY: the world's place, config and options; the config is moved into the
                // open, which the session's place takes.
                let opened = unsafe { open_before_links(session, config, options, &mut before) };
                // SAFETY: the world's place, which stands across the call.
                left_empty = Some(unsafe { (*session)._val.is_null() });
                opened
            });
            assert_eq!(
                opened.as_ref().err(),
                Some(&code),
                "the declarations answered {answer}"
            );
            assert_eq!(world.dials(), dials, "the declarations answered {answer}");
            assert_eq!(before.undone, 1, "the declarations answered {answer}");
            assert_eq!(left_empty, Some(true), "the placed session was dropped");
            world.end(opened.ok());
        }
    }
}

/// The holders of a session as the open fills them and its drop gives them back.
#[cfg(test)]
mod session_holder_tests {
    use super::*;
    use crate::config::{z_config_default, z_config_drop, z_config_move};
    use crate::result::{Z_ERR_NULL, Z_OK};

    /// An open handed no session answers `Z_ERR_NULL` and lets go of the config it was moved; one
    /// handed no config answers zenoh-pico's `_Z_ERR_GENERIC`; and one handed a config already
    /// moved out of its block `Z_EINVAL`, the session written null, as the open writes it before
    /// it reads the config. Turned red by an open that leaves a config it refused with its caller,
    /// or one that leaves the caller's session as it found it once it read the config.
    #[test]
    fn an_open_handed_no_session_or_no_config_is_refused_by_what_it_lacks() {
        // SAFETY: every pointer is null or to a live owned value of this frame, and the config is
        // dropped once below, by its caller.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                z_open(
                    core::ptr::null_mut(),
                    z_config_move(&mut config),
                    core::ptr::null()
                ),
                Z_ERR_NULL
            );
            assert!(
                config.handle.is_null(),
                "the open refused for want of a session let go of the config"
            );
            let mut session = z_owned_session_t::null_value();
            assert_eq!(
                z_open(&mut session, core::ptr::null_mut(), core::ptr::null()),
                Z_ERR_GENERIC
            );
            let mut moved = z_owned_config_t::null_value();
            session = z_owned_session_t {
                _val: core::ptr::NonNull::<c_void>::dangling().as_ptr(),
                _cnt: core::ptr::null_mut(),
            };
            assert_eq!(
                z_open(&mut session, z_config_move(&mut moved), core::ptr::null()),
                Z_EINVAL
            );
            assert!(
                session._val.is_null(),
                "a config moved out of its block leaves the session written null"
            );
            z_config_drop(z_config_move(&mut config));
        }
    }

    /// A closure's hold of its session keeps the engine, and the place of the session's handle in
    /// its arena, past the handle's drop, which closes the session: the engine goes, and the place
    /// with it, when the closure's let-go runs. The CONTROL is the engine standing while the handle
    /// does. Turned red by a drop that gives the engine back while a closure holds it, or a let-go
    /// that keeps the engine past it.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closures_hold_of_its_session_keeps_the_engine_until_let_go_of() {
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame until its drop below, and the hold
        // is counted in it while its place stands.
        unsafe {
            let engine = EngineHold::weak(engine_held(
                session_handle(z_session_loan(&session)).expect("an open session"),
            ));
            let then = EngineHold::into_let_go(
                engine_held(session_handle(z_session_loan(&session)).expect("an open session"))
                    .clone(),
            );
            assert!(
                engine.hold().is_some(),
                "CONTROL: the engine stands while its handle does"
            );
            z_session_drop(z_session_move(&mut session));
            let kept = engine.hold();
            assert!(
                kept.as_ref().is_some_and(|kept| kept.is_closed()),
                "the closure's hold keeps the engine past the handle's drop, which closed it"
            );
            drop(kept);
            wz_capi_port::let_go_c(core::ptr::null_mut(), None, Some(then));
            assert!(
                engine.hold().is_none(),
                "the let-go gives the engine back, and the place with it"
            );
        }
    }

    /// A session dropped from inside one of its own closures' callbacks is closed there and stands
    /// until that closure's hold goes after the callback, which ends the engine. Turned red by a
    /// drop that ends the engine under the callback, or a hold let go of before it.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_session_dropped_inside_its_closures_callback_stands_until_the_closures_hold_goes() {
        struct Seen {
            session: z_owned_session_t,
            engine: EngineWeak,
            closed_and_standing: bool,
        }

        unsafe extern "C" fn drop_the_session(context: *mut c_void) {
            // SAFETY: the test hands its own record, which outlives the closure.
            let seen = unsafe { &mut *context.cast::<Seen>() };
            // SAFETY: the record owns the live session, given up by this call.
            unsafe { z_session_drop(z_session_move(&mut seen.session)) };
            seen.closed_and_standing = seen.engine.hold().is_some_and(|kept| kept.is_closed());
        }

        let session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame until the callback drops it, and the
        // closure's hold is let go of once, after that callback.
        unsafe {
            let held = engine_held(
                session_handle(z_session_loan(&session)).expect("an open session has its handle"),
            );
            let engine = EngineHold::weak(held);
            let then = EngineHold::into_let_go(held.clone());
            let mut seen = Seen {
                session,
                engine,
                closed_and_standing: false,
            };
            wz_capi_port::let_go_c(
                core::ptr::from_mut(&mut seen).cast(),
                Some(drop_the_session),
                Some(then),
            );
            assert!(
                seen.closed_and_standing,
                "the drop inside the callback closed the session and left its engine standing"
            );
            assert!(
                seen.engine.hold().is_none(),
                "the closure's hold, the last, ended the engine after the callback"
            );
        }
    }

    /// A copy of the owned session dropped again while a closure still holds the session lets go of
    /// nothing, and the closure's hold, the last, ends the engine. The CONTROL is the engine
    /// standing, closed, after both drops. Turned red by a second drop that gives back a count it
    /// does not hold, or a let-go that leaves the engine standing.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_second_drop_lets_go_of_nothing_and_the_last_hold_ends_the_engine() {
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame until its drops below; its copy is
        // dropped while the closure's hold keeps the session's memory standing.
        unsafe {
            let held = engine_held(
                session_handle(z_session_loan(&session)).expect("an open session has its handle"),
            );
            let engine = EngineHold::weak(held);
            let then = EngineHold::into_let_go(held.clone());
            let mut copy = z_owned_session_t {
                _val: session._val,
                _cnt: session._cnt,
            };
            z_session_drop(z_session_move(&mut session));
            z_session_drop(z_session_move(&mut copy));
            assert!(
                engine.hold().is_some_and(|kept| kept.is_closed()),
                "CONTROL: the closure's hold keeps the closed engine past both drops"
            );
            wz_capi_port::let_go_c(core::ptr::null_mut(), None, Some(then));
            assert!(
                engine.hold().is_none(),
                "the last hold let go of ended the engine"
            );
        }
    }

    /// The bytes each holder of a session takes in this build, printed, and the place of the
    /// handle holding the handle and the word that says whether the handle stands, and nothing
    /// else: at most one word of the place's alignment more than the handle. Turned red by a
    /// holder of the session's state added to the place beside the handle.
    #[test]
    fn the_place_of_a_session_holds_its_handle_and_one_word() {
        let handle = core::mem::size_of::<PicoSessionHandle>();
        let place = SessionPlace::LAYOUT;
        for (name, bytes) in [
            ("handle", handle),
            (
                "handle state",
                core::mem::size_of::<crate::session_ext::PicoSessionExt>(),
            ),
            ("place", place.size()),
            ("engine", core::mem::size_of::<Engine>()),
        ] {
            std::eprintln!("session holder {name}: {bytes} bytes");
        }
        assert!(
            place.size() > handle,
            "the place holds the handle and the word beside it"
        );
        assert!(
            place.size() <= handle + place.align(),
            "the place holds nothing past one word of its alignment besides the handle"
        );
    }
}
