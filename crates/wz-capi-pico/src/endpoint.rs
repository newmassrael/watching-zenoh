// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! This ABI's judgement of an endpoint's text, `<protocol>/<address>[?metadata][#config]`, before a
//! session of the cooperative engine dials or listens on it: by the one reading the engine reads
//! the text by (`wz_capi_coop::locator_text::is_well_formed`) and the one text it keeps of it
//! (`wz_capi_coop::open_source::RowText`), so the door and the engine cannot read an endpoint
//! apart.

use wz_capi_coop::open_source::RowText;
use wz_session_core::address_text::may_be_a_host;
use wz_session_core::endpoint::{read_endpoint, EndpointView, Scheme};
use wz_session_core::integer_text::read_c_u32;
#[cfg(feature = "link-tls-psk")]
use wz_session_core::locator_directory::LocatorText;
use wz_session_core::locator_grammar::{endpoint_config, last_config_value, PairRule, TOUT_KEY};

/// What an open asks a locator for, which tells its refusals apart ([`checked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// A connect locator dialled over the link of its scheme.
    Dial,
    /// A connect locator of a peer that listens, added as a peer of the listen's transport, as
    /// zenoh-pico adds it by its socket path, which reads the endpoint and takes a `tcp/` or a
    /// `tls/` one alone (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_open_socket(`): every
    /// other scheme is `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN`, and a refusal of its reading is
    /// answered with the reading's own code, `_Z_ERR_CONFIG_INVALID_VALUE` for the config
    /// (`vendor/zenoh-pico/src/protocol/config.c` @ `_Z_ERROR_LOG(_Z_ERR_CONFIG_INVALID_VALUE);`),
    /// where the link path answers `_Z_ERR_CONFIG_LOCATOR_INVALID`.
    Peer,
    /// The listen locator, a port of 0 taken where `port_zero` holds, the session's
    /// `listen-port-zero` on, as zenoh binds a port the system chooses, and a unicast `udp/`
    /// one where `udp` holds.
    Listen {
        /// `listen-port-zero`.
        port_zero: bool,
        /// Whether the open listens on a unicast `udp/` endpoint: one wz's udp listener binds
        /// (`udp-listen`), or one the program's transport carries as its datagram listener.
        /// zenoh-pico's listen has no unicast UDP link, so past its reading its last arm answers
        /// such an endpoint `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN`
        /// (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_listen_link(`), and an open
        /// with neither refuses it so. A build with wz's udp listener listens on every such
        /// endpoint, and this decides nothing there.
        udp: bool,
    },
}

/// What an open keeps of an endpoint it takes ([`checked`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Checked<'a> {
    /// The text of the endpoint's row, which the open hands the engine as it is.
    pub(crate) row: RowText<'a>,
    /// Whether its scheme is `tcp/`, which the program's transport carries in every build.
    #[cfg(feature = "app-transport")]
    pub(crate) tcp: bool,
    /// The `tout` it states, which only a read the program makes itself waits by ([`ReadWait`]).
    #[cfg(not(feature = "multi-thread"))]
    pub(crate) timeout_ms: Option<u32>,
}

/// Whether a unicast endpoint the program wrote can be handed to a session of the cooperative
/// engine for `side`, or the code pico's open refuses it with: the one judgement of every locator
/// of an open, so the side a locator is asked for is all its judgements differ by.
///
/// A text with no scheme or no address is refused with `_Z_ERR_CONFIG_LOCATOR_INVALID`, as pico's
/// reading refuses it before it looks for a link (`vendor/zenoh-pico/src/link/endpoint.c` @
/// `static z_result_t _z_locator_protocol_from_string(`), then a scheme this build has no link for
/// with pico's `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` ([`link_built`]), a config or a metadata the reading
/// refuses with `_Z_ERR_CONFIG_LOCATOR_INVALID`, the code pico's open and its listen answer for any
/// endpoint their reading refuses (`vendor/zenoh-pico/src/link/link.c` @
/// `ret = _Z_ERR_CONFIG_LOCATOR_INVALID;`), and a text the engine is handed past the build's
/// `MAX_LOCATOR_LEN`, the bound every locator text of a session is held to, with pico's
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, what its reading of a config answers when it has no memory to
/// hold a value in (`vendor/zenoh-pico/src/protocol/config.c` @
/// `ret = _Z_ERR_SYSTEM_OUT_OF_MEMORY;`).
///
/// The address of a `tcp/`, `tls/`, `ws/` or `udp/` endpoint is judged by [`address_judged`].
///
/// A key its link does not read refuses nothing here: the open judges the keys of every endpoint
/// in one place (`wz_capi_coop::open_source::OpenEndpoints::judge`), a sealed link's refused.
///
/// What it answers of an endpoint it takes ([`Checked`]) is all the open keeps of it, so the endpoint
/// is read here once.
// Out of line: an open judges each endpoint it was handed through it, and each judgement
// inlined carried the reading of the scheme of its own.
#[inline(never)]
pub(crate) fn checked(endpoint: &str, side: Side) -> Result<Checked<'_>, crate::result::ZResult> {
    let view = &read_endpoint(endpoint);
    let unread = view.metadata_unread();
    // pico reads the scheme, the address and the metadata of an endpoint of any scheme before it
    // asks for a link, so one unread is refused as unread whether or not a link of the build takes
    // the scheme.
    let unnamed = view.scheme == Scheme::Unnamed || view.address.is_empty();
    if unnamed || !link_built(view.scheme) {
        return Err(if unnamed || unread {
            crate::result::Z_ERR_CONFIG_LOCATOR_INVALID
        } else {
            crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
        });
    }
    // A scheme zenoh-pico has no link for is read by the engine's link of its own, by its own
    // keys, and judged there; a `dtls/` link's pre-shared key is the open's to read, so its form
    // is judged here, as a `tls/` link's material is.
    #[cfg(feature = "link-dtls")]
    let judged = view.scheme.pico_config_keys().is_some() || view.scheme == Scheme::Dtls;
    #[cfg(not(feature = "link-dtls"))]
    let judged = view.scheme.pico_config_keys().is_some();
    let read = RowText::read(endpoint, view);
    let row = if judged {
        match read {
            Some(row) if !unread => row,
            _ if side == Side::Peer && !unread => {
                return Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE)
            }
            _ => return Err(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID),
        }
    } else {
        RowText::of(endpoint)
    };
    // Judged for every scheme here, so a text past its row is refused as the endpoint's and not by
    // the assembly, which has no code of pico's for it.
    if !row.fits() {
        return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    }
    // A unicast `udp/` endpoint nothing listens on names no link ([`Side::Listen`]); a group is
    // no unicast endpoint and is not judged here.
    if !cfg!(feature = "udp-listen")
        && matches!(side, Side::Listen { udp: false, .. })
        && view.scheme == Scheme::Udp
    {
        return Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
    }
    // The transport a `tls/` link of a pre-shared key runs on names the link the endpoint is
    // (`crate::tls_config::LocatorTls::link_locator`), refused where it names none of the build.
    #[cfg(feature = "link-tls-psk")]
    if crate::tls_config::reads_tls_keys(endpoint) {
        transport_named(endpoint, view)?;
    }
    let streams = matches!(view.scheme, Scheme::Tcp | Scheme::Tls);
    if !streams && side == Side::Peer {
        return Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
    }
    if streams || matches!(view.scheme, Scheme::Ws | Scheme::Udp) {
        let port_zero = matches!(
            side,
            Side::Listen {
                port_zero: true,
                ..
            }
        );
        address_judged(view, side, port_zero)?;
    }
    let timeout_ms = stated_timeout(view.scheme, row.written())?;
    // A program that reads the session itself never gets its thread back of a read with no end, and
    // the lease and the keep-alives are that thread's to run: the cell
    // `z_open 0 scene-endless-link-timeout`. A thread of the library's own reads as well by it.
    if cfg!(not(feature = "multi-thread")) && side == Side::Dial && timeout_ms == Some(0) {
        return Err(crate::result::Z_EINVAL);
    }
    Ok(Checked {
        row,
        #[cfg(feature = "app-transport")]
        tcp: view.scheme == Scheme::Tcp,
        #[cfg(not(feature = "multi-thread"))]
        timeout_ms,
    })
}

