// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What this ABI makes of an endpoint's text, `<protocol>/<address>[?metadata][#config]`, as
//! zenoh-pico's link for its scheme reads it (`wz_session_core::endpoint::LinkConfig`): the text a
//! session of the cooperative engine dials or listens on, and the text pico reports a group's
//! link by, each put into its sink ([`PieceSink`]).

use wz_session_core::endpoint::{read_endpoint, PicoAddress, Scheme};
use wz_session_core::text_out::PieceOut;

/// Where the text pico keeps of an endpoint (`LinkConfig::text`) is put, a piece at a time.
pub(crate) enum PieceSink<'s, 't> {
    /// Into the locator text a session is handed, which takes no piece once one did not fit:
    /// `fits` is whether every piece so far did.
    Kept {
        kept: &'s mut wz_session_core::locator_directory::LocatorText,
        fits: bool,
    },
    /// Into the text a link is reported by, which counts what it refuses itself.
    #[cfg(feature = "connectivity")]
    Lent(&'s mut wz_session_core::text_out::SliceText<'t>),
    /// Never made: it holds the reported text's lifetime in a build that reports no link.
    #[cfg(not(feature = "connectivity"))]
    #[allow(dead_code)]
    Never(core::convert::Infallible, core::marker::PhantomData<&'t ()>),
    /// Into nothing, its bytes counted.
    #[cfg(test)]
    Counted(usize),
}

impl PieceOut for PieceSink<'_, '_> {
    /// `piece` put after the pieces before it. Out of line: the text is put a piece at a time, and
    /// each piece of each pair would carry the sink's choice and its put of its own.
    #[inline(never)]
    fn put(&mut self, piece: &str) {
        match self {
            Self::Kept { kept, fits } => *fits = *fits && keep_piece(kept, piece),
            #[cfg(feature = "connectivity")]
            Self::Lent(out) => wz_session_core::text_out::TextOut::push_str(*out, piece),
            #[cfg(not(feature = "connectivity"))]
            Self::Never(never, _) => match *never {},
            #[cfg(test)]
            Self::Counted(len) => *len = len.saturating_add(piece.len()),
        }
    }
}

/// Whether a unicast endpoint the program wrote can be handed to a session of the cooperative
/// engine as pico reads it ([`engine_text`]): a scheme this build has no link for is refused
/// first, with pico's `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` ([`link_built`]), a config or a
/// metadata pico's reading refuses with `_Z_ERR_CONFIG_LOCATOR_INVALID`, the code its open and its
/// listen answer for any endpoint their reading refuses (`vendor/zenoh-pico/src/link/link.c` @
/// `ret = _Z_ERR_CONFIG_LOCATOR_INVALID;`), and a kept text past the build's `MAX_LOCATOR_LEN`, the bound
/// every locator text of a session is held to, with pico's `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, what its
/// reading of a config answers when it has no memory to hold a value in
/// (`vendor/zenoh-pico/src/protocol/config.c` @ `ret = _Z_ERR_SYSTEM_OUT_OF_MEMORY;`). Judged
/// before anything is opened, by the reading the engine's text is made by ([`kept_text`]), into a
/// locator text of the stack that is let go of here.
// Out of line: an open judges each endpoint it was handed through it, and each judgement
// inlined carried the reading of the scheme and the locator text of its own.
#[inline(never)]
///
/// An address pico's validators of a `tcp/`, `tls/`, `ws/` or `udp/` link refuse
/// (`wz_session_core::endpoint::EndpointView::pico_address`) names no link of the side either,
/// `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` as pico's open and listen answer it
/// (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;`), a port of
/// 0 among them: a listen locator takes one under `listen-port-zero` on
/// ([`checked_listen_endpoint`]).
pub(crate) fn checked_endpoint(endpoint: &str) -> Result<(), crate::result::ZResult> {
    checked(endpoint, false)
}

/// Whether a listen locator can be handed to the engine, as [`checked_endpoint`] reads one, a
/// port of 0 taken where the session's `listen-port-zero` is on (`port_zero`), as zenoh binds a
/// port the system chooses.
pub(crate) fn checked_listen_endpoint(
    endpoint: &str,
    port_zero: bool,
) -> Result<(), crate::result::ZResult> {
    checked(endpoint, port_zero)
}

/// [`checked_endpoint`], a port of 0 taken where `port_zero` holds.
fn checked(endpoint: &str, port_zero: bool) -> Result<(), crate::result::ZResult> {
    let view = read_endpoint(endpoint);
    // A text with no scheme is the engine's to refuse, as an endpoint it cannot read. pico reads
    // the metadata of an endpoint of any scheme before it asks for a link, so an unread one is
    // refused as unread whether or not a link of the build takes the scheme.
    if view.scheme != Scheme::Unnamed && !link_built(view.scheme) {
        return Err(if view.metadata_unread() {
            crate::result::Z_ERR_CONFIG_LOCATOR_INVALID
        } else {
            crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
        });
    }
    kept_text(
        endpoint,
        &mut wz_session_core::locator_directory::LocatorText::new(),
    )?;
    if matches!(
        view.scheme,
        Scheme::Tcp | Scheme::Tls | Scheme::Ws | Scheme::Udp
    ) {
        match view.pico_address() {
            PicoAddress::Taken => {}
            PicoAddress::PortZero if port_zero => {}
            PicoAddress::PortZero | PicoAddress::Refused => {
                return Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
            }
        }
    }
    Ok(())
}

/// Whether a connect locator of a peer that listens can be added as a peer of the listen's
/// transport, as zenoh-pico adds it by its socket path, which reads the endpoint and takes a
/// `tcp/` or a `tls/` one alone (`vendor/zenoh-pico/src/link/link.c` @
/// `z_result_t _z_open_socket(`): every other scheme is
/// `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN`, and a refusal of its reading is answered with the
/// reading's own code, `_Z_ERR_CONFIG_INVALID_VALUE` for the config
/// (`vendor/zenoh-pico/src/protocol/config.c` @ `_Z_ERROR_LOG(_Z_ERR_CONFIG_INVALID_VALUE);`), where
/// the link path answers `_Z_ERR_CONFIG_LOCATOR_INVALID` ([`checked_endpoint`]).
pub(crate) fn checked_peer_endpoint(endpoint: &str) -> Result<(), crate::result::ZResult> {
    let view = read_endpoint(endpoint);
    match checked_endpoint(endpoint) {
        Err(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID) if !view.metadata_unread() => {
            Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE)
        }
        Err(code) => Err(code),
        Ok(()) if matches!(view.scheme, Scheme::Tcp | Scheme::Tls) => Ok(()),
        Ok(()) => Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
    }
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

/// The text a session of the cooperative engine dials or listens on for a unicast `endpoint` the
/// program wrote, as pico reads it: what pico's link reads stays for the engine, which carries it
/// out or refuses it; the metadata and the config keys past the first one pico's link does not
/// know are left out, as pico leaves them, so `tcp/127.0.0.1:7447#iface=lo` is dialled as
/// `tcp/127.0.0.1:7447`, which pico's TCP link binds to no interface either. A scheme whose
/// config this ABI does not read goes on as written, and one [`checked_endpoint`] refused is
/// handed over as written, for the engine to refuse by name.
///
/// The text is made in `kept`, a locator text of the caller's stack, the form of the row the
/// engine writes it into, so no text of an endpoint is a value of the heap. The reading the open
/// hands the engine, which reads each endpoint by it as it writes the endpoint's row
/// (`wz_capi_coop::open_source::EndpointReading`), and the one `zext_config_get_device_requires`
/// reads an endpoint by.
pub(crate) fn engine_text<'t>(
    endpoint: &'t str,
    kept: &'t mut wz_session_core::locator_directory::LocatorText,
) -> &'t str {
    kept_text(endpoint, kept).unwrap_or(endpoint)
}

