// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_config_get_device_requires`: what pico's open of a config would ask of the operating system
//! (docs/target-build-contract.md T9), one JSON object with the manifest's keys.
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*` and declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: a
//! build without `device-requires` (the zenoh-pico preset, the size-measured client builds)
//! carries none of it, whether or not it has pico's unstable API.
//!
//! It reads the config by the open's own reading (`read_open`, the body
//! [`z_open`](crate::session::z_open) reads it by), so it refuses what `z_open` refuses, with the
//! same code and in the same order, and reads what that reading admitted (pico's group rule, each
//! endpoint by the grammar of the engine's open) into the facts of `wz_session_core::facilities`.
//! pico's open makes one attempt at its one locator and fails when it cannot dial or bind it, and
//! scouts only when neither locator is given, which is then the only way to a node.

use wz_session_core::facilities::{EndpointReading, OpenTerms, RequirementReader, Scouting};

use crate::abi::{z_loaned_config_t, z_owned_string_t};
use crate::config::ConfigState;
use crate::prelude::*;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::{open_config, read_open, OpenRefused, ReadEndpoints};
use crate::tls_config::tls_files_named;

/// What an open of `config` would ask of the operating system, as one JSON object:
/// `{"requires": [...], "may_require": [...] or null, "unknown": [...]}`, the keys and the
/// facility words of the target-build manifest. A config `z_open` would refuse returns that
/// refusal's code with the reason in the string. The config is read, not consumed.
///
/// # Safety
/// `config` must be null or a live loaned config; `out_requirement` must be valid and writable.
#[no_mangle]
pub unsafe extern "C" fn zext_config_get_device_requires(
    config: *const z_loaned_config_t,
    out_requirement: *mut z_owned_string_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        if out_requirement.is_null() {
            return Z_ERR_NULL;
        }
        *out_requirement = z_owned_string_t::null_value();
        if config.is_null() || (*config).handle.is_null() {
            return Z_ERR_NULL;
        }
        let cfg = &*((*config).handle as *const ConfigState);
        let (code, text) = match requirement_of(cfg) {
            Ok(json) => (Z_OK, json),
            Err((code, refusal)) => (code, [OPENING, refusal].concat()),
        };
        let stored = crate::bytes::store_owned_string(out_requirement, text.as_bytes());
        // The requirement is its text, so without room for it there is none; a refusal's code
        // is the answer whether its reason found room or not.
        if code == Z_OK {
            stored
        } else {
            code
        }
    })
}

/// A refusal of the open: its code and what refused it, which the door's reason names after
/// [`OPENING`].
type Refused = (ZResult, &'static str);

/// How every reason the door answers a refusal with opens: written once, before what refused.
const OPENING: &str = "the open refuses this config: ";

/// The door's words for the step of the open's reading that refused a config, with the code
/// `z_open` answers it with.
fn refused(why: OpenRefused) -> Refused {
    let reason = match why {
        OpenRefused::Mode(_) => "its mode is neither client nor peer",
        OpenRefused::Zid(_) => "the id it states is not one pico's reader takes",
        #[cfg(feature = "app-transport")]
        OpenRefused::NotCarried(_) => {
            "the program's transport it is handed carries no link \
             of a locator it names, or it names none"
        }
        #[cfg(feature = "app-transport")]
        OpenRefused::NoTransport(_) => {
            "its document asks for the program's transport, and the \
             config is handed none"
        }
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "transport-link-quic"
        ))]
        OpenRefused::TlsMaterial(_) => "a TLS key's material cannot be read",
        OpenRefused::Resolution(_) => "the build refuses a policy or limit it states",
        OpenRefused::NoOwnedAddress => crate::session::NO_OWNED_ADDRESS,
        OpenRefused::KeyIds(_) => {
            "the build refuses the key ids or the key-wire form it \
             states"
        }
        #[cfg(feature = "session-groups")]
        OpenRefused::Groups(_) => {
            "the groups its rows join are more than the session admits, name one group \
             twice, or state what the session or its stack cannot carry out"
        }
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        OpenRefused::Drive(_) => {
            "the application drives its session, and it names no locator, whose scout would wait, \
             or asks for a task of the library's"
        }
        #[cfg(feature = "link-settings")]
        OpenRefused::LinkSettings(_) => {
            "what it states for one link names no endpoint of it, \
             does not fit the session's width, or is what this build does not open"
        }
        #[cfg(all(feature = "os-host", feature = "multicast-transport"))]
        OpenRefused::GroupSockets(_) => {
            "the host's sockets of the group it names cannot carry out what it states"
        }
        OpenRefused::NoLocator => "it names no locator and does not scout",
        OpenRefused::Flags(_) => {
            "whether it scouts or stamps what it puts is neither true nor false"
        }
        OpenRefused::UnreadKey => "it states a key of zext.h this build does not read",
        OpenRefused::Unkept => {
            "it asks for a protection no session of this library gives: a user, a password, or a \
             member of its document"
        }
        #[cfg(not(feature = "peer"))]
        OpenRefused::Role => {
            "a listener or the peer mode is a role this build does \
             not have"
        }
        #[cfg(not(feature = "multicast-transport"))]
        OpenRefused::Group => "a group is a transport this build does not have",
        OpenRefused::Endpoint(_) => {
            "it lists an endpoint that is no address of a link this \
             build opens, or more to connect to than the build dials"
        }
        #[cfg(all(unix, feature = "link-udp"))]
        OpenRefused::NoInterface(_) => "an endpoint names an interface (#iface=) no host may have",
        OpenRefused::Listens => {
            if cfg!(feature = "listen-set") {
                "it states more locators to listen on than the build's MAX_ADMIN_LOCATORS"
            } else {
                "it states more than one locator to listen on"
            }
        }
        OpenRefused::Persistence(_) => {
            "a value of its connect or listen timeout or of whether \
             it fails on a locator it cannot open is not one pico's reading takes"
        }
        OpenRefused::KeySet(code) if code == crate::result::Z_ERR_CONFIG_INVALID_VALUE => {
            "it states a key set and its session's key-set is open"
        }
        OpenRefused::KeySet(_) => "its session's key-set is one this build does not install",
        #[cfg(feature = "peer-slots")]
        OpenRefused::PeerSlots => {
            "it gives nodes slots of links and its session's \
             entity-link-restriction is off"
        }
        #[cfg(feature = "entity-link-table")]
        OpenRefused::LinkSets => {
            "its entities name sets of links it cannot give: under \
             entity-link-restriction off, past its table, or with no \
             closed key set"
        }
        OpenRefused::UnpinnedGroup => "a group to listen on names no interface (#iface=)",
        OpenRefused::BesideGroup => {
            "it names a locator beside the group it joins, and this build opens a group alone"
        }
        #[cfg(feature = "gossip")]
        OpenRefused::GossipTarget => {
            "the gossip target its document states for its role names \
             client"
        }
    };
    (why.code(), reason)
}

/// What the open does with an endpoint, which decides the grammar it is read by.
#[derive(Clone, Copy)]
enum Role {
    /// An endpoint dialled, read with wz's reader of addresses as the session's
    /// `dial-address-reader` policy says (`locator_text::dial_reader`).
    Dial {
        // Read by the cooperative engine's reading alone: the tokio engine's runtime hands every
        // host a dial names to its resolver, the policy's off, whatever the policy says.
        reads_addresses: bool,
    },
    /// A unicast endpoint listened on.
    Listen,
    /// A multicast group joined.
    Group,
}

/// The requirement of pico's open of `cfg`, or the code and reason `z_open` refuses it with.
fn requirement_of(cfg: &ConfigState) -> Result<String, Refused> {
    // The config read by the body `z_open` reads it by: what that reading refuses, in the order it
    // refuses it, is refused here with its code, and what it admitted is described.
    let mut stated = crate::config_limits::Stated::OPENING;
    let open = open_config(cfg);
    let mut endpoints = ReadEndpoints::unread();
    let reading = read_open(cfg, &open, &mut endpoints, stated.at()).map_err(refused)?;
    // The material is of every endpoint the open reads, a client's alternatives past the group it
    // joins among them.
    let read_first = ReadEndpoints::of(
        reading.open,
        reading.group,
        reading.policy.get().listen_port_zero(),
    );
    let reads_files = !tls_files_named(cfg, reading.open, &read_first).is_empty();
    // A dial is read with wz's reader of addresses as the session's policy says.
    let dial = Role::Dial {
        reads_addresses: reading.policy.get().dial_address_reader(),
    };
    // The group the session joins: the one its listen locator names, or its connect one where the
    // session's policy joins a group it connects to.
    let group = reading.group;
    // A config naming no locator is one the reading admits only in a build that scouts, and the
    // scout is then the only way to a node.
    let scouting = if reading.open.dials() == 0 && reading.open.listen.is_none() {
        Scouting::OnlyWay
    } else {
        Scouting::Off
    };
    let (listens, dials) = (&reading.endpoints.listens, &reading.endpoints.dials);
    // Whether the open fails on a dial that reaches nothing, or a listener or a group it cannot
    // open, as the config tells pico's open; the tokio engine's runtime fails on either.
    let (dial_must_succeed, bind_must_succeed) = reading
        .persistence
        .must_succeed(group.is_some() || !listens.is_empty(), !dials.is_empty());
    let mut requirement = RequirementReader::new(OpenTerms {
        dial_must_succeed,
        bind_must_succeed,
        scouting,
        reads_files,
        reads_calendar: false,
    });
    // Each locator is read as the open reads it, what it binds before what it dials, so the first
    // the open refuses refuses the config.
    if let Some(group) = group {
        requirement.joined(read(group, Role::Group)?);
    }
    // Each address of a listen list the open binds, in its order.
    for listen in listens.iter() {
        requirement.bound(read(listen.written(), Role::Listen)?);
    }
    for endpoint in dials.iter() {
        requirement.dialled(read(endpoint.written(), dial)?);
    }
    Ok(requirement.requirement().to_json())
}

/// The cooperative engine's reading of one endpoint, which pico's reading already admitted
/// (`read_open`): a unicast endpoint as that reading left it, read by the engine's own grammar
/// (`locator_text`), which
/// dials an address or a host name (by the reader `dial_reader` picks for the open's dial, over
/// the same network and under the same `dial-address-reader` policy), listens on either
/// (`read_listen_target`), and refuses a config or metadata part and a port it cannot use (a scheme the build has no link
/// for that reading refused already); `z_open` answers that refusal by its table of them
/// ([`refused_reading`]). A host name asks for the resolver where the build's network has one;
/// whether the name names a host is the resolver's to answer, after the door. An address the
/// dial hands the resolver too (under the policy off, as zenoh-pico hands every host to
/// `getaddrinfo`) asks for no name resolution, whichever reading handed it on
/// (`NamedHost::is_name`). A group is read by the grammar its host joiner reads it with.
fn read(endpoint: &str, role: Role) -> Result<EndpointReading, Refused> {
    use wz_capi_coop::locator_text::{dial_reader, read_listen_target, DialTarget};
    use wz_capi_coop::{LinkProto, LocatorKind};
    use wz_session_core::facilities::Endpoint;
    use wz_session_core::locator::Proto;
    // A name is read where the engine reads it, and the link it opens at any address of the host
    // is its kind; the address a resolver answers is no part of what the open asks for.
    let resolves = resolves::<HostLinks>();
    let target = match role {
        Role::Dial { reads_addresses } => dial_reader(resolves, reads_addresses)(endpoint),
        Role::Listen => read_listen_target(endpoint, resolves),
        Role::Group => return read_group(endpoint),
    };
    let (locator, named) = match target.map_err(refused_reading)? {
        DialTarget::At(at) => (at, false),
        DialTarget::Named(name) => (
            name.locator(core::net::SocketAddr::from(([0, 0, 0, 0], name.port()))),
            name.is_name(),
        ),
    };
    // The kind the engine's reading names is what the facilities answer from, so no second
    // grammar reads the text again; a serial line is a request no facility of the vocabulary
    // names, and the vocabulary's reason says so in its words.
    let proto = match locator.kind() {
        LocatorKind::Ip(LinkProto::Udp) => Proto::Udp,
        LocatorKind::Ip(LinkProto::Tcp) => Proto::Tcp,
        LocatorKind::Ip(LinkProto::Tls) => Proto::Tls,
        LocatorKind::Ws => Proto::Ws,
        LocatorKind::Quic => Proto::Quic,
        // A DTLS session is the host's UDP socket, its records sealed under a pre-shared key: it
        // asks what a `udp/` link asks, and no wall clock, as no certificate is checked.
        LocatorKind::Dtls => Proto::Udp,
        LocatorKind::Unixpipe => return Ok(Ok(Endpoint::UnixPipe)),
        LocatorKind::UnixsockStream => return Ok(Ok(Endpoint::UnixSocket)),
        LocatorKind::Vsock => return Ok(wz_session_core::facilities::vsock_reading(endpoint)),
        LocatorKind::Serial => return Ok(wz_session_core::facilities::serial_reading(endpoint)),
    };
    Ok(Ok(Endpoint::Ip { proto, named }))
}

/// The host's links as the engine reads them (`ComposedLinks::Closed`), whose network the door
/// asks of a name.
type HostLinks = <crate::coop_host::Links as wz_capi_coop::ComposedLinks>::Closed;

/// Whether the build's network answers a host name with its addresses (`SessionLinks::RESOLVES`):
/// a host's (`getaddrinfo`), and not an image's whose platform has no resolver.
fn resolves<L: wz_capi_coop::CoopLinks>() -> bool {
    L::RESOLVES
}

/// The open's refusal of an endpoint the engine's reading refused `why`: the code of the table
/// `z_open` answers that refusal by, and the reason, in the reading's terms.
fn refused_reading(why: wz_session_core::transport_refusal::DialRefused) -> Refused {
    use wz_session_core::transport_refusal::DialRefused;
    let reason = match why {
        DialRefused::NoResolver => {
            "this platform has no resolver to turn a host name into an \
             address, so it dials addresses alone"
        }
        DialRefused::BadValue => "an endpoint states a value its key does not take",
        _ => "an endpoint holds no address this library can open",
    };
    let code = crate::session::endpoint_code(&wz_capi_coop::Refusal::Locator(why));
    (code, reason)
}

/// A group as the cooperative engine reads it before its host joiner is asked
/// (`wz_session_core::group_locator::parse_group_locator`): a UDP multicast group, a group over
/// raw Ethernet where the build joins one (`raweth-transport`), or a group the open cannot join.
#[cfg(feature = "multicast-transport")]
fn read_group(endpoint: &str) -> Result<EndpointReading, Refused> {
    use wz_session_core::facilities::Endpoint;
    use wz_session_core::locator::Proto;
    match wz_session_core::group_locator::parse_group_locator(
        endpoint,
        wz_session_core::group_locator::PairRule::OF_THE_BUILD,
    ) {
        Ok(group) if group.udp().is_some() => Ok(Ok(Endpoint::Ip {
            proto: Proto::Udp,
            named: false,
        })),
        #[cfg(feature = "raweth-transport")]
        Ok(group) if group.raweth().is_some() => Ok(Ok(Endpoint::RawEthernet)),
        _ => Err((
            crate::result::Z_ERR_TRANSPORT_OPEN_FAILED,
            "its group is not one the host joins",
        )),
    }
}

/// A build without the multicast transport has no group to read; the open's reading (`read_open`)
/// refused one with this code before.
#[cfg(not(feature = "multicast-transport"))]
fn read_group(_endpoint: &str) -> Result<EndpointReading, Refused> {
    Err((
        crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        "a group is a transport this build does not have",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Z_CONFIG_CONNECT_KEY;

    fn config(entries: &[(u8, &str)]) -> ConfigState {
        let mut cfg = ConfigState::default();
        for (key, value) in entries {
            cfg.insert(*key, value);
        }
        cfg
    }

    #[test]
    fn a_client_dialling_an_address_requires_its_socket() {
        let got = requirement_of(&config(&[(Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447")])).unwrap();
        assert_eq!(
            got,
            "{\"requires\": [\"entropy\", \"sockets-tcp\", \"threads\"], \
             \"may_require\": [\"interface-list\"], \"unknown\": []}"
        );
    }

    /// A `quic/` dial of a build with a QUIC link asks for UDP sockets and may ask for the calendar
    /// its peer's certificate is checked against, on either engine. Turned red by a `quic/`
    /// scheme the build's reading refuses, or one read as another link.
    #[cfg(feature = "transport-link-quic")]
    #[test]
    fn a_quic_dial_requires_udp_sockets_and_the_calendar() {
        let got =
            requirement_of(&config(&[(Z_CONFIG_CONNECT_KEY, "quic/192.0.2.1:7447")])).unwrap();
        assert!(got.contains("\"sockets-udp\""), "{got}");
        assert!(got.contains("\"wall-clock\""), "{got}");
    }

    /// A host's network resolves a host name, on either engine, so the door asks for the
    /// resolver. Turned red by a name refused, or read as an address that asks for none.
    #[test]
    fn a_host_named_locator_requires_the_resolver() {
        let got = requirement_of(&config(&[(
            Z_CONFIG_CONNECT_KEY,
            "tcp/router.example:7447",
        )]))
        .unwrap();
        assert!(
            got.contains("\"name-resolution\", \"sockets-tcp\""),
            "{got}"
        );
    }

    #[test]
    fn no_locator_is_a_scout_or_the_open_refusal() {
        let got = requirement_of(&config(&[]));
        if cfg!(any(feature = "scout", feature = "scout-mcu")) {
            let got = got.unwrap();
            assert!(
                got.starts_with("{\"requires\": [\"entropy\", \"multicast\", \"sockets-udp\""),
                "{got}"
            );
        } else {
            assert_eq!(got.unwrap_err().0, crate::result::Z_ERR_SCOUT_NO_RESULTS);
        }
    }

    /// Each address of a listen list asks for what its socket needs, the second as the first; a
    /// build whose `MAX_LISTENS` admits one address refuses the list as the open does. Turned red
    /// by the list read as its first address alone.
    #[cfg(all(feature = "listen-set", feature = "udp-listen"))]
    #[test]
    fn each_address_of_a_listen_list_requires_its_socket() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        let listening = |listens: &[&str]| {
            let mut cfg = config(&[]);
            let values = listens.iter().map(|listen| (Z_CONFIG_LISTEN_KEY, *listen));
            assert_eq!(cfg.entries.insert_each(&values), crate::result::Z_OK);
            requirement_of(&cfg)
        };
        let alone = listening(&["tcp/192.0.2.1:7447"]).expect("one address");
        let both = listening(&["tcp/192.0.2.1:7447", "udp/192.0.2.1:7448"]);
        if wz_session_core::caps::MAX_LISTENS < 2 {
            assert_eq!(
                both.map_err(|(code, _)| code),
                Err(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID)
            );
            return;
        }
        let both = both.expect("two addresses");
        assert!(both.contains("\"sockets-udp\""), "{both}");
        assert!(both.contains("\"sockets-tcp\""), "{both}");
        assert_ne!(alone, both, "CONTROL: the first address alone");
    }

    /// Either engine joins the group a listen endpoint with an interface names.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn a_listened_group_requires_the_membership() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        let got = requirement_of(&config(&[(
            Z_CONFIG_LISTEN_KEY,
            "udp/224.0.0.224:7447#iface=lo",
        )]))
        .unwrap();
        assert_eq!(
            got,
            "{\"requires\": [\"entropy\", \"multicast\", \"sockets-udp\", \"threads\"], \
             \"may_require\": [\"interface-list\"], \"unknown\": []}"
        );
    }

    /// A dial beside a listened group is asked for with it, or the door refuses the config as the
    /// open does. Turned red by a door that describes the group alone.
    #[cfg(all(feature = "multicast-transport", feature = "link-tcp"))]
    #[test]
    fn a_dial_beside_a_listened_group_is_described_or_refused() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        let group = (Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=lo");
        let dial = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let streams = |entries: &[(u8, &str)]| {
            requirement_of(&config(entries))
                .map(|asked| asked.contains("\"sockets-tcp\""))
                .map_err(|(code, _)| code)
        };
        assert_eq!(streams(&[group]), Ok(false), "CONTROL");
        assert_eq!(
            streams(&[group, dial]),
            if crate::session::GROUP_HOLDS_LINKS {
                Ok(true)
            } else {
                Err(crate::result::ZEXT_ERR_UNSUPPORTED)
            }
        );
    }

    /// The locator pico opens its one transport on is a group when it names one: the listen
    /// locator, and a connect locator only under a policy that joins a group the session connects
    /// to, as pico's connect opens no multicast or raweth link; a connect locator beside a listened
    /// one is a peer of that one's transport and no group. Turned red by a group read off a connect
    /// locator under the policy off, or one read off the listen locator alone under it on.
    #[test]
    fn the_one_transport_is_a_group_when_its_locator_names_one() {
        let joined = |listen: Option<&str>,
                      connect: &'static str,
                      policy: &wz_session_core::policy::SessionPolicy| {
            let cfg = config(&[(Z_CONFIG_CONNECT_KEY, connect)]);
            let listened = listen.is_some_and(crate::session::is_group_endpoint);
            let connect = cfg.values(Z_CONFIG_CONNECT_KEY);
            crate::session::group_opened(listen, listened, connect, policy).map(String::from)
        };
        let udp = "udp/224.0.0.224:7447#iface=lo";
        let tcp = "tcp/127.0.0.1:7447";
        let reth = "reth/30:03:8c:c8:00:a2#iface=lo";
        let off = crate::session::opening_policy();
        assert_eq!(
            joined(Some(udp), tcp, &off).as_deref(),
            Some(udp),
            "CONTROL"
        );
        assert_eq!(
            joined(None, udp, &off),
            None,
            "a group to connect to is pico's unicast UDP dial"
        );
        assert_eq!(joined(None, reth, &off), None);
        #[cfg(feature = "connect-joins-group")]
        {
            let on = crate::session::joining_policy();
            assert_eq!(joined(None, udp, &on).as_deref(), Some(udp));
            assert_eq!(joined(Some(udp), tcp, &on).as_deref(), Some(udp));
            #[cfg(feature = "link-tcp")]
            assert_eq!(joined(Some(tcp), udp, &on), None);
            assert_eq!(
                joined(None, "udp/224.0.0.224:7447", &on),
                None,
                "a UDP locator naming no interface is pico's unicast UDP link"
            );
            assert_eq!(
                joined(None, reth, &on).as_deref(),
                cfg!(all(feature = "raweth-transport", target_os = "linux")).then_some(reth)
            );
        }
    }

    /// A group endpoint is read off its bytes as zenoh-pico's parser reads it: the config span is
    /// all after the first `#`, the interface is read in any pair of it, a character of several
    /// bytes in a key or a value moves nothing, and an `iface=` that is not a pair of the config span
    /// names no group. Turned red by a config span cut at a later `#`, by a pair read off the
    /// locator, or by a reading that ends at a key the link does not know.
    #[test]
    fn a_group_endpoint_is_read_off_its_bytes() {
        use crate::session::is_group_endpoint;
        assert!(is_group_endpoint("udp/224.0.0.224:7447#iface=lo"));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#tout=4;iface=lo"));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#ttl=4;iface=lo"));
        assert!(is_group_endpoint(
            "udp/224.0.0.224:7447#tout=\u{e9};iface=lo"
        ));
        assert!(is_group_endpoint(
            "udp/224.0.0.224:7447#n\u{e9}=\u{e9};iface=lo"
        ));
        assert!(is_group_endpoint("udp/224.0.0.224:7447#ttl=4#x;iface=lo"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447#ifacex=lo"));
        assert!(!is_group_endpoint("udp/224.0.0.224:7447#"));
        assert!(!is_group_endpoint("udp/iface=lo"));
        assert!(!is_group_endpoint("tcp/127.0.0.1:7447#iface=lo"));
        assert!(!is_group_endpoint(""));
    }

    /// A client whose connect locator names a group dials it, as pico's client opens a link of
    /// `_z_open_link`, which has no multicast or raweth link: the door reads it as it reads a
    /// unicast UDP endpoint out of the same interface, a dial it admits, asking for no membership,
    /// and a `reth/` locator is a scheme no link to dial opens. Turned red by a connect locator
    /// joined as a group under the policy off, or a dial's reading that refuses its interface.
    #[cfg(feature = "link-udp")]
    #[test]
    fn a_client_connecting_to_a_group_dials_it_as_a_unicast_endpoint() {
        let dialling =
            |endpoint: &str| requirement_of(&config(&[(Z_CONFIG_CONNECT_KEY, endpoint)]));
        let group = dialling("udp/224.0.0.224:7447#iface=lo");
        assert!(group.is_ok(), "{group:?}");
        assert_eq!(group, dialling("udp/127.0.0.1:7447#iface=lo"));
        assert!(
            !matches!(&group, Ok(got) if got.contains("\"multicast\"")),
            "{group:?}"
        );
        assert_eq!(
            dialling("reth/30:03:8c:c8:00:a2#iface=lo").unwrap_err().0,
            crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
        );
    }

    /// Under `connect-joins-group` on, a client whose connect locator names a group joins it: the
    /// door asks for the group's membership, or for the link-layer socket. Turned red by a connect
    /// locator read as a unicast dial under the policy on.
    #[cfg(all(feature = "connect-joins-group", feature = "config-policy"))]
    #[test]
    fn a_client_joining_the_group_it_connects_to_requires_its_membership() {
        let joining = |endpoint: &str| {
            let mut cfg = config(&[(Z_CONFIG_CONNECT_KEY, endpoint)]);
            cfg.policies
                .state_policy(b"connect-joins-group", b"on")
                .expect("a build with the capability allows the policy on");
            requirement_of(&cfg)
        };
        let got = joining("udp/224.0.0.224:7447#iface=lo").unwrap();
        assert!(got.contains("\"multicast\""), "{got}");
        #[cfg(all(feature = "raweth-transport", target_os = "linux"))]
        {
            let got = joining("reth/30:03:8c:c8:00:a2#iface=lo").unwrap();
            assert!(got.contains("\"raw-ethernet\""), "{got}");
        }
    }

    /// The door reads a dial with the function the open's dial reads it with (`dial_reader`),
    /// over the build's network and under the session's `dial-address-reader` policy: a host name
    /// is a dial that asks for the resolver on a host, and an address one that asks for none. Each
    /// refusal of the reading answers the code of zenoh-pico's open for it with its own reason: a
    /// host no resolver finds is generic, but for a `tls/` link, which looks its host up as it opens
    /// and fails to, as every other does. Under the
    /// policy off `127.1` is the C library's resolver's to read, an address; under it on it is no
    /// address by zenoh's grammar and no name, and is refused. Turned red by a door that reads a
    /// name apart from the open, that reads by another policy than the session's, or that answers
    /// a refusal of a name with the words or the code of another.
    #[test]
    fn the_door_reads_a_dial_as_the_open_reads_it() {
        use crate::result::Z_ERR_TRANSPORT_OPEN_FAILED as OPEN_FAILED;
        use wz_session_core::facilities::Endpoint;
        use wz_session_core::locator::Proto;
        use wz_session_core::transport_refusal::DialRefused;
        const OFF: Role = Role::Dial {
            reads_addresses: false,
        };

        assert!(resolves::<HostLinks>(), "a host build resolves");
        assert_eq!(
            read("tcp/router.example:7447", OFF),
            Ok(Ok(Endpoint::Ip {
                proto: Proto::Tcp,
                named: true,
            }))
        );
        assert_eq!(
            read("tcp/192.0.2.1:7447", OFF),
            Ok(Ok(Endpoint::Ip {
                proto: Proto::Tcp,
                named: false,
            }))
        );
        // An address is no name whichever reading hands it on, the resolver's in a build without
        // the reader of addresses: a `tls/` one is dialled, and asks for no name resolution.
        assert_eq!(
            read("tls/192.0.2.1:7447", OFF),
            Ok(Ok(Endpoint::Ip {
                proto: Proto::Tls,
                named: false,
            }))
        );
        assert_eq!(
            read("tcp/127.1:7447", OFF),
            Ok(Ok(Endpoint::Ip {
                proto: Proto::Tcp,
                named: false,
            }))
        );
        #[cfg(feature = "dial-address-reader")]
        assert_eq!(
            read(
                "tcp/127.1:7447",
                Role::Dial {
                    reads_addresses: true
                }
            ),
            Err(refused_reading(DialRefused::NoHost { as_it_opens: false })),
            "the policy on reads no address in 127.1"
        );
        // A `tls/` name is resolved as a `tcp/` one is, its channel checking the name written.
        assert_eq!(
            read("tls/router.example:7447", OFF),
            Ok(Ok(Endpoint::Ip {
                proto: Proto::Tls,
                named: true,
            }))
        );
        let no_host = |as_it_opens| DialRefused::NoHost { as_it_opens };
        for (why, answered, words) in [
            (DialRefused::NoResolver, OPEN_FAILED, "no resolver"),
            (no_host(true), OPEN_FAILED, "no address"),
            (no_host(false), crate::result::Z_ERR_GENERIC, "no address"),
            (
                DialRefused::BadValue,
                OPEN_FAILED,
                "a value its key does not take",
            ),
        ] {
            let (code, reason) = refused_reading(why);
            assert_eq!(code, answered, "{why:?}");
            assert!(reason.contains(words), "{why:?}: {reason}");
        }
    }

    /// A listened `reth/` endpoint is a group over raw Ethernet where the build joins one, which
    /// asks for the link-layer socket and no IP multicast; a build without the raweth transport
    /// has no link for the scheme. Turned red by a raweth group read as a UDP one, or by a build
    /// without the transport that takes it.
    #[cfg(feature = "peer")]
    #[test]
    fn a_listened_raweth_group_requires_the_raw_socket_or_is_unknown() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        let got = requirement_of(&config(&[(
            Z_CONFIG_LISTEN_KEY,
            "reth/30:03:8c:c8:00:a2#iface=lo",
        )]));
        if cfg!(feature = "raweth-transport") {
            let got = got.unwrap();
            assert!(got.contains("\"raw-ethernet\""), "{got}");
            assert!(!got.contains("\"multicast\""), "{got}");
        } else {
            assert_eq!(
                got.unwrap_err().0,
                crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
            );
        }
    }

    /// A listen endpoint the cooperative engine reads is answered with its socket.
    #[cfg(feature = "peer")]
    #[test]
    fn a_listener_on_an_address_requires_its_socket() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        let got = requirement_of(&config(&[(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7447")])).unwrap();
        assert!(
            got.starts_with("{\"requires\": [\"entropy\", \"sockets-tcp\", \"threads\"]"),
            "{got}"
        );
        // A listener's host is resolved before its socket is bound, as a dial's is; a short address
        // the resolver reads is no name.
        let named =
            requirement_of(&config(&[(Z_CONFIG_LISTEN_KEY, "tcp/router.example:7447")])).unwrap();
        assert!(
            named.starts_with(
                "{\"requires\": [\"entropy\", \"name-resolution\", \"sockets-tcp\", \"threads\"]"
            ),
            "{named}"
        );
        assert_eq!(
            requirement_of(&config(&[(Z_CONFIG_LISTEN_KEY, "tcp/127.1:7447")])),
            Ok(got)
        );
    }
}

/// The door against `z_open` on the same config: each config the open refuses before it opens a
/// link the door refuses with the open's own code, and a config the open opens the door answers.
/// The links' cases are the cooperative engine's, whose open reads each endpoint before it opens
/// one; a refusal of the reading is either engine's, the tokio engine's where it reads TLS
/// material.
#[cfg(test)]
mod against_the_open {
    use super::zext_config_get_device_requires;
    use crate::abi::{z_owned_config_t, z_owned_string_t};
    use crate::bytes::{z_string_drop, z_string_move};
    use crate::config::{
        z_config_default, z_config_drop, z_config_loan, z_config_loan_mut, z_config_move,
        zp_config_insert, Z_CONFIG_CONNECT_KEY,
    };
    use crate::result::{ZResult, Z_OK};
    use crate::session::{z_open, z_owned_session_t, z_session_drop, z_session_move};
    use alloc::ffi::CString;

    /// A config made through the C doors, holding `entries`.
    ///
    /// # Safety
    /// The caller lets go of the config it is handed.
    unsafe fn config(entries: &[(u8, &str)]) -> z_owned_config_t {
        let mut config = z_owned_config_t::null_value();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, value) in entries {
            let value = CString::new(*value).expect("no NUL");
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), *key, value.as_ptr()),
                Z_OK
            );
        }
        config
    }

    /// The code the door answers for `config`, which it lets go of.
    ///
    /// # Safety
    /// `config` is a live owned config of the caller's, handed over.
    unsafe fn door_of(mut config: z_owned_config_t) -> ZResult {
        let mut out = z_owned_string_t::null_value();
        let code = zext_config_get_device_requires(z_config_loan(&config), &mut out);
        z_string_drop(z_string_move(&mut out));
        z_config_drop(z_config_move(&mut config));
        code
    }

    /// The code `z_open` answers for `config`, which it consumes, the session it opened let go of.
    ///
    /// # Safety
    /// `config` is a live owned config of the caller's, handed over.
    unsafe fn open_of(mut config: z_owned_config_t) -> ZResult {
        let mut session = core::mem::MaybeUninit::<z_owned_session_t>::uninit();
        crate::session::z_internal_session_null(session.as_mut_ptr());
        let mut session = session.assume_init();
        let code = z_open(&mut session, z_config_move(&mut config), core::ptr::null());
        if code == Z_OK {
            z_session_drop(z_session_move(&mut session));
        }
        // The open consumed the config: dropping what it left is dropping nothing.
        z_config_drop(z_config_move(&mut config));
        code
    }

    /// The code the door answers for a config holding `entries`.
    fn door(entries: &[(u8, &str)]) -> ZResult {
        // SAFETY: the config is made here and handed to the door, which lets go of it.
        unsafe { door_of(config(entries)) }
    }

    /// The code `z_open` answers for a config holding `entries`.
    fn open(entries: &[(u8, &str)]) -> ZResult {
        // SAFETY: the config is made here and handed to the open, which consumes it.
        unsafe { open_of(config(entries)) }
    }

    /// A session the application drives is refused by both a config that names no locator, whose
    /// scout would wait for its answers. The CONTROLS are the same config of a session the library
    /// drives, and an application's that names one. Turned red by a refusal the open answers past
    /// its reading, which the door goes by.
    #[cfg(all(
        feature = "config-drive",
        feature = "link-tcp",
        any(feature = "scout", feature = "scout-mcu")
    ))]
    #[test]
    fn a_scout_the_application_would_wait_for_is_refused_by_both() {
        use crate::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        /// A config of `entries` whose session the application drives.
        ///
        /// # Safety
        /// The caller lets go of the config it is handed.
        unsafe fn driven(entries: &[(u8, &str)]) -> z_owned_config_t {
            let mut config = config(entries);
            let stated = z_config_loan_mut(&mut config);
            assert_eq!(zext_config_set_drive(stated, ZEXT_DRIVE_APPLICATION), Z_OK);
            config
        }
        let dials = [(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447")];
        // SAFETY: each config is made here and handed to one door, which lets go of it.
        unsafe {
            assert_eq!(door_of(config(&[])), Z_OK, "CONTROL: the library drives");
            assert_eq!(door_of(driven(&dials)), Z_OK, "CONTROL: a locator is named");
            assert_eq!(open_of(driven(&[])), ZEXT_ERR_UNSUPPORTED);
            assert_eq!(door_of(driven(&[])), ZEXT_ERR_UNSUPPORTED);
        }
    }

    /// A dial the open refuses before any link: a scheme the engine has no link for, a port it
    /// cannot dial, a config pair pico's reading refuses, and, under the `dial-address-reader`
    /// policy on, a text that names neither an address nor a host by zenoh's grammar (`127.1`). A
    /// host name is not among them on a host, nor is `127.1` under the policy off, where the C
    /// library's resolver reads it: the open hands it on, and what the network answers comes after
    /// the door (`a_name_the_reader_hands_on_is_the_resolvers_to_judge`). Turned red by a door
    /// that reads a dial by another policy than the open's.
    #[test]
    #[cfg(feature = "link-udp")]
    #[cfg(feature = "link-tcp")]
    fn a_dial_the_open_refuses_is_refused_with_its_code() {
        for endpoint in ["vsock/2:7447", "udp/127.0.0.1:0", "tcp/127.0.0.1:7447#tout"] {
            let entries = [(Z_CONFIG_CONNECT_KEY, endpoint)];
            let opened = open(&entries);
            assert_ne!(opened, Z_OK, "z_open of {endpoint} is refused");
            assert_eq!(
                door(&entries),
                opened,
                "the door answers {endpoint} as z_open does"
            );
        }
        #[cfg(feature = "config-policy")]
        {
            let entries = [(Z_CONFIG_CONNECT_KEY, "tcp/127.1:7447")];
            let reading = || config_under(&entries, "dial-address-reader", "on");
            if let Some(opening) = reading() {
                let asking = reading().expect("selected as for the open");
                // SAFETY: both configs are made here and handed over, each consumed by its call.
                let (opened, answered) = unsafe { (open_of(opening), door_of(asking)) };
                assert_ne!(opened, Z_OK, "z_open of 127.1 under the reader is refused");
                assert_eq!(answered, opened, "the door answers 127.1 as z_open does");
            }
        }
    }

    /// A config holding `entries` under the session's `policy` at `value`, or `None` where the
    /// build's domain holds no such value.
    #[cfg(feature = "config-policy")]
    fn config_under(entries: &[(u8, &str)], policy: &str, value: &str) -> Option<z_owned_config_t> {
        let (policy, value) = (
            CString::new(policy).expect("no NUL"),
            CString::new(value).expect("no NUL"),
        );
        // SAFETY: the config is made here and handed back, or let go of here when the policy is
        // refused; the two strings live across the call.
        unsafe {
            let mut config = config(entries);
            let selected = crate::config_policy::zext_config_set_policy(
                z_config_loan_mut(&mut config),
                policy.as_ptr(),
                value.as_ptr(),
            );
            if selected == Z_OK {
                Some(config)
            } else {
                z_config_drop(z_config_move(&mut config));
                None
            }
        }
    }

    /// A refusal's reason is the door's one opening and then what refused, the opening once.
    /// Turned red by a reason written without its opening, or with it twice.
    #[test]
    fn a_refusals_reason_is_the_opening_and_then_what_refused() {
        use crate::bytes::{z_string_data, z_string_len, z_string_loan};

        // SAFETY: the config is made here and let go of here; the string is read while it lives.
        let reason = unsafe {
            let mut config = config(&[(Z_CONFIG_CONNECT_KEY, "vsock/2:7447")]);
            let mut out = z_owned_string_t::null_value();
            let code = zext_config_get_device_requires(z_config_loan(&config), &mut out);
            assert_ne!(code, Z_OK, "CONTROL: the open refuses the config");
            let loaned = z_string_loan(&out);
            let bytes = core::slice::from_raw_parts(
                z_string_data(loaned).cast::<u8>(),
                z_string_len(loaned),
            );
            let reason = alloc::string::String::from_utf8(bytes.to_vec()).expect("UTF-8");
            z_string_drop(z_string_move(&mut out));
            z_config_drop(z_config_move(&mut config));
            reason
        };
        let refused = reason
            .strip_prefix(super::OPENING)
            .expect("the opening first");
        assert!(!refused.is_empty(), "{reason}");
        assert!(!refused.contains(super::OPENING), "{reason}");
    }

    /// A dial the reading refuses refuses the config beside one it takes, as the open refuses it,
    /// and of two refused the door answers the code of the first the open reads. Turned red by a door
    /// that passes over a dial it cannot read, or answers the last's code.
    #[test]
    fn a_dial_the_open_refuses_beside_one_it_takes_refuses_the_config() {
        let taken = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        let unknown = (Z_CONFIG_CONNECT_KEY, "vsock/2:7447");
        let unread = (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447#tout");
        let code = |(_, endpoint)| crate::endpoint::checked_endpoint(endpoint).unwrap_err();
        assert_ne!(code(unknown), code(unread), "CONTROL: two codes");
        assert_eq!(door(&[taken]), Z_OK, "CONTROL: the one it takes");
        assert_eq!(door(&[taken, unknown]), code(unknown));
        assert_eq!(door(&[unknown, taken]), code(unknown));
        // The last inserted is read first.
        assert_eq!(door(&[unknown, unread]), code(unread));
        assert_eq!(door(&[unread, unknown]), code(unknown));
    }

    /// A name the reader hands to the resolver is answered by the door however the resolver
    /// answers it: whether `router_1` names a host is the resolver's to say (DNS restricts no
    /// byte of a label, RFC 2181 section 11, and a hosts file or a local name service may name
    /// it), as zenoh-pico hands its host to `getaddrinfo` unread. What `z_open` answers then is
    /// the host resolver's answer, after the door, so it is not compared. Turned red by a door
    /// that judges the bytes of a name the resolver judges.
    #[test]
    fn a_name_the_reader_hands_on_is_the_resolvers_to_judge() {
        assert_eq!(door(&[(Z_CONFIG_CONNECT_KEY, "tcp/router_1:7447")]), Z_OK);
        // Under the `dial-address-reader` policy off, the default, a dial hands `127.1` to the C
        // library's resolver as zenoh-pico does
        // (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `hints.ai_flags = 0;`, no
        // `AI_NUMERICHOST`), which reads it as an address: the open dials it, and what it reaches
        // is the network's to answer.
        assert_eq!(door(&[(Z_CONFIG_CONNECT_KEY, "tcp/127.1:7447")]), Z_OK);
    }

    /// A listener the open opens is answered, on a host's name as on its address, and one it refuses
    /// is refused with its code. A short address is a host the system's resolver reads or does not,
    /// and the open answers as it does, zenoh-pico's too. Turned red by an open
    /// that listens on addresses alone (`peer` without `listen-host-names`) or answers a host apart
    /// from the resolver, or a door that refuses the host the open hands on.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_listener_is_answered_as_the_open_takes_it() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        use std::net::ToSocketAddrs;
        assert_eq!(
            crate::session::on_a_kept_port(|at| open(&[(Z_CONFIG_LISTEN_KEY, at)])),
            Z_OK
        );
        assert_eq!(door(&[(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7447")]), Z_OK);
        // A host the text names, and an address the resolver reads alone, as zenoh-pico's listen
        // hands every host to `getaddrinfo`.
        for (host, read) in [
            ("localhost", true),
            ("127.1", ("127.1", 0).to_socket_addrs().is_ok()),
        ] {
            let opened = crate::session::on_a_kept_port(|at| {
                open(&[(Z_CONFIG_LISTEN_KEY, &at.replace("127.0.0.1", host))])
            });
            assert_eq!(opened == Z_OK, read, "{host}: {opened}");
            let at = alloc::format!("tcp/{host}:7447");
            assert_eq!(door(&[(Z_CONFIG_LISTEN_KEY, &at)]), Z_OK, "{host}");
        }
        let refused = [(Z_CONFIG_LISTEN_KEY, "vsock/2:0")];
        let opened = open(&refused);
        assert_ne!(opened, Z_OK);
        assert_eq!(door(&refused), opened);
    }

    /// A stated id pico's reader cannot take is refused by the door as `z_open` refuses it, before
    /// anything is dialled. Turned red by a door that reads the config apart from the open, which
    /// reads no id.
    #[test]
    fn a_stated_id_the_open_refuses_is_refused_with_its_code() {
        let entries = [
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            (crate::config::Z_CONFIG_SESSION_ZID_KEY, "not-a-uuid"),
        ];
        let opened = open(&entries);
        assert_eq!(opened, crate::result::Z_EINVAL);
        assert_eq!(door(&entries), opened);
    }

    /// A config whose document asks for the program's transport, handed none, is refused for it
    /// before any TLS material is read, by the door and by `z_open` alike: its root certificate
    /// names a file that is not there, which the same config over the system's transport is
    /// refused for. Turned red by a reading that resolves the TLS material before it judges the
    /// transport. Only a build with a TLS backend reads that material (`resolve_session_tls` of a
    /// `tls/` link); one without has no link of such an endpoint, so there is no order to hold.
    #[cfg(all(
        feature = "app-transport",
        feature = "config-document",
        any(feature = "transport-link-tls", feature = "tls-mbedtls")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the control opens a root certificate file of the host's, which the interpreter keeps from its run"
    )]
    fn a_config_refused_for_its_transport_is_refused_before_its_tls_material_is_read() {
        use crate::config::Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY;
        use crate::config_policy::zext_config_apply_document;
        use crate::result::{Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE};
        /// A config dialling one address whose root certificate names a missing file, under
        /// `document`.
        ///
        /// # Safety
        /// The caller lets go of the config it is handed.
        unsafe fn made(document: &str) -> z_owned_config_t {
            let mut config = config(&[
                (Z_CONFIG_CONNECT_KEY, "tls/127.0.0.1:7447"),
                (
                    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
                    "/nonexistent/wz-door-root-ca.pem",
                ),
            ]);
            let document = CString::new(document).expect("no NUL");
            assert_eq!(
                zext_config_apply_document(z_config_loan_mut(&mut config), document.as_ptr()),
                Z_OK
            );
            config
        }
        let application = "{ zext: { transport: \"application\" } }";
        let system = "{ zext: { transport: \"system\" } }";
        // SAFETY: each config is made here and handed to one door, which lets go of it.
        unsafe {
            assert_eq!(door_of(made(application)), Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(open_of(made(application)), Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(door_of(made(system)), Z_EINVAL);
            assert_eq!(open_of(made(system)), Z_EINVAL);
        }
    }
}