/// Whether the address of `view`, a `tcp/`, `tls/`, `ws/` or `udp/` endpoint, may be one a link of
/// `side` opens on, or the code pico's open refuses it with.
///
/// One pico's validators refuse, with no host or no port, names no link:
/// `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` (`vendor/zenoh-pico/src/link/link.c` @
/// `ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;`), a port of 0 among them but where `port_zero`
/// holds: a listen locator's under `listen-port-zero` on ([`Side::Listen`]), and a group's the
/// program's stack gives ([`group_judged`]).
///
/// A host that is neither an address nor a name passes them, and pico answers what its resolver's
/// refusal comes to on the link of the scheme: `_Z_ERR_GENERIC` where the link is made over the
/// address (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `ret = _Z_ERR_GENERIC;`),
/// `_Z_ERR_TRANSPORT_OPEN_FAILED` for a `tls/` link, which looks its host up as it opens
/// (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_TRANSPORT_OPEN_FAILED;`), and the scheme's
/// code for a `ws/` or a unicast `udp/` endpoint to listen on, for which its listen has no arm
/// (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_listen_link(`). No later try would find
/// such a host, so it is refused here and not dialled, beside an endpoint that opens too: the cells
/// `z_open 0 scene-a-host-in-brackets-that-is-no-ipv6-address` and
/// `z_open 0 scene-a-host-that-is-neither-address-nor-name`. A name no resolver knows is the
/// links' to answer: the cell `z_open 0 scene-unresolved-host`.
// Out of line: a unicast endpoint and a group's are judged by it.
#[inline(never)]
fn address_judged(
    view: &EndpointView<'_>,
    side: Side,
    port_zero: bool,
) -> Result<(), crate::result::ZResult> {
    use crate::result::{
        Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN, Z_ERR_GENERIC, Z_ERR_TRANSPORT_OPEN_FAILED,
    };
    let Some((host, ..)) = view
        .address_parts()
        .filter(|(_, _, port)| *port != 0 || port_zero)
    else {
        return Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
    };
    if may_be_a_host(host.as_bytes()) {
        return Ok(());
    }
    Err(match (view.scheme, side) {
        (Scheme::Tls, Side::Dial | Side::Listen { .. }) => Z_ERR_TRANSPORT_OPEN_FAILED,
        (Scheme::Ws | Scheme::Udp, Side::Listen { .. }) => Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        _ => Z_ERR_GENERIC,
    })
}

/// Whether the address of `endpoint`, the group a session joins, may be one a link opens on, or the
/// code pico's listen refuses it with: its multicast link reads the address as its unicast UDP link
/// does (`vendor/zenoh-pico/src/link/multicast/udp.c` @
/// `z_result_t ret = _z_udp_unicast_address_valid(&endpoint->_locator._address);`), so it is judged
/// as a `udp/` dial's. A `reth/` group has no host.
///
/// Over the program's transport (`programs`) a port of 0 is one the program's stack gives the group;
/// over the host's there is none to ask for one.
#[cfg(feature = "multicast-transport")]
pub(crate) fn group_judged(endpoint: &str, programs: bool) -> Result<(), crate::result::ZResult> {
    let view = &read_endpoint(endpoint);
    if view.scheme != Scheme::Udp {
        return Ok(());
    }
    address_judged(view, Side::Dial, programs)
}

/// Why a scout asks nobody at `locator`, which the reader of a scout's locator `refused`
/// (`wz_session_core::group_locator::read_udp_endpoint`), as the code `z_open` answers for an
/// endpoint of the text: no locator, or one whose metadata or config does not read, is
/// `_Z_ERR_CONFIG_LOCATOR_INVALID`; another scheme names no link a scout asks by; and the address is
/// judged as a `udp/` dial's ([`address_judged`]). One that passes is a host to look up, which a
/// scout does not: it names no node now, and is told as a link that did not open.
#[cfg(any(feature = "scout", feature = "scout-mcu"))]
#[cold]
#[inline(never)]
pub(crate) fn scout_refused(
    locator: &str,
    refused: wz_session_core::group_locator::GroupLocatorError,
) -> crate::result::ZResult {
    use crate::result::{
        Z_ERR_CONFIG_LOCATOR_INVALID, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        Z_ERR_TRANSPORT_OPEN_FAILED,
    };
    use wz_session_core::group_locator::GroupLocatorError;
    let view = &read_endpoint(locator);
    if view.scheme == Scheme::Unnamed || view.address.is_empty() || view.metadata_unread() {
        return Z_ERR_CONFIG_LOCATOR_INVALID;
    }
    if view.scheme != Scheme::Udp {
        return Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;
    }
    if let Err(code) = address_judged(view, Side::Dial, false) {
        return code;
    }
    if refused != GroupLocatorError::NotAGroup {
        return Z_ERR_CONFIG_LOCATOR_INVALID;
    }
    #[cfg(feature = "call-cause")]
    crate::call_cause::because(
        Z_ERR_TRANSPORT_OPEN_FAILED,
        crate::call_cause::Why::of(wz_session_core::link::LinkCauseKind::NameNotFound),
    );
    Z_ERR_TRANSPORT_OPEN_FAILED
}