/// What pico's link for the scheme of `endpoint` keeps of it, made in `kept`, or `endpoint`
/// itself for a scheme whose config this ABI does not read; refused as [`checked_endpoint`] says,
/// a kept text past `kept`'s room being one past `MAX_LOCATOR_LEN`. The one reading of an
/// endpoint the check before the open and the text the engine is handed both make: out of line and
/// generic over nothing, so they cannot read an endpoint differently and the code is one copy.
#[inline(never)]
fn kept_text<'a>(
    endpoint: &'a str,
    kept: &'a mut wz_session_core::locator_directory::LocatorText,
) -> Result<&'a str, crate::result::ZResult> {
    let view = read_endpoint(endpoint);
    // A `tls/` link's config is its TLS material, read with the session's into the session's
    // (`crate::tls_config`), so the engine is handed the locator alone, and with
    // `link-settings` the keys of its link the material's reading passed over (`TLS_LINK_KEYS`).
    #[cfg(feature = "link-tls")]
    if view.scheme == Scheme::Tls {
        let read = crate::tls_config::LocatorTls::read(endpoint);
        if read.is_malformed() {
            return Err(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID);
        }
        #[cfg(feature = "link-settings")]
        if read.link_values.iter().any(Option::is_some) {
            use wz_session_core::endpoint::{AddressText, ConfigText, EndpointText};
            let text = EndpointText {
                scheme: "",
                address: AddressText::Text(read.locator),
                metadata: "",
                config: ConfigText::Pairs {
                    separator: "#",
                    keys: &TLS_LINK_KEYS,
                    values: &read.link_values,
                },
            };
            let mut sink = PieceSink::Kept {
                kept: &mut *kept,
                fits: true,
            };
            text.write(&mut sink);
            return if matches!(sink, PieceSink::Kept { fits: true, .. }) {
                Ok(kept.as_str())
            } else {
                Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
            };
        }
        return if read.locator.len() <= kept.capacity() {
            Ok(read.locator)
        } else {
            Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        };
    }
    // A `dtls/` link's config is its pre-shared key, read with the `tls/` links' material
    // (`crate::tls_config`), so the engine is handed the locator alone.
    #[cfg(feature = "link-dtls")]
    if view.scheme == Scheme::Dtls {
        let read = crate::tls_config::LocatorTls::read(endpoint);
        if read.is_malformed() {
            return Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE);
        }
        return if read.locator.len() <= kept.capacity() {
            Ok(read.locator)
        } else {
            Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        };
    }
    let Some(keys) = link_keys(view.scheme) else {
        return Ok(endpoint);
    };
    keep(endpoint, view, keys, kept)
}

/// What a link of `keys` keeps of `endpoint`, read as `view`, made in `kept`: refused as
/// [`checked_endpoint`] says. The reading of a unicast endpoint ([`kept_text`]) and of a group's
/// ([`group_text`]) alike.
fn keep<'a>(
    endpoint: &'a str,
    view: wz_session_core::endpoint::EndpointView<'a>,
    keys: &'static [&'static str],
    kept: &'a mut wz_session_core::locator_directory::LocatorText,
) -> Result<&'a str, crate::result::ZResult> {
    let read = view.link_config(keys);
    if read.is_malformed() {
        return Err(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID);
    }
    // A text with no config and no metadata is its own kept text: nothing is left out or put in
    // order, so it is answered where it lies, held to the bound `kept` holds a text to.
    if read.locator.len() == endpoint.len() {
        return if endpoint.len() <= kept.capacity() {
            Ok(endpoint)
        } else {
            Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        };
    }
    let mut sink = PieceSink::Kept {
        kept: &mut *kept,
        fits: true,
    };
    read.text("#").write(&mut sink);
    if matches!(sink, PieceSink::Kept { fits: true, .. }) {
        Ok(kept.as_str())
    } else {
        Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
    }
}

/// The config keys this ABI's link for `scheme` reads: pico's link's
/// ([`Scheme::pico_config_keys`]), and with `link-settings` a `tcp/` link's two socket buffers
/// after its timeout, the keys zenoh's tcp link sizes its socket by
/// (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`),
/// which the engine reads as zenoh's link does, and last the batch of a `tcp/`, a `udp/`, a
/// `ws/` or a `serial/` endpoint's links, which the open reads of the endpoint as written.
/// `None` for a scheme whose config this ABI does not read.
pub(crate) fn link_keys(scheme: Scheme) -> Option<&'static [&'static str]> {
    #[cfg(feature = "link-settings")]
    match scheme {
        Scheme::Tcp => return Some(&TCP_KEYS),
        Scheme::Udp => return Some(&UDP_KEYS),
        Scheme::Ws => return Some(&WS_KEYS),
        Scheme::Serial => return Some(&SERIAL_KEYS),
        _ => {}
    }
    scheme.pico_config_keys()
}

/// The keys of a `tls/` link a `tls/` endpoint keeps for the engine with `link-settings`, read
/// apart from its TLS material: the two buffers of its stream socket (`so_sndbuf`,
/// `so_rcvbuf`), then the batch of the endpoint's links, as a `tcp/` link's (`TCP_KEYS`).
#[cfg(all(feature = "link-settings", feature = "link-tls"))]
pub(crate) const TLS_LINK_KEYS: [&str; 3] = [
    wz_session_core::locator_grammar::SO_SNDBUF_KEY,
    wz_session_core::locator_grammar::SO_RCVBUF_KEY,
    wz_session_core::locator_grammar::BATCH_SIZE_KEY,
];

/// A `tcp/` link's keys with `link-settings`: pico's timeout, then the socket's buffers, then
/// the batch of the endpoint's links and whether they batch at all, which the session reads of
/// the endpoint itself (`wz_session_core::locator_grammar::BATCH_SIZE_KEY`,
/// `wz_session_core::locator_grammar::BATCHING_KEY`).
#[cfg(feature = "link-settings")]
const TCP_KEYS: [&str; 5] = [
    wz_session_core::locator_grammar::TOUT_KEY,
    wz_session_core::locator_grammar::SO_SNDBUF_KEY,
    wz_session_core::locator_grammar::SO_RCVBUF_KEY,
    wz_session_core::locator_grammar::BATCH_SIZE_KEY,
    wz_session_core::locator_grammar::BATCHING_KEY,
];

/// A `udp/` link's keys with `link-settings`: pico's, then the batch of the endpoint's links
/// and whether they batch at all.
#[cfg(feature = "link-settings")]
const UDP_KEYS: [&str; 5] = [
    "iface",
    wz_session_core::locator_grammar::TOUT_KEY,
    "join",
    wz_session_core::locator_grammar::BATCH_SIZE_KEY,
    wz_session_core::locator_grammar::BATCHING_KEY,
];

/// A `ws/` link's keys with `link-settings`: pico's timeout, then the batch of the endpoint's
/// links and whether they batch at all.
#[cfg(feature = "link-settings")]
const WS_KEYS: [&str; 3] = [
    wz_session_core::locator_grammar::TOUT_KEY,
    wz_session_core::locator_grammar::BATCH_SIZE_KEY,
    wz_session_core::locator_grammar::BATCHING_KEY,
];

/// A `serial/` link's keys with `link-settings`: pico's baud rate, then the batch of the
/// endpoint's links and whether they batch at all.
#[cfg(feature = "link-settings")]
const SERIAL_KEYS: [&str; 3] = [
    "baudrate",
    wz_session_core::locator_grammar::BATCH_SIZE_KEY,
    wz_session_core::locator_grammar::BATCHING_KEY,
];