/// The `tout` of `row`, the text the engine is handed of an endpoint of `scheme`, in
/// milliseconds: the last one written, as zenoh-pico keeps it ([`last_config_value`]), and `None`
/// where it states none or its link reads none. Text that is no whole number, or one past the
/// width, is refused ([`stated_number`]): zenoh-pico waits by what its `strtoul` makes of it
/// (`vendor/zenoh-pico/src/link/unicast/tcp.c` @
/// `tout = (uint32_t)strtoul(tout_as_str, NULL, 10);`), the cell
/// `z_open 0 scene-unreadable-link-timeout`.
fn stated_timeout(scheme: Scheme, row: &str) -> Result<Option<u32>, crate::result::ZResult> {
    let read = PairRule::OF_THE_BUILD.is_pico()
        && matches!(scheme, Scheme::Tcp | Scheme::Udp | Scheme::Ws);
    if !read {
        return Ok(None);
    }
    last_config_value(endpoint_config(row), TOUT_KEY)
        .map(|text| stated_number(TOUT_KEY, text, u32::MAX))
        .transpose()
}

/// The number `text` states for the config's `name`, as zenoh-pico's `strtoul` reads one it reads
/// whole, and `Z_EINVAL`, named in the log, for text that is no whole number or is one past `most`:
/// the one refusal of every number this ABI reads so.
// Out of line: the scout's keys and an endpoint's are refused by it.
#[inline(never)]
pub(crate) fn stated_number(
    name: &str,
    text: &str,
    most: u32,
) -> Result<u32, crate::result::ZResult> {
    read_c_u32(text).filter(|n| *n <= most).ok_or_else(|| {
        let shown = text.as_bytes().escape_ascii();
        wz_session_core::diag_warn!("{name} is refused, it states no number: {shown}");
        crate::result::Z_EINVAL
    })
}

/// How long a read the program makes of its session waits for input, over the links the open dials:
/// what each endpoint's `tout` states ([`Checked::timeout_ms`]), as zenoh-pico's socket receive
/// waits (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `setsockopt(sock->_fd, SOL_SOCKET, SO_RCVTIMEO, (char *)&tv, sizeof(tv))`), and the build's time
/// where it states none. A session of several endpoints waits the least of theirs, no longer than
/// the one its link came up on states.
#[cfg(not(feature = "multi-thread"))]
#[derive(Clone, Copy, Default)]
pub(crate) struct ReadWait {
    /// The least an endpoint states.
    stated_ms: Option<u32>,
    /// Whether one states none.
    unstated: bool,
}

#[cfg(not(feature = "multi-thread"))]
impl ReadWait {
    /// Take the `tout` of one more endpoint dialled.
    pub(crate) fn and(&mut self, timeout_ms: Option<u32>) {
        match timeout_ms {
            Some(ms) => self.stated_ms = Some(self.stated_ms.map_or(ms, |least| least.min(ms))),
            None => self.unstated = true,
        }
    }

    /// The wait in milliseconds, `unstated_ms` the build's.
    pub(crate) fn ms(self, unstated_ms: u32) -> u32 {
        match self.stated_ms {
            Some(ms) if self.unstated => ms.min(unstated_ms),
            Some(ms) => ms,
            None => unstated_ms,
        }
    }
}

/// Whether the transport `endpoint`, of which `view` is the reading, states for its secure link names
/// one the build has, or the code it is refused with
/// ([`crate::tls_config::LocatorTls::link_locator`]).
// Out of line: the endpoint's keys and the locator they name are read into values of their own,
// which the judgement of an endpoint that states none would hold room for.
#[cfg(feature = "link-tls-psk")]
#[inline(never)]
fn transport_named(endpoint: &str, view: &EndpointView<'_>) -> Result<(), crate::result::ZResult> {
    crate::tls_config::LocatorTls::read_in(endpoint, view, &mut core::mem::MaybeUninit::uninit())
        .link_locator(&mut LocatorText::new())
        .map(|_| ())
}

/// Whether this build has a link for `scheme`, as zenoh-pico's build has one for each link its
/// switches compile in and answers any other scheme `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` before
/// it opens anything (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_open_link(`, whose
/// last arm is `ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;`). The cooperative engine dials and
/// listens on `tcp/` with pico's TCP link (`link-tcp`, `Z_FEATURE_LINK_TCP`); `udp/` with
/// pico's unicast UDP link (`link-udp`, `Z_FEATURE_LINK_UDP_UNICAST`), `tls/` with its secure
/// channel (`link-tls`, which Mbed TLS or rustls provides), `serial/` with the host's ttys
/// (`transport-link-serial`),
/// `unixpipe/`, which pico has no link for, with the host's named FIFOs
/// (`transport-link-unixpipe`, on Linux, Android and macOS; inert on a host with none), `ws/` with WebSocket links over the host's TCP
/// (`transport-link-ws`), and `quic/`, which pico has no link for either, with the host's QUIC
/// connections (`transport-link-quic`). A group is no unicast endpoint and is not judged here.
fn link_built(scheme: Scheme) -> bool {
    match scheme {
        Scheme::Tcp => cfg!(feature = "link-tcp"),
        Scheme::Udp => cfg!(feature = "link-udp"),
        Scheme::Tls => cfg!(feature = "link-tls"),
        Scheme::Serial => cfg!(feature = "transport-link-serial"),
        Scheme::Ws => cfg!(feature = "transport-link-ws"),
        Scheme::Quic => cfg!(feature = "transport-link-quic"),
        Scheme::Unixpipe => cfg!(all(feature = "transport-link-unixpipe", unix)),
        Scheme::Unnamed | Scheme::Other | Scheme::UnixsockStream | Scheme::Vsock | Scheme::Reth => {
            false
        }
        // wz's own name of the link of QUIC datagrams, a tag where another crate of the build
        // carries that link (`wz_core_quic_datagram`), which no switch of this library carries.
        #[cfg(wz_core_quic_datagram)]
        Scheme::QuicDatagram => false,
        // wz's own DTLS link (`link-dtls`), a tag where a crate of the build carries that link
        // (`wz_core_dtls`) and this library may not.
        #[cfg(wz_core_dtls)]
        Scheme::Dtls => cfg!(feature = "link-dtls"),
    }
}