// A key past the room a reading keeps values in is read as one the link does not know, so each
// table must fit it.
#[cfg(feature = "link-settings")]
const _: () = assert!(
    TCP_KEYS.len() <= wz_session_core::endpoint::LINK_CONFIG_KEYS
        && UDP_KEYS.len() <= wz_session_core::endpoint::LINK_CONFIG_KEYS
        && WS_KEYS.len() <= wz_session_core::endpoint::LINK_CONFIG_KEYS
        && SERIAL_KEYS.len() <= wz_session_core::endpoint::LINK_CONFIG_KEYS
);
const _: () = assert!(UDP_GROUP_KEYS.len() <= wz_session_core::endpoint::LINK_CONFIG_KEYS);

/// A `udp/` link's keys ([`link_keys`]), as a constant.
#[cfg(feature = "link-settings")]
const UDP_LINK_KEYS: &[&str] = &UDP_KEYS;
#[cfg(not(feature = "link-settings"))]
const UDP_LINK_KEYS: &[&str] = match Scheme::Udp.pico_config_keys() {
    Some(keys) => keys,
    None => &[],
};

/// The keys a `udp/` endpoint's interface is read by
/// (`wz_session_core::group_locator::udp_link`) and a group's endpoint is kept with
/// ([`group_text`]): its link's, then with `multicast-locator-keys` the socket keys of a group
/// that zenoh's multicast link reads and zenoh-pico's does not, so a reading that stops at the
/// first key it does not know reads past them where the build reads them.
#[cfg(not(feature = "multicast-locator-keys"))]
pub(crate) const UDP_GROUP_KEYS: &[&str] = UDP_LINK_KEYS;
#[cfg(feature = "multicast-locator-keys")]
pub(crate) const UDP_GROUP_KEYS: &[&str] = &UDP_GROUP_SOCKET_KEYS;

/// [`UDP_GROUP_KEYS`] with `multicast-locator-keys`.
#[cfg(feature = "multicast-locator-keys")]
const UDP_GROUP_SOCKET_KEYS: [&str; UDP_LINK_KEYS.len() + 3] = {
    use wz_session_core::group_locator::{BIND_KEY, DSCP_KEY, TTL_KEY};
    let mut keys = [""; UDP_LINK_KEYS.len() + 3];
    let mut at = 0;
    while at < UDP_LINK_KEYS.len() {
        keys[at] = UDP_LINK_KEYS[at];
        at += 1;
    }
    keys[UDP_LINK_KEYS.len()] = TTL_KEY;
    keys[UDP_LINK_KEYS.len() + 1] = BIND_KEY;
    keys[UDP_LINK_KEYS.len() + 2] = DSCP_KEY;
    keys
};

/// The text the session joins the group `endpoint` names by: what zenoh-pico's listen keeps of
/// it, the keys its link reads up to the first it does not know, in the link's order
/// ([`UDP_GROUP_KEYS`] for a `udp/` group, pico's raweth link's for a `reth/` one), so the
/// group's reader reads no key pico's link would not
/// (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `const char *iface = _z_str_intmap_get(`).
/// The endpoint as written where its scheme's keys are none or what is kept does not fit, for
/// the group's reader to refuse by name.
#[cfg(feature = "multicast-transport")]
pub(crate) fn group_text(endpoint: &str) -> alloc::string::String {
    let view = read_endpoint(endpoint);
    let keys = match view.scheme {
        Scheme::Udp => Some(UDP_GROUP_KEYS),
        scheme => scheme.pico_config_keys(),
    };
    let mut kept = wz_session_core::locator_directory::LocatorText::new();
    let text = match keys {
        Some(keys) => keep(endpoint, view, keys, &mut kept).unwrap_or(endpoint),
        None => endpoint,
    };
    alloc::string::String::from(text)
}