/// [`checked`] of an endpoint asked for as a locator to dial, as the tests of the reading ask it.
#[cfg(test)]
pub(crate) fn checked_endpoint(endpoint: &str) -> Result<(), crate::result::ZResult> {
    checked(endpoint, Side::Dial).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    #[cfg(feature = "link-tls-psk")]
    use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
    #[cfg(feature = "link-tcp")]
    use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    use crate::result::{
        ZResult, Z_ERR_CONFIG_LOCATOR_INVALID, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN, Z_ERR_GENERIC,
    };
    use wz_session_core::caps::MAX_LOCATOR_LEN;
    use wz_session_core::locator_grammar::split_once_byte as cut;
    use wz_session_core::locator_grammar::PairRule;

    /// Whether the build reads a config by zenoh-pico's rule, which refuses a word with no `=` and
    /// takes a key's last value, rather than by zenoh's.
    fn picos_rule() -> bool {
        PairRule::OF_THE_BUILD.is_pico()
    }

    /// The listen locator's side, a port of 0 taken where `port_zero` holds, of an open that
    /// listens on no unicast `udp/` endpoint. The tests that read it read `tcp/` locators.
    #[cfg(feature = "link-tcp")]
    fn listening(port_zero: bool) -> Side {
        Side::Listen {
            port_zero,
            udp: false,
        }
    }

    /// [`super::checked`] of `endpoint` for `side`, its row's text left out.
    fn checked(endpoint: &str, side: Side) -> Result<(), ZResult> {
        super::checked(endpoint, side).map(|_| ())
    }

    /// The check's answer to an endpoint pico's reading refuses with `code`: that code under
    /// pico's rule, and the endpoint taken under zenoh's, which reads no form into a key.
    fn by_picos_rule(code: ZResult) -> Result<(), ZResult> {
        if picos_rule() {
            Err(code)
        } else {
            Ok(())
        }
    }

    /// The door and the engine take the same listen locators, a port written behind white space or
    /// a `+` among them where the build reads by zenoh-pico's rule, as its `strtoul` reads one
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `unsigned long port_val = strtoul(port, &endptr, 10);`). Turned red by an engine that reads
    /// a socket address's port apart from the door (`locator_text`'s `socket_addr` without
    /// `EndpointView::address_parts`), which refuses at the open what the door took.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn the_door_and_the_engine_take_a_listeners_port_alike() {
        for text in [
            "tcp/127.0.0.1:7447",
            "tcp/127.0.0.1: 7447",
            "tcp/127.0.0.1:+7447",
            "tcp/[::1]:\t7447",
            "tcp/127.0.0.1: 0",
            "tcp/127.0.0.1:7447 ",
        ] {
            let door = checked(text, listening(false)).is_ok();
            let engine = wz_capi_coop::locator_text::parse_listen_locator(text).is_ok();
            assert_eq!(door, engine, "{text:?}");
        }
        assert_eq!(
            checked("tcp/127.0.0.1: 7447", listening(false)).is_ok(),
            picos_rule()
        );
    }

    /// The text the engine is handed of `written`: its row's.
    fn handed(written: &str) -> String {
        let mut row = wz_session_core::locator_directory::LocatorText::new();
        assert!(wz_capi_coop::open_source::row_text_into(written, &mut row));
        row.as_str().to_owned()
    }

    /// An endpoint is handed to the engine as it is written, a key its link does not read left in
    /// it for the open to judge, on every scheme. Turned red by a text cut at such a key.
    #[test]
    fn an_endpoint_is_handed_as_it_is_written() {
        for written in [
            "tcp/127.0.0.1:9000",
            "tcp/127.0.0.1:9000?rel=1#iface=lo",
            "tcp/127.0.0.1:9000#other=lo;tout=5",
            "tcp/127.0.0.1:9000#tout=5;other=lo",
            "udp/127.0.0.1:9000#join=1;tout=5;iface=a=b",
            "ws/127.0.0.1:9000#path=x;tout=5",
            "serial//dev/ttyS0#baudrate=9600;exclusive=false",
            "tls/127.0.0.1:9000#iface=lo;so_rcvbuf=1",
            "quic/127.0.0.1:9000#path=x",
        ] {
            assert_eq!(handed(written), written);
        }
    }

    /// A config pico's reading cannot read is refused as pico refuses it, and handed to the
    /// engine as written, for the engine to refuse by name. Turned red by a malformed config taken,
    /// or one cut before the engine reads it.
    #[test]
    fn a_malformed_config_is_refused() {
        for malformed in ["tcp/127.0.0.1:9000#iface", "tcp/127.0.0.1:9000#tout"] {
            let expected = if cfg!(feature = "link-tcp") {
                by_picos_rule(Z_ERR_CONFIG_LOCATOR_INVALID)
            } else {
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
            };
            assert_eq!(checked_endpoint(malformed), expected, "{malformed}");
            assert_eq!(handed(malformed), malformed);
        }
    }

    /// A `tls/` or a `ws/` endpoint is taken with the keys its link reads, and refused as pico
    /// refuses it where a word of its config has no `=`, whatever stands before the word. Turned
    /// red by a word taken after a key the link does not read.
    #[test]
    fn a_word_with_no_value_refuses_the_endpoint_of_every_link() {
        let tls = [
            "root_ca_certificate=/ca.pem;verify_name_on_connect=0",
            "enable_mtls=1;garbage",
            "iface=lo;garbage",
        ];
        let ws = ["tout=5", "tout", "path=x;tout"];
        for (built, scheme, [taken, first, second]) in [
            (cfg!(feature = "link-tls"), "tls", tls),
            (cfg!(feature = "transport-link-ws"), "ws", ws),
        ] {
            if !built {
                continue;
            }
            let check =
                |config: &str| checked_endpoint(&format!("{scheme}/127.0.0.1:9000#{config}"));
            assert_eq!(check(taken), Ok(()), "{scheme}: {taken}");
            for word in [first, second] {
                let expected = by_picos_rule(Z_ERR_CONFIG_LOCATOR_INVALID);
                assert_eq!(check(word), expected, "{scheme}: {word}");
            }
        }
    }

    /// A `dtls/` endpoint is handed to the engine without the pre-shared key the open reads apart, and
    /// refused as a `tls/` one is where a word has no `=`. Turned red by a `dtls/` endpoint handed
    /// over as written, which the engine refuses for its key, or by one cut at its config.
    #[cfg(feature = "link-dtls")]
    #[test]
    fn a_dtls_endpoint_is_handed_over_as_its_locator() {
        for (written, expected) in [
            (
                "dtls/127.0.0.1:9000#psk=000102030405060708090a0b0c0d0e0f;psk_identity=n",
                "dtls/127.0.0.1:9000",
            ),
            (
                "dtls/[::1]:9000?rel=0#psk_identity=n",
                "dtls/[::1]:9000?rel=0",
            ),
            (
                "dtls/127.0.0.1:9000#psk_identity=n;batch_size=1024",
                "dtls/127.0.0.1:9000#batch_size=1024",
            ),
            ("dtls/127.0.0.1:9000", "dtls/127.0.0.1:9000"),
        ] {
            assert_eq!(handed(written), expected, "{written}");
            assert_eq!(checked_endpoint(written), Ok(()), "{written}");
        }
        assert_eq!(
            checked_endpoint("dtls/127.0.0.1:9000#psk_identity=n;garbage"),
            by_picos_rule(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
    }

    /// A `tls/` endpoint whose transport is `dtls` or `tls` is taken, its row being the `dtls/`
    /// locator of its address or its text less its material (`wz_capi_coop`'s `row_text_into`), and any
    /// other transport, or `tls` on a `dtls/` locator, is a value pico's config refuses. Turned red
    /// by a transport read off the scheme alone, or one the check passes that names no link.
    #[cfg(feature = "link-dtls")]
    #[test]
    fn a_tls_endpoint_names_its_link_by_its_transport() {
        for taken in [
            "tls/127.0.0.1:9000#psk=000102030405060708090a0b0c0d0e0f;psk_identity=n;transport=dtls",
            "tls/[::1]:9000?rel=0#transport=dtls;psk_identity=n",
            "tls/127.0.0.1:9000#transport=tls;psk_identity=n",
            "dtls/127.0.0.1:9000#transport=dtls",
        ] {
            assert_eq!(checked_endpoint(taken), Ok(()), "{taken}");
        }
        for refused in [
            "tls/127.0.0.1:9000#transport=quic",
            "tls/127.0.0.1:9000#transport=",
            "dtls/127.0.0.1:9000#transport=tls",
        ] {
            assert_eq!(
                checked_endpoint(refused),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{refused}"
            );
        }
    }

    /// Without the `dtls/` link a `tls/` endpoint whose transport is `dtls` names a link the
    /// build has none of, as a `dtls/` endpoint does, while `tls` is the stream it has and any
    /// other transport is refused. Turned red by a build that dials such an endpoint as a stream.
    #[cfg(all(feature = "link-tls-psk", not(feature = "link-dtls")))]
    #[test]
    fn without_the_dtls_link_a_tls_endpoint_of_the_dtls_transport_is_no_link_of_the_build() {
        assert_eq!(
            checked_endpoint("tls/127.0.0.1:9000#transport=dtls"),
            Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        );
        assert_eq!(checked_endpoint("tls/127.0.0.1:9000#transport=tls"), Ok(()));
        assert_eq!(
            checked_endpoint("tls/127.0.0.1:9000#transport=quic"),
            Err(Z_ERR_CONFIG_INVALID_VALUE)
        );
    }

    /// The text the engine is handed is held to the build's `MAX_LOCATOR_LEN`: a text at the bound
    /// taken, and one past it refused, its metadata and its config counted. Turned red by a bound
    /// not read, or read on the locator alone.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_handed_text_past_the_bound_is_refused() {
        let host = "h".repeat(MAX_LOCATOR_LEN - "tcp/:9000".len());
        let at_bound = format!("tcp/{host}:9000");
        assert_eq!(at_bound.len(), MAX_LOCATOR_LEN);
        assert_eq!(checked_endpoint(&at_bound), Ok(()));
        assert_eq!(
            checked_endpoint(&format!("{at_bound}#iface=lo")),
            Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(
            checked_endpoint(&format!("tcp/{host}h:9000")),
            Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(
            checked_endpoint(&format!("{at_bound}?a=1")),
            Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
    }

    /// A `tls/` endpoint's material is no part of the text the bound holds: one whose paths are
    /// each as long as the bound is taken, on either side, and one whose locator is past it is
    /// refused however short its material is. Turned red by a bound read on the text with its
    /// material, or not read on a text that has some.
    #[cfg(feature = "link-tls")]
    #[test]
    fn the_material_of_a_tls_text_is_no_part_of_what_the_bound_holds() {
        let path = "d".repeat(MAX_LOCATOR_LEN);
        let long = format!(
            "tls/127.0.0.1:9000#root_ca_certificate={path};enable_mtls=1;\
             connect_private_key={path};connect_certificate={path};verify_name_on_connect=0"
        );
        let listen = Side::Listen {
            port_zero: false,
            udp: false,
        };
        for side in [Side::Dial, Side::Peer, listen] {
            assert_eq!(checked(&long, side), Ok(()), "{side:?}");
        }
        let host = "h".repeat(MAX_LOCATOR_LEN);
        assert_eq!(
            checked_endpoint(&format!("tls/{host}:9000#enable_mtls=1")),
            Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
    }

    /// An endpoint's text is cut at the first of each separator, a value keeping an `=` of its
    /// own, and a text with no scheme names none.
    #[test]
    fn an_endpoint_is_cut_at_its_first_separators() {
        assert_eq!(cut("a#b#c", b'#'), Some(("a", "b#c")));
        assert_eq!(cut("#", b'#'), Some(("", "")));
        assert_eq!(cut("abc", b'#'), None);
        // Characters of more than one byte on either side of the cut are kept whole.
        assert_eq!(cut("\u{e9}#\u{fc}x", b'#'), Some(("\u{e9}", "\u{fc}x")));
        assert_eq!(cut("\u{e9}#", b'#'), Some(("\u{e9}", "")));
        assert_eq!(cut("\u{e9}\u{fc}", b'#'), None);
        assert_eq!(read_endpoint("tcp/127.0.0.1:9000").scheme, Scheme::Tcp);
        assert_eq!(read_endpoint("no-scheme").scheme, Scheme::Unnamed);
    }

    /// A text with no config and no metadata is handed where it lies, and refused past the bound
    /// as a text with a config is. Turned red by a plain text copied, or one past the bound let
    /// through.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_plain_text_is_handed_where_it_lies_up_to_the_bound() {
        let written = "tcp/127.0.0.1:9000";
        assert!(core::ptr::eq(handed(written), written));
        assert_eq!(checked_endpoint(written), Ok(()));
        let host = "h".repeat(MAX_LOCATOR_LEN);
        let long = format!("tcp/{host}:9000");
        assert_eq!(checked_endpoint(&long), Err(Z_ERR_SYSTEM_OUT_OF_MEMORY));
    }

    /// A scheme this build has no link for is refused before anything is opened, as zenoh-pico
    /// refuses one its switches left out; one it has goes on to the reading of its config. Turned red
    /// by a scheme judged built that no link of the build opens, or by a built one refused.
    #[test]
    fn a_scheme_without_a_link_in_this_build_is_unknown() {
        for unknown in [
            "vsock/2:7447",
            "reth/eth0",
            "tlsx/127.0.0.1:7447",
            "vsock/2:7447#x",
        ] {
            assert_eq!(
                checked_endpoint(unknown),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{unknown}"
            );
        }
        // pico reads the metadata before it looks for a link, and no config of a scheme it has
        // no parser for (`vendor/zenoh-pico/src/link/endpoint.c` @
        // `z_result_t _z_endpoint_from_string(`).
        assert_eq!(
            checked_endpoint("vsock/2:7447?rel"),
            Err(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
        for (endpoint, built) in [
            ("tcp/127.0.0.1:7447", cfg!(feature = "link-tcp")),
            ("udp/127.0.0.1:7447", cfg!(feature = "link-udp")),
            ("tls/127.0.0.1:7447", cfg!(feature = "link-tls")),
            (
                "serial//dev/ttyS0#baudrate=9600",
                cfg!(feature = "transport-link-serial"),
            ),
            ("ws/127.0.0.1:7447", cfg!(feature = "transport-link-ws")),
            ("quic/127.0.0.1:7447", cfg!(feature = "transport-link-quic")),
            ("dtls/127.0.0.1:7447", cfg!(feature = "link-dtls")),
            (
                "unixpipe//tmp/wz-pipe#file_mask=384",
                cfg!(all(feature = "transport-link-unixpipe", unix)),
            ),
        ] {
            let expected = if built {
                Ok(())
            } else {
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
            };
            assert_eq!(checked_endpoint(endpoint), expected, "{endpoint}");
        }
    }

    /// A text with no scheme or no address is refused as pico's reading refuses it, before a link is
    /// looked for and whatever its length and side; a scheme's name that ends past the locator is
    /// one no link has. Turned red by such a text handed to the engine, which refuses the whole
    /// open for one past a row.
    #[test]
    fn a_text_with_no_scheme_or_no_address_is_no_endpoint() {
        let long = "x".repeat(MAX_LOCATOR_LEN + 1);
        for side in [Side::Dial, Side::Peer] {
            for unread in [
                "",
                "/",
                "no-scheme",
                "/127.0.0.1:7447",
                "tcp/",
                "vsock/#x=1",
                &long,
            ] {
                assert_eq!(
                    checked(unread, side),
                    Err(Z_ERR_CONFIG_LOCATOR_INVALID),
                    "{unread:?}"
                );
            }
            assert_eq!(
                checked("tcp#a/b", side),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
            );
        }
    }

    /// An endpoint of a link zenoh-pico has none of is judged for its length as any other. Turned
    /// red by one past a row handed to the engine.
    #[test]
    fn an_endpoint_of_a_link_pico_has_none_of_is_held_to_the_bound() {
        let past = "x".repeat(MAX_LOCATOR_LEN);
        for (scheme, built) in [
            ("quic", cfg!(feature = "transport-link-quic")),
            (
                "unixpipe",
                cfg!(all(feature = "transport-link-unixpipe", unix)),
            ),
        ] {
            let expected = if built {
                crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
            } else {
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
            };
            assert_eq!(
                checked_endpoint(&format!("{scheme}/{past}")),
                Err(expected),
                "{scheme}"
            );
        }
    }

    /// The door takes an address where the engine's dial reads its host and port, by the one cut of
    /// them, and a port of 0 only to listen on and only where the session lets the system choose
    /// it. A text it refuses is refused by the code of what is wrong with it: the host that no
    /// resolver finds, or the text that states no host or no port. Turned red by an address the
    /// door takes and the dial refuses, or the other way, or by a port of 0 taken for a dial.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn the_door_takes_the_address_the_dial_reads() {
        for (written, refused) in [
            ("tcp/127.0.0.1:9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/[::1]:9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/h: 9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/h:+9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/h:-9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/h:65536", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/h", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/:9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/[]:9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/[::zz]:9000", Z_ERR_GENERIC),
            ("tcp/a/b:9000", Z_ERR_GENERIC),
            ("tcp/[h]:9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/[h:1]:9000", Z_ERR_GENERIC),
            ("tcp/[::1:9000", Z_ERR_GENERIC),
            ("tcp/::1:9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/127.0.0.256:9000", Z_ERR_GENERIC),
            ("tcp/127.1:9000", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/h:0", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            ("tcp/h: 0", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
        ] {
            let dialled = wz_capi_coop::locator_text::read_dial_host(written).is_ok();
            let expected = if dialled { Ok(()) } else { Err(refused) };
            assert_eq!(checked_endpoint(written), expected, "{written}");
        }
        assert_eq!(checked_endpoint("tcp/h: 9000").is_ok(), picos_rule());
        let any = "tcp/127.0.0.1:0";
        assert_eq!(checked(any, listening(true)), Ok(()));
        for refused in [(any, false), ("tcp/127.0.0.1: 0", true)] {
            assert_eq!(
                checked(refused.0, listening(refused.1)),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{refused:?}"
            );
        }
    }

    /// A `tcp/` endpoint's `tout` that is no whole number, or one past 32 bits, is refused on either
    /// side, and the text `strtoul` reads whole is taken. Turned red by a value taken unread.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_link_timeout_that_is_no_number_is_refused() {
        let judged = |value: &str, side| checked(&format!("tcp/h:9000#tout={value}"), side);
        for side in [Side::Dial, Side::Peer, listening(false)] {
            for taken in ["1", "400", " 400", "+400", "0400", "4294967295"] {
                assert_eq!(judged(taken, side), Ok(()), "{taken:?} {side:?}");
            }
            for refused in [
                "250ms",
                "abc",
                "-1",
                "4294967296",
                "5=6",
                "400 ",
                "5;tout=x",
            ] {
                assert_eq!(
                    judged(refused, side),
                    by_picos_rule(crate::result::Z_EINVAL),
                    "{refused:?} {side:?}"
                );
            }
        }
        // The last one written is the one read.
        assert_eq!(judged("x;tout=5", Side::Dial), Ok(()));
    }

    /// A `tout` of no end is refused of a dial whose session the program reads itself, and taken
    /// where a thread of the library reads it, or where zenoh-pico's link does not wait by it: a
    /// listener, and a peer added beside one. The two are compared by the cell
    /// `z_open 0 scene-endless-link-timeout`. Turned red by a session whose read never returns, or
    /// by a refusal of one that is read all the same.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn an_endless_link_timeout_is_refused_where_the_program_reads() {
        for value in ["0", "", "-0"] {
            let endpoint = format!("tcp/h:9000#tout={value}");
            let of_a_dial = if cfg!(feature = "multi-thread") {
                Ok(())
            } else {
                by_picos_rule(crate::result::Z_EINVAL)
            };
            assert_eq!(checked(&endpoint, Side::Dial), of_a_dial, "{value:?}");
            assert_eq!(checked(&endpoint, Side::Peer), Ok(()), "{value:?}");
            assert_eq!(checked(&endpoint, listening(false)), Ok(()), "{value:?}");
        }
    }

    /// A read waits as long as the endpoint of its link states, and the build's time where it
    /// states none; of several endpoints, the least. A scheme whose link reads no `tout` states
    /// none. Turned red by a value left unread, the first of two, or the longest of several.
    #[cfg(all(not(feature = "multi-thread"), feature = "link-tcp"))]
    #[test]
    fn a_read_waits_as_long_as_its_endpoint_states() {
        let stated = |of_picos: u32| if picos_rule() { of_picos } else { 100 };
        for (endpoints, wait) in [
            (&[][..], 100),
            (&["tcp/h:1"][..], 100),
            (&["tcp/h:1#tout=400"][..], stated(400)),
            (&["tcp/h:1#tout=20"][..], stated(20)),
            (&["tcp/h:1#tout=5;tout=400"][..], stated(400)),
            (&["tcp/h:1#tout=400", "tcp/h:2#tout=300"][..], stated(300)),
            (&["tcp/h:1#tout=400", "tcp/h:2"][..], 100),
            (&["tcp/h:1", "tcp/h:2#tout=20"][..], stated(20)),
        ] {
            let mut waits = super::ReadWait::default();
            for endpoint in endpoints {
                let taken = super::checked(endpoint, Side::Dial).expect("a dial it takes");
                waits.and(taken.timeout_ms);
            }
            assert_eq!(waits.ms(100), wait, "{endpoints:?}");
        }
        let of = |scheme| super::stated_timeout(scheme, "h:1#tout=7");
        for read in [Scheme::Tcp, Scheme::Udp, Scheme::Ws] {
            assert_eq!(of(read), Ok(picos_rule().then_some(7)), "{read:?}");
        }
        assert_eq!(of(Scheme::Tls), Ok(None));
    }

    /// A connect locator beside a listener is one pico's socket path takes: a `tcp/` or a `tls/`
    /// one its build has a link for, every other scheme refused as one it has no link for, and a
    /// config its reading refuses answered with the reading's code, the metadata's with the
    /// locator's. Turned red by a peer dialled over a link pico's socket path has no arm for, or a
    /// config refused with the link path's code.
    #[test]
    fn a_connect_locator_beside_a_listener_is_one_picos_socket_path_takes() {
        assert_eq!(
            checked("tcp/127.0.0.1:7447", Side::Peer),
            if cfg!(feature = "link-tcp") {
                Ok(())
            } else {
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
            }
        );
        for other in ["udp/127.0.0.1:7447", "ws/127.0.0.1:7447", "vsock/2:7447"] {
            assert_eq!(
                checked(other, Side::Peer),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{other}"
            );
        }
        #[cfg(feature = "link-tcp")]
        {
            assert_eq!(
                checked("tcp/127.0.0.1:7447#tout", Side::Peer),
                by_picos_rule(crate::result::Z_ERR_CONFIG_INVALID_VALUE)
            );
            assert_eq!(
                checked("tcp/127.0.0.1:7447?rel#tout=5", Side::Peer),
                Err(Z_ERR_CONFIG_LOCATOR_INVALID)
            );
        }
    }

    /// A unicast `udp/` endpoint to listen on names no link where the open has no listener for one,
    /// as zenoh-pico's listen has none, after the reading, which refuses first; it is taken where
    /// wz's udp listener or the program's transport listens on it. The CONTROL is the same endpoint
    /// dialled, which pico's unicast UDP link opens. Turned red by a `udp/` listen handed to links
    /// that have no listener for it, which answer it as a link they could not open.
    #[cfg(feature = "link-udp")]
    #[test]
    fn a_udp_endpoint_to_listen_on_names_no_link_where_nothing_listens_on_one() {
        let udp = "udp/127.0.0.1:7447";
        let listen = |carried| Side::Listen {
            port_zero: false,
            udp: carried,
        };
        let nothing_listens = if cfg!(feature = "udp-listen") {
            Ok(())
        } else {
            Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        };
        assert_eq!(checked(udp, listen(false)), nothing_listens);
        assert_eq!(checked(udp, listen(true)), Ok(()));
        assert_eq!(
            checked("udp/127.0.0.1:7447?rel#tout=5", listen(false)),
            Err(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
        assert_eq!(checked_endpoint(udp), Ok(()), "CONTROL: a dial");
    }

    /// A host that is neither an address nor a name is answered as pico answers its resolver's
    /// refusal of it, by the scheme and the side: the generic code where the link is made over the
    /// address, a failed open for a `tls/` link, which looks its host up as it opens, and the
    /// scheme's code for a scheme pico's listen or its socket path has no arm for. The CONTROL
    /// of each is the same host with a port of 0, which names no link anywhere. Turned red by one
    /// code for every address refused, or by a scheme answered as another's.
    #[test]
    fn a_host_no_resolver_finds_is_answered_as_picos_link_of_the_scheme_answers_it() {
        use crate::result::Z_ERR_TRANSPORT_OPEN_FAILED;
        const NO_LINK: ZResult = Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;
        let listen = Side::Listen {
            port_zero: false,
            udp: true,
        };
        for (scheme, [dial, listened, peer]) in [
            ("tcp", [Z_ERR_GENERIC; 3]),
            (
                "tls",
                [
                    Z_ERR_TRANSPORT_OPEN_FAILED,
                    Z_ERR_TRANSPORT_OPEN_FAILED,
                    Z_ERR_GENERIC,
                ],
            ),
            ("udp", [Z_ERR_GENERIC, NO_LINK, NO_LINK]),
            ("ws", [Z_ERR_GENERIC, NO_LINK, NO_LINK]),
        ] {
            let built = link_built(read_endpoint(&format!("{scheme}/h:1")).scheme);
            for host in ["[::zz]", "[::1", "127.0.0.256"] {
                for (side, code) in [(Side::Dial, dial), (listen, listened), (Side::Peer, peer)] {
                    let code = if built { code } else { NO_LINK };
                    let text = format!("{scheme}/{host}:7447");
                    assert_eq!(checked(&text, side), Err(code), "{text} {side:?}");
                    let text = format!("{scheme}/{host}:0");
                    assert_eq!(
                        checked(&text, side),
                        Err(NO_LINK),
                        "CONTROL: {text} {side:?}"
                    );
                }
            }
        }
    }

    /// The address of a group to join is judged as pico's multicast link judges it: the generic code
    /// for a host no resolver finds, and no link for one with no host or no port, whichever stack
    /// carries the group; a port of 0 names no link on the sockets and is the program's stack's to
    /// give over its transport. The CONTROLS are a group either family names, and one over raw
    /// Ethernet, whose address is no host's. Turned red by a group left to the join, which answers
    /// every one of them as a link that did not open.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn a_groups_address_is_judged_as_picos_multicast_link_judges_it() {
        for taken in [
            "udp/224.0.0.224:7447#iface=lo",
            "udp/[ff02::1]:7447#iface=lo",
            "reth/02:00:00:00:00:01",
        ] {
            for programs in [false, true] {
                assert_eq!(
                    group_judged(taken, programs),
                    Ok(()),
                    "CONTROL: {taken}, the program's {programs}"
                );
            }
        }
        for (refused, code) in [
            ("udp/[::zz]:7447#iface=lo", Z_ERR_GENERIC),
            ("udp/224.0.0.256:7447#iface=lo", Z_ERR_GENERIC),
            (
                "udp/224.0.0.224#iface=lo",
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
            ("udp/:7447#iface=lo", Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
        ] {
            for programs in [false, true] {
                assert_eq!(
                    group_judged(refused, programs),
                    Err(code),
                    "{refused}, the program's {programs}"
                );
            }
        }
        let unnamed = "udp/224.0.0.224:0#iface=lo";
        assert_eq!(
            group_judged(unnamed, false),
            Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        );
        assert_eq!(group_judged(unnamed, true), Ok(()), "its stack gives one");
    }

    /// An address pico's validators refuse names no link, for a dial and for a listener: a port of
    /// 0, none, one past 65535, or an empty host, after the reading, which refuses first. A
    /// listener on a port of 0 written as digits is taken under `listen-port-zero` on. Turned red
    /// by an address handed to the engine, which answers it as a dial that failed, or by a port of
    /// 0 taken at the policy's default.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn an_address_picos_validators_refuse_names_no_link() {
        for refused in [
            "tcp/127.0.0.1:0",
            "tcp/127.0.0.1",
            "tcp/127.0.0.1:65536",
            "tcp/:7447",
            "tcp/[]:7447",
        ] {
            for side in [Side::Dial, Side::Peer, listening(false), listening(true)] {
                let any_port = side == listening(true) && refused == "tcp/127.0.0.1:0";
                assert_eq!(
                    checked(refused, side).err(),
                    (!any_port).then_some(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                    "{refused} {side:?}"
                );
            }
        }
        assert_eq!(checked("tcp/127.0.0.1:0", listening(true)), Ok(()));
        assert_eq!(
            checked_endpoint("tcp/127.0.0.1:0"),
            Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            "a dial is not read by the policy"
        );
        for refused in ["tcp/127.0.0.1", "tcp/:7447", "tcp/127.0.0.1:+0"] {
            assert_eq!(
                checked(refused, listening(true)),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{refused}"
            );
        }
        for taken in [
            "tcp/127.0.0.1:7447",
            "tcp/[127.0.0.1]:7447",
            "tcp/[localhost]:7447",
            "tcp/[::1]:7447",
            "tcp/::1:7447",
            "tcp/127.1:7447",
            "tcp/0x7f.1:7447",
        ] {
            for side in [Side::Dial, Side::Peer, listening(false)] {
                assert_eq!(checked(taken, side), Ok(()), "CONTROL: {taken} {side:?}");
            }
        }
        // pico's reading refuses the config before its validators read the port; zenoh's takes
        // the config, and the port is refused.
        assert_eq!(
            checked_endpoint("tcp/127.0.0.1:0#tout"),
            Err(if picos_rule() {
                Z_ERR_CONFIG_LOCATOR_INVALID
            } else {
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
            })
        );
    }
}