/// `piece` appended to `kept` with one copy; `false`, and `kept` as it was, when it has no room
/// for it. Out of line: the text is written a piece at a time, and each piece of each pair would
/// carry the copy of its own.
#[inline(never)]
fn keep_piece(kept: &mut wz_session_core::locator_directory::LocatorText, piece: &str) -> bool {
    wz_session_core::bounded::push_text(kept, piece).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use crate::result::{
        ZResult, Z_ERR_CONFIG_LOCATOR_INVALID, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        Z_ERR_SYSTEM_OUT_OF_MEMORY,
    };
    use wz_session_core::caps::MAX_LOCATOR_LEN;
    use wz_session_core::locator_grammar::split_once_byte as cut;

    /// The endpoint the engine is handed for `written`, whose config pico's link for its scheme
    /// reads whether or not this build has that link.
    fn dialled(written: &str) -> Result<String, ZResult> {
        kept_text(
            written,
            &mut wz_session_core::locator_directory::LocatorText::new(),
        )
        .map(|_| ())?;
        Ok(engine_string(written))
    }

    /// The text the engine is handed for `written`, as the open makes it.
    /// The bytes of the text pico keeps of `written`, counted as a sink takes them.
    fn kept_len(written: &str) -> usize {
        let view = read_endpoint(written);
        let mut sink = PieceSink::Counted(0);
        view.link_config(link_keys(view.scheme).unwrap())
            .text("#")
            .write(&mut sink);
        match sink {
            PieceSink::Counted(len) => len,
            _ => 0,
        }
    }

    fn engine_string(written: &str) -> String {
        let mut kept = wz_session_core::locator_directory::LocatorText::new();
        String::from(engine_text(written, &mut kept))
    }

    /// A TCP endpoint keeps what pico's TCP link reads and loses what it does not: an interface
    /// is no key of that link, so the locator is dialled bare; the metadata goes too.
    #[test]
    fn a_tcp_endpoint_keeps_what_picos_tcp_link_reads() {
        for (written, expected) in [
            ("tcp/127.0.0.1:9000#iface=lo", "tcp/127.0.0.1:9000"),
            ("tcp/127.0.0.1:9000", "tcp/127.0.0.1:9000"),
            ("tcp/127.0.0.1:9000?rel=1#iface=lo", "tcp/127.0.0.1:9000"),
            // The timeout is the link's key: it stays, for the engine to carry out or refuse.
            ("tcp/127.0.0.1:9000#tout=5", "tcp/127.0.0.1:9000#tout=5"),
            // Read up to the first key the link does not know.
            ("tcp/127.0.0.1:9000#iface=lo;tout=5", "tcp/127.0.0.1:9000"),
            (
                "tcp/127.0.0.1:9000#tout=5;iface=lo",
                "tcp/127.0.0.1:9000#tout=5",
            ),
        ] {
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
        }
    }

    /// A UDP endpoint keeps its interface, which pico's UDP link reads, in that link's order of
    /// the keys.
    #[test]
    fn a_udp_endpoint_keeps_its_interface() {
        assert_eq!(
            dialled("udp/127.0.0.1:9000#tout=5;iface=lo").as_deref(),
            Ok("udp/127.0.0.1:9000#iface=lo;tout=5")
        );
    }

    /// The kept pairs follow the link's order of its keys whatever order they were written in, a
    /// key with no value passed over: the separator comes before the first pair kept, which need
    /// not be the link's first key, and `;` between the rest. Turned red by a separator written
    /// before the link's first key only, or by a pair kept in the order it was written.
    #[test]
    fn the_kept_pairs_follow_the_links_order_and_pass_over_a_key_with_no_value() {
        for (written, expected) in [
            // The link's first key has no value: the separator comes before its second.
            (
                "udp/127.0.0.1:9000#join=1;tout=5",
                "udp/127.0.0.1:9000#tout=5;join=1",
            ),
            // The key between two kept ones has no value.
            (
                "udp/127.0.0.1:9000#join=1;iface=lo",
                "udp/127.0.0.1:9000#iface=lo;join=1",
            ),
            // Only the link's last key is kept.
            ("udp/127.0.0.1:9000#join=1", "udp/127.0.0.1:9000#join=1"),
            (
                "udp/127.0.0.1:9000#join=1;tout=5;iface=lo",
                "udp/127.0.0.1:9000#iface=lo;tout=5;join=1",
            ),
            (
                "reth/eth0#whitelist=a;ethtype=8",
                "reth/eth0#ethtype=8;whitelist=a",
            ),
        ] {
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
            assert_eq!(kept_len(written), expected.len(), "{written}");
        }
    }

    /// A config pico cannot read is refused as pico refuses it; a scheme whose config this ABI
    /// does not read goes on as written.
    #[test]
    fn a_malformed_config_is_refused_and_an_unread_scheme_goes_as_written() {
        assert_eq!(
            dialled("tcp/127.0.0.1:9000#iface"),
            Err(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
        assert_eq!(
            dialled("quic/127.0.0.1:9000#path=x").as_deref(),
            Ok("quic/127.0.0.1:9000#path=x")
        );
    }

    /// A `ws/` endpoint keeps the timeout pico's WebSocket link reads and a `serial/` one the
    /// baud rate pico's serial link reads, each up to the first key the link does not know and
    /// without the metadata, as pico keeps them
    /// (`vendor/zenoh-pico/include/zenoh-pico/link/config/ws.h` @ `#define WS_CONFIG_TOUT_STR "tout"`,
    /// `vendor/zenoh-pico/include/zenoh-pico/link/config/serial.h` @
    /// `#define SERIAL_CONFIG_BAUDRATE_STR "baudrate"`). Turned red by either scheme's config
    /// handed over as written, which the engine refuses for a key pico passes over.
    #[test]
    fn a_ws_and_a_serial_endpoint_keep_what_picos_links_read() {
        for (written, expected) in [
            ("ws/127.0.0.1:9000#tout=5", "ws/127.0.0.1:9000#tout=5"),
            ("ws/127.0.0.1:9000#path=x;tout=5", "ws/127.0.0.1:9000"),
            (
                "ws/127.0.0.1:9000?prio=1#tout=5",
                "ws/127.0.0.1:9000#tout=5",
            ),
            (
                "serial//dev/ttyS0#baudrate=9600;exclusive=false",
                "serial//dev/ttyS0#baudrate=9600",
            ),
            (
                "serial//dev/ttyS0?x=1#baudrate=9600",
                "serial//dev/ttyS0#baudrate=9600",
            ),
        ] {
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
        }
        assert_eq!(
            dialled("ws/127.0.0.1:9000#tout"),
            Err(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
    }

    /// A `tls/` endpoint is handed to the engine as its locator, its config being the TLS
    /// material the open reads apart, and refused as pico refuses it when a pair before the first
    /// unknown key has no `=`. Turned red by a `tls/` endpoint handed over as written, which the
    /// engine refuses for its config.
    #[cfg(feature = "link-tls")]
    #[test]
    fn a_tls_endpoint_is_handed_over_as_its_locator() {
        for (written, expected) in [
            (
                "tls/127.0.0.1:9000#root_ca_certificate=/ca.pem;verify_name_on_connect=0",
                "tls/127.0.0.1:9000",
            ),
            (
                "tls/127.0.0.1:9000?rel=1#enable_mtls=1",
                "tls/127.0.0.1:9000",
            ),
            ("tls/127.0.0.1:9000#iface=lo;garbage", "tls/127.0.0.1:9000"),
            ("tls/127.0.0.1:9000", "tls/127.0.0.1:9000"),
        ] {
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
        }
        assert_eq!(
            dialled("tls/127.0.0.1:9000#enable_mtls=1;garbage"),
            Err(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
    }

    /// A `dtls/` endpoint is handed to the engine as its locator, its config being the pre-shared
    /// key the open reads apart, and refused as a `tls/` one is when a pair before the first
    /// unknown key has no `=`. Turned red by a `dtls/` endpoint handed over as written, which the
    /// engine refuses for its config.
    #[cfg(feature = "link-dtls")]
    #[test]
    fn a_dtls_endpoint_is_handed_over_as_its_locator() {
        for (written, expected) in [
            (
                "dtls/127.0.0.1:9000#psk=000102030405060708090a0b0c0d0e0f;psk_identity=n",
                "dtls/127.0.0.1:9000",
            ),
            ("dtls/[::1]:9000?rel=0#psk_identity=n", "dtls/[::1]:9000"),
            ("dtls/127.0.0.1:9000", "dtls/127.0.0.1:9000"),
        ] {
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
            assert_eq!(checked_endpoint(written), Ok(()), "{written}");
        }
        assert_eq!(
            dialled("dtls/127.0.0.1:9000#psk_identity=n;garbage"),
            Err(Z_ERR_CONFIG_INVALID_VALUE)
        );
    }

    /// With `link-settings` a `tcp/` endpoint keeps the two buffers of its socket after its
    /// timeout, in that order, for the engine to size the socket by, a key past them still ending
    /// the reading; without it they end the reading as any key pico's TCP link does not know.
    /// Turned red by the buffers left out of the `tcp/` keys (`TCP_KEYS`), or kept in a build
    /// that states no link.
    #[test]
    fn a_tcp_endpoint_keeps_its_socket_buffers_where_links_are_stated() {
        let cases: [(&str, &str, &str); 3] = [
            (
                "tcp/127.0.0.1:9000#so_rcvbuf=65536",
                "tcp/127.0.0.1:9000#so_rcvbuf=65536",
                "tcp/127.0.0.1:9000",
            ),
            (
                "tcp/127.0.0.1:9000#so_rcvbuf=65536;tout=5;so_sndbuf=8192",
                "tcp/127.0.0.1:9000#tout=5;so_sndbuf=8192;so_rcvbuf=65536",
                "tcp/127.0.0.1:9000",
            ),
            (
                "tcp/127.0.0.1:9000#tout=5;so_sndbuf=8192;iface=lo;so_rcvbuf=1",
                "tcp/127.0.0.1:9000#tout=5;so_sndbuf=8192",
                "tcp/127.0.0.1:9000#tout=5",
            ),
        ];
        for (written, stated, unstated) in cases {
            let expected = if cfg!(feature = "link-settings") {
                stated
            } else {
                unstated
            };
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
            assert_eq!(kept_len(written), expected.len(), "{written}");
        }
    }

    /// With `link-settings` a `tcp/` or a `udp/` endpoint keeps the batch of its links and
    /// whether they batch at all after its link's own keys, in the order of the keys, for the open
    /// to state and the engine to read as the endpoint's text; without it either key ends the
    /// reading as any key pico's link does not know. Turned red by either left out of the keys of
    /// either scheme (`TCP_KEYS`, `UDP_KEYS`).
    #[test]
    fn an_endpoint_keeps_the_batch_of_its_links_where_links_are_stated() {
        let cases: [(&str, &str, &str); 5] = [
            (
                "tcp/127.0.0.1:9000#batch_size=2048",
                "tcp/127.0.0.1:9000#batch_size=2048",
                "tcp/127.0.0.1:9000",
            ),
            (
                "tcp/127.0.0.1:9000#batching=off;batch_size=2048",
                "tcp/127.0.0.1:9000#batch_size=2048;batching=off",
                "tcp/127.0.0.1:9000",
            ),
            (
                "udp/127.0.0.1:9000#tout=5;batching=off",
                "udp/127.0.0.1:9000#tout=5;batching=off",
                "udp/127.0.0.1:9000#tout=5",
            ),
            (
                "tcp/127.0.0.1:9000#batch_size=2048;tout=5",
                "tcp/127.0.0.1:9000#tout=5;batch_size=2048",
                "tcp/127.0.0.1:9000",
            ),
            (
                "udp/127.0.0.1:9000#tout=5;batch_size=1024",
                "udp/127.0.0.1:9000#tout=5;batch_size=1024",
                "udp/127.0.0.1:9000#tout=5",
            ),
        ];
        for (written, stated, unstated) in cases {
            let expected = if cfg!(feature = "link-settings") {
                stated
            } else {
                unstated
            };
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
            assert_eq!(kept_len(written), expected.len(), "{written}");
        }
    }

    /// With `link-settings` a `tls/` endpoint is handed over as its locator, the buffers of its
    /// socket and the batch of its links, its TLS material left out, and as its locator alone when
    /// it states none. Turned red by the buffers or the batch left out of the text the engine is
    /// handed (`TLS_LINK_KEYS`), or by material kept in it.
    #[cfg(all(feature = "link-settings", feature = "link-tls"))]
    #[test]
    fn a_tls_endpoint_keeps_its_socket_buffers_where_links_are_stated() {
        for (written, expected) in [
            (
                "tls/127.0.0.1:9000#so_rcvbuf=65536",
                "tls/127.0.0.1:9000#so_rcvbuf=65536",
            ),
            (
                "tls/127.0.0.1:9000#root_ca_certificate=/ca.pem;so_rcvbuf=1;so_sndbuf=2;enable_mtls=1",
                "tls/127.0.0.1:9000#so_sndbuf=2;so_rcvbuf=1",
            ),
            (
                "tls/127.0.0.1:9000#enable_mtls=1",
                "tls/127.0.0.1:9000",
            ),
            (
                "tls/127.0.0.1:9000#batch_size=1024;enable_mtls=1",
                "tls/127.0.0.1:9000#batch_size=1024",
            ),
            (
                "tls/127.0.0.1:9000#batch_size=1024;so_rcvbuf=1",
                "tls/127.0.0.1:9000#so_rcvbuf=1;batch_size=1024",
            ),
        ] {
            assert_eq!(dialled(written).as_deref(), Ok(expected), "{written}");
        }
    }

    /// The kept text is made at its own length; the engine's endpoint is held to the build's
    /// `MAX_LOCATOR_LEN`, measured on what pico keeps and not on what was written, a text at the
    /// bound taken and one a byte past it refused.
    #[test]
    fn a_kept_text_past_its_room_is_refused() {
        let kept = "udp/127.0.0.1:9000#iface=lo;tout=5";
        assert_eq!(kept_len("udp/127.0.0.1:9000#tout=5;iface=lo"), kept.len());
        assert_eq!(engine_string("udp/127.0.0.1:9000#tout=5;iface=lo"), kept);

        let host = "h".repeat(MAX_LOCATOR_LEN - "tcp/:9000".len());
        let at_bound = format!("tcp/{host}:9000");
        assert_eq!(at_bound.len(), MAX_LOCATOR_LEN);
        // The interface is left out before the bound is read.
        assert_eq!(
            dialled(&format!("{at_bound}#iface=lo")).as_deref(),
            Ok(at_bound.as_str())
        );
        assert_eq!(
            dialled(&format!("tcp/{host}h:9000")),
            Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
    }

    /// A piece is kept whole or not at all: one that fills the text to its room is taken, and one
    /// past it leaves the text as it was. Turned red by a piece written in part.
    #[test]
    fn a_piece_past_the_room_leaves_the_kept_text_as_it_was() {
        let mut kept = wz_session_core::locator_directory::LocatorText::new();
        let head = "h".repeat(MAX_LOCATOR_LEN - 1);
        assert!(keep_piece(&mut kept, &head));
        assert!(!keep_piece(&mut kept, "ab"));
        assert_eq!(kept.as_str(), head);
        assert!(keep_piece(&mut kept, "a"));
        assert_eq!(kept.as_str().len(), MAX_LOCATOR_LEN);
        assert!(!keep_piece(&mut kept, "b"));
    }

    /// An endpoint's text is cut at the first of each separator: the metadata goes, an empty pair
    /// before a key makes the key one no link knows, as pico's key runs to the next `=`, a value
    /// keeps an `=` of its own, and a text with no scheme names none.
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
        assert_eq!(
            dialled("udp/127.0.0.1:9000?rel=1#;;iface=lo;").as_deref(),
            Ok("udp/127.0.0.1:9000")
        );
        assert_eq!(
            dialled("udp/127.0.0.1:9000?rel=1#iface=lo;").as_deref(),
            Ok("udp/127.0.0.1:9000#iface=lo")
        );
        assert_eq!(
            dialled("tcp/127.0.0.1:9000#tout=5=6").as_deref(),
            Ok("tcp/127.0.0.1:9000#tout=5=6")
        );
    }

    /// An endpoint the check refuses is handed to the engine as written, for the engine to refuse
    /// by name, and one it takes is handed as the check read it: the two are one reading. Turned
    /// red by a text handed over in place of a refused endpoint, or by a check that reads the
    /// endpoint apart from the text.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_refused_endpoint_is_handed_over_as_written() {
        let host = "h".repeat(MAX_LOCATOR_LEN);
        let long = format!("tcp/{host}:9000#iface=lo");
        assert_eq!(checked_endpoint(&long), Err(Z_ERR_SYSTEM_OUT_OF_MEMORY));
        assert_eq!(engine_string(&long), long);
        let malformed = "tcp/127.0.0.1:9000#tout";
        assert_eq!(
            checked_endpoint(malformed),
            Err(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
        assert_eq!(engine_string(malformed), malformed);
        let tls = "tls/127.0.0.1:9000#root_ca_certificate=x";
        let (tls_checked, tls_handed) = if cfg!(feature = "link-tls") {
            (Ok(()), "tls/127.0.0.1:9000")
        } else {
            (Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN), tls)
        };
        assert_eq!(checked_endpoint(tls), tls_checked);
        assert_eq!(engine_string(tls), tls_handed);
    }

    /// A scheme this build has no link for is refused before anything is opened, as zenoh-pico
    /// refuses one its switches left out; one it has goes on to the reading of its config, and a
    /// text with no scheme to the engine. Turned red by a scheme judged built that no link of the
    /// build opens, or by a built one refused.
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
        assert_eq!(checked_endpoint("no-scheme"), Ok(()));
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

    /// A connect locator beside a listener is one pico's socket path takes: a `tcp/` or a `tls/`
    /// one its build has a link for, every other scheme refused as one it has no link for, and a
    /// config its reading refuses answered with the reading's code, the metadata's with the
    /// locator's. Turned red by a peer dialled over a link pico's socket path has no arm for, or a
    /// config refused with the link path's code.
    #[test]
    fn a_connect_locator_beside_a_listener_is_one_picos_socket_path_takes() {
        assert_eq!(
            checked_peer_endpoint("tcp/127.0.0.1:7447"),
            if cfg!(feature = "link-tcp") {
                Ok(())
            } else {
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
            }
        );
        for other in ["udp/127.0.0.1:7447", "ws/127.0.0.1:7447", "vsock/2:7447"] {
            assert_eq!(
                checked_peer_endpoint(other),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{other}"
            );
        }
        #[cfg(feature = "link-tcp")]
        {
            assert_eq!(
                checked_peer_endpoint("tcp/127.0.0.1:7447#tout"),
                Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE)
            );
            assert_eq!(
                checked_peer_endpoint("tcp/127.0.0.1:7447?rel#tout=5"),
                Err(Z_ERR_CONFIG_LOCATOR_INVALID)
            );
        }
    }

    /// An address pico's validators refuse names no link, for a dial and for a listener: a port of
    /// 0, none, one past 65535, or an empty host, after the reading, which refuses first. A
    /// listener on a port of 0 written as digits is taken under `listen-port-zero` on. Turned red
    /// by an address handed to the engine, which answers it as a dial that failed, or by a port of
    /// 0 taken at the policy's default.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn an_address_picos_validators_refuse_names_no_link() {
        use super::checked_listen_endpoint;
        for refused in [
            "tcp/127.0.0.1:0",
            "tcp/127.0.0.1",
            "tcp/127.0.0.1:65536",
            "tcp/:7447",
            "tcp/[]:7447",
        ] {
            assert_eq!(
                checked_endpoint(refused),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{refused}"
            );
            assert_eq!(
                checked_listen_endpoint(refused, false),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{refused}"
            );
        }
        assert_eq!(checked_listen_endpoint("tcp/127.0.0.1:0", true), Ok(()));
        assert_eq!(
            checked_endpoint("tcp/127.0.0.1:0"),
            Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
            "a dial is not read by the policy"
        );
        for refused in ["tcp/127.0.0.1", "tcp/:7447", "tcp/127.0.0.1:+0"] {
            assert_eq!(
                checked_listen_endpoint(refused, true),
                Err(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
                "{refused}"
            );
        }
        assert_eq!(checked_endpoint("tcp/127.0.0.1:7447"), Ok(()), "CONTROL");
        assert_eq!(
            checked_endpoint("tcp/127.0.0.1:0#tout"),
            Err(Z_ERR_CONFIG_LOCATOR_INVALID)
        );
    }

    /// A text with no config and no metadata is kept where it lies, with nothing written into the
    /// row, by the door's check and by the engine's reading alike, and refused past the bound a
    /// kept text is held to, as a text the reading writes is. Turned red by a plain text copied
    /// into the row, or one past the bound let through.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_plain_text_is_kept_where_it_lies_up_to_the_bound() {
        let written = "tcp/127.0.0.1:9000";
        let mut kept = wz_session_core::locator_directory::LocatorText::new();
        let read = kept_text(written, &mut kept);
        assert!(read.is_ok_and(|text| core::ptr::eq(text, written)));
        assert!(kept.is_empty(), "nothing is written into the row");
        assert_eq!(checked_endpoint(written), Ok(()));
        let mut row = wz_session_core::locator_directory::LocatorText::new();
        assert!(core::ptr::eq(engine_text(written, &mut row), written));
        assert!(row.is_empty(), "the engine's reading writes nothing either");
        let host = "h".repeat(MAX_LOCATOR_LEN);
        let long = format!("tcp/{host}:9000");
        assert_eq!(checked_endpoint(&long), Err(Z_ERR_SYSTEM_OUT_OF_MEMORY));
    }
}
