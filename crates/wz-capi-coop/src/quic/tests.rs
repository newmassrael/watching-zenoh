// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use std::net::{Ipv4Addr, SocketAddr};
use std::thread;
use std::time::{Duration, Instant};
use std::vec::Vec;

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use wz_link_quic::QuicError;
use wz_runtime_coop::quic_link::QuicOpen;
use wz_runtime_coop::stream_link::{DialPeer, StreamListen, StreamSocket};
use wz_runtime_posix::host;
use wz_session_core::locator::QuicStreams;
use wz_session_core::transport_refusal::LinkOpenError;

use super::*;

/// A root's PEM, and the PEM chain and key of a server it issued for 127.0.0.1.
struct Pem {
    root: Vec<u8>,
    chain: Vec<u8>,
    key: Vec<u8>,
}

fn pem() -> Pem {
    let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = CertificateParams::new(Vec::<std::string::String>::new()).expect("params");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = std::vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca = params.self_signed(&ca_key).expect("a root");
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = CertificateParams::new(Vec::<std::string::String>::new()).expect("params");
    params
        .subject_alt_names
        .push(SanType::IpAddress(Ipv4Addr::LOCALHOST.into()));
    params.extended_key_usages = std::vec![ExtendedKeyUsagePurpose::ServerAuth];
    let cert = params.signed_by(&key, &ca, &ca_key).expect("a server");
    Pem {
        root: ca.pem().into_bytes(),
        chain: cert.pem().into_bytes(),
        key: key.serialize_pem().into_bytes(),
    }
}

/// A config that dials with `roots` and listens with `listen`'s pair.
fn config(roots: Option<&Pem>, listen: Option<&Pem>) -> CapiTlsConfig {
    CapiTlsConfig {
        root_ca_pem: roots.map(|pem| pem.root.clone()),
        listen_cert_pem: listen.map(|pem| pem.chain.clone()),
        listen_key_pem: listen.map(|pem| pem.key.clone().into()),
        verify_name_on_connect: true,
        ..CapiTlsConfig::default()
    }
}

/// `pem` cut before its last end marker, as a PEM reader finds a section that does not end.
fn cut(pem: &[u8]) -> Vec<u8> {
    let text = core::str::from_utf8(pem).expect("PEM text");
    pem[..text.rfind("-----END").expect("an end marker")].to_vec()
}

fn host(config: &CapiTlsConfig) -> QuicHost<host::UdpSocket> {
    QuicHost::new((), quic_tls(config).expect("the config's TLS"))
}

const LOOPBACK: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// Whether a dial of `dialler` reaches a listener of `listener` and the listener takes it, within
/// five seconds: `Err` with the dial's failure. The connection the listener takes is held until
/// the dial is answered, as a link holds it: dropping it closes it under the dial.
fn reaches(
    dialler: &QuicHost<host::UdpSocket>,
    listener: &QuicHost<host::UdpSocket>,
) -> Result<(), QuicError> {
    reaches_for(dialler, DialPeer::NONE, listener, ("", None))
}

/// [`reaches`], the dial made of `peer` and the listener for the text `endpoint` in `row`.
fn reaches_for<D: QuicMaterial, L: QuicMaterial>(
    dialler: &QuicHost<host::UdpSocket, D>,
    peer: DialPeer<'_>,
    listener: &QuicHost<host::UdpSocket, L>,
    (endpoint, row): (&str, Option<usize>),
) -> Result<(), QuicError> {
    let listening = listener
        .listen(LOOPBACK, QuicStreams::DEFAULT.into(), endpoint, row)
        .expect("a listener");
    let mut dial = dialler
        .dial(listening.local(), QuicStreams::DEFAULT.into(), peer)
        .expect("a dial");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut taken = None;
    loop {
        // Every call drives the listener's endpoint, which the connection it took shares.
        if let Some(connection) = listening.accepted().expect("a sound listener") {
            taken = Some(connection);
        }
        if dial.connected()? && taken.is_some() {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "no answer within the bound");
        thread::sleep(Duration::from_millis(1));
    }
}

/// The config's material makes the dial and the listener of a `quic/` link that meet over the
/// host's sockets, and a dial whose roots do not reach the listener's chain is refused. Turned red
/// by a dial or a listener made from the other role's material, or one that takes a chain no root
/// vouches for.
#[test]
fn a_configs_material_makes_the_quic_dial_and_listener_that_meet() {
    let ours = pem();
    let theirs = pem();
    let both = host(&config(Some(&ours), Some(&ours)));
    assert_eq!(reaches(&both, &both), Ok(()));
    let stranger = host(&config(Some(&theirs), None));
    assert!(reaches(&stranger, &both).is_err());
}

/// Each `quic/` endpoint with material of its own is dialled or listened on with it, and every
/// other link with the session's: a dial in its own row verifies by the roots its text states where
/// the session's do not vouch for the listener, the same text in another row and another text by the
/// session's, and of the listeners at one address whose port the system picks each row presents its
/// own chain. An endpoint of another scheme gives a `quic/` link nothing. Turned red by a dial or a
/// listener made of the session's material whatever its endpoint states
/// (`QuicMaterial for HostQuic`), an endpoint found by its text alone, or a `tls/` endpoint kept
/// (`with_endpoints`).
#[test]
fn a_quic_endpoints_own_material_makes_its_own_link_and_no_other() {
    const ANY: &str = "quic/127.0.0.1:0";
    const OWN: &str = "quic/127.0.0.1:0#root_ca_certificate_raw=x";
    let ours = pem();
    let theirs = pem();
    let second = pem();
    let endpoint = |role, row, endpoint: &str, tls| EndpointTls {
        role,
        row,
        endpoint: endpoint.into(),
        tls,
        dials: true,
        handshake_timeout_ms: None,
    };
    let of = |session: CapiTlsConfig, endpoints| {
        let tls = HostQuic::from_session(&SessionTls {
            session,
            endpoints,
            ..SessionTls::default()
        })
        .expect("the TLS");
        QuicHost::<host::UdpSocket, HostQuic>::new((), tls)
    };
    let dialler = of(
        config(Some(&theirs), None),
        std::vec![
            endpoint(
                TlsRole::Dial,
                0,
                "tls/127.0.0.1:0",
                config(Some(&ours), None)
            ),
            endpoint(TlsRole::Dial, 1, OWN, config(Some(&ours), None)),
        ],
    );
    let listener = host(&config(None, Some(&ours)));
    let dialled = |row, text| {
        let peer = DialPeer::in_row(text, row);
        reaches_for(&dialler, peer, &listener, ("", None))
    };
    assert_eq!(dialled(1, OWN), Ok(()));
    assert!(dialled(0, OWN).is_err(), "the row is another endpoint's");
    assert!(dialled(1, ANY).is_err());
    assert!(
        dialled(0, "tls/127.0.0.1:0").is_err(),
        "another link's material"
    );

    let listeners = of(
        config(None, Some(&theirs)),
        std::vec![
            endpoint(TlsRole::Listen, 0, ANY, config(None, Some(&ours))),
            endpoint(TlsRole::Listen, 1, ANY, config(None, Some(&second))),
        ],
    );
    let chains = [&ours, &second, &theirs];
    for (row, presented) in chains.iter().enumerate() {
        for roots in chains {
            let dialler = host(&config(Some(roots), None));
            let met = reaches_for(&dialler, DialPeer::NONE, &listeners, (ANY, Some(row)));
            assert_eq!(
                met.is_ok(),
                core::ptr::eq(*presented, roots),
                "row {row}: {met:?}"
            );
        }
    }
}

/// An endpoint told to close its links at their peer's expiry gives its own link the wall clock it
/// reads that expiry against, a dial's and a listener's alike, and the session's links none.
/// Turned red by an endpoint's own TLS made without its config's switch (`own_dial`, `own_listen`).
#[cfg(feature = "link-expiry")]
#[test]
fn an_endpoint_that_closes_at_expiry_gives_its_own_link_the_clock() {
    let ours = pem();
    let closing = |role, endpoint: &str| EndpointTls {
        role,
        row: 0,
        endpoint: endpoint.into(),
        tls: CapiTlsConfig {
            close_link_on_expiration: true,
            ..config(Some(&ours), Some(&ours))
        },
        dials: true,
        handshake_timeout_ms: None,
    };
    let own = "quic/127.0.0.1:0";
    let tls = HostQuic::from_session(&SessionTls {
        session: config(Some(&ours), Some(&ours)),
        endpoints: std::vec![closing(TlsRole::Dial, own), closing(TlsRole::Listen, own)],
        ..SessionTls::default()
    })
    .expect("the TLS");
    let clocked = |tls: Option<&QuicTls>| tls.map(|tls| tls.expiry_clock().is_some());
    assert_eq!(clocked(tls.of_dial(DialPeer::in_row(own, 0))), Some(true));
    assert_eq!(clocked(tls.of_dial(DialPeer::NONE)), Some(false));
    assert_eq!(clocked(tls.of_listen(own, Some(0))), Some(true));
    assert_eq!(clocked(tls.of_listen(own, Some(1))), Some(false));
}

/// The listeners of a session are refused by the first QUIC one whose text says its datagrams' size
/// wrong, a text of another link's keys passed over (the CONTROL). Turned red by a listener not
/// asked (`listeners_tuned`).
#[test]
fn a_quic_listener_whose_tuning_is_no_value_is_told() {
    let listen = |endpoints: [&str; 2]| listeners_tuned(&endpoints.map(String::from));
    let other = "tcp/127.0.0.1:0#initial_mtu=wide";
    assert_eq!(
        listen([other, "quic/127.0.0.1:0#initial_mtu=1400"]),
        Ok(()),
        "CONTROL"
    );
    for quic in ["quic", "quic-datagram"] {
        let stated = std::format!("{quic}/127.0.0.1:0#initial_mtu=wide");
        let said = "could not parse QUIC endpoint's initial_mtu value `wide`: \
                    invalid digit found in string";
        assert_eq!(listen([other, &stated]), Err(said.into()));
    }
}

/// Made for links that read their material where each is made, an endpoint's dial its material
/// cannot make, or one told its files were not read, is refused as it is dialled while the
/// session's other dials are made; an endpoint's listener that cannot be made refuses the value and
/// names its row, and the session's own names none. Turned red by an endpoint's dial that refuses
/// the value or falls to the session's TLS, or a refusal that names another's listener.
#[test]
fn a_quic_endpoint_that_cannot_be_made_fails_alone_or_is_named() {
    let ours = pem();
    let broken = CapiTlsConfig {
        root_ca_pem: Some(cut(&ours.root)),
        ..CapiTlsConfig::default()
    };
    let dial = |row, tls, dials| EndpointTls {
        role: TlsRole::Dial,
        row,
        endpoint: "quic/127.0.0.1:0".into(),
        tls,
        dials,
        handshake_timeout_ms: None,
    };
    let tls = SessionTls {
        session: config(Some(&ours), None),
        endpoints: std::vec![
            dial(0, broken, true),
            dial(1, config(Some(&ours), None), false)
        ],
        ..SessionTls::default()
    };
    assert!(matches!(
        HostQuic::from_session(&tls),
        Err(HostTlsError::Material(_))
    ));
    let made = HostQuic::from_session_at_link(&tls, true).expect("a dial fails alone");
    let host = QuicHost::<host::UdpSocket, HostQuic>::new((), made);
    let listening = self::host(&config(None, Some(&ours)))
        .listen(LOOPBACK, QuicStreams::DEFAULT.into(), "", None)
        .expect("a listener");
    let dialled = |row| {
        let peer = DialPeer::in_row("quic/127.0.0.1:0", row);
        host.dial(listening.local(), QuicStreams::DEFAULT.into(), peer)
            .map(|_| ())
    };
    assert_eq!(dialled(0), Err(LinkOpenError::Unsupported));
    assert_eq!(dialled(1), Err(LinkOpenError::Unsupported));
    assert_eq!(dialled(2), Ok(()), "the session's own dial");

    let broken = CapiTlsConfig {
        listen_cert_pem: Some(cut(&ours.chain)),
        ..config(None, Some(&ours))
    };
    let own = SessionTls {
        session: config(None, Some(&ours)),
        endpoints: std::vec![EndpointTls {
            role: TlsRole::Listen,
            row: 3,
            endpoint: "quic/127.0.0.1:0".into(),
            tls: broken.try_clone().expect("the heap has room"),
            dials: true,
            handshake_timeout_ms: None,
        }],
        ..SessionTls::default()
    };
    let refused = |tls: &SessionTls| {
        HostQuic::from_session_at_link(tls, true)
            .err()
            .map(|refused| refused.listener)
    };
    assert_eq!(refused(&own), Some(Some(3)));
    let sessions = SessionTls::from(broken);
    assert_eq!(refused(&sessions), Some(None));
}

/// A session's material that only a found node's dial is made of (`SessionTls::dial`) refuses that
/// dial and not the session, where it makes no dial or could not be read, and an unread one is not
/// dialled with the public authorities in its place. The CONTROL is the same material of a stated
/// dial. Turned red by `HostQuic::from_session` reading the material alone.
#[test]
fn a_found_nodes_quic_dial_is_refused_alone() {
    let ours = pem();
    let whole = config(Some(&ours), None);
    let broken = CapiTlsConfig {
        root_ca_pem: Some(cut(&ours.chain)),
        ..CapiTlsConfig::default()
    };
    let listening = host(&config(None, Some(&ours)))
        .listen(LOOPBACK, QuicStreams::DEFAULT.into(), "", None)
        .expect("a listener");
    let dialled = |session: &CapiTlsConfig, dial| {
        let tls = SessionTls {
            session: session.try_clone().expect("the heap has room"),
            dial,
            ..SessionTls::default()
        };
        HostQuic::from_session(&tls).ok().map(|made| {
            QuicHost::<host::UdpSocket, HostQuic>::new((), made)
                .dial(
                    listening.local(),
                    QuicStreams::DEFAULT.into(),
                    DialPeer::NONE,
                )
                .map(|_| ())
        })
    };
    let refused = Some(Err(LinkOpenError::Unsupported));
    assert_eq!(dialled(&broken, SessionDial::Stated), None, "CONTROL");
    assert_eq!(dialled(&broken, SessionDial::Found), refused);
    assert_eq!(dialled(&whole, SessionDial::Found), Some(Ok(())));
    assert_eq!(
        dialled(&CapiTlsConfig::default(), SessionDial::Unread),
        refused
    );
}

/// A `quic/` dial's socket and a listener's are placed as their endpoints state, read back from the
/// kernel: the listener's on the device it names, the dial's at the address it binds by, each with
/// its mark. A dial and a listener whose endpoint names a device and an address both open nothing.
/// Turned red by a host that binds a QUIC socket without its endpoint's place.
#[cfg(all(feature = "link-socket-place", target_os = "linux"))]
#[test]
fn a_quic_links_sockets_are_placed_as_their_endpoints_state() {
    use wz_host_test_support::socket_place::{of, Place};
    use wz_runtime_coop::session_drive::WaitOn;

    let held = |on: Option<WaitOn>| -> Place {
        let Some(WaitOn::Socket(fd)) = on else {
            panic!("a socket names itself, not {on:?}");
        };
        of(fd.try_into().expect("a descriptor's number"))
    };
    let ours = pem();
    let host = host(&config(Some(&ours), Some(&ours)));
    let carriage = QuicStreams::DEFAULT;
    let listening = host
        .listen(
            LOOPBACK,
            carriage.into(),
            "quic/127.0.0.1:0#iface=lo;dscp=0x28",
            None,
        )
        .expect("a placed listener");
    let to = listening.local();
    let placed = held(listening.input_wait());
    assert_eq!((placed.device.as_str(), placed.class), ("lo", 0x28));
    let dial = |config: &str| {
        let endpoint = std::format!("quic/{to}#{config}");
        host.dial(to, carriage.into(), DialPeer::of(&endpoint))
    };
    let near = dial("bind=127.0.0.2:0;dscp=0x50").expect("a dial from an address of its own");
    let placed = held(near.input_wait());
    assert_eq!((placed.device.as_str(), placed.class), ("", 0x50));
    assert_eq!(*placed.local.ip(), Ipv4Addr::new(127, 0, 0, 2));

    let both = "iface=lo;bind=127.0.0.2:0";
    assert!(matches!(dial(both), Err(LinkOpenError::Unsupported)));
    let endpoint = std::format!("quic/127.0.0.1:0#{both}");
    assert!(matches!(
        host.listen(LOOPBACK, carriage.into(), &endpoint, None),
        Err(LinkOpenError::Unsupported)
    ));
}

/// A dial's roots that hold no certificate are the public authorities alone, unless the config
/// refuses such roots (`refuse_empty_roots`, the `tls-empty-roots-refused` policy): the TLS is
/// made, and its dial does not reach a listener whose chain no public authority vouches for, where
/// a dial with the listener's root does (the CONTROL). A mutual listener refuses such roots either
/// way, and a mutual config that only dials reads them as a dial. Turned red by a dial's roots read
/// as a listener's (`dial_trust` asking `RustlsTls::roots`), by a refusal that ignores the config,
/// or by roots read for a listener the config does not make (`listen_trust`).
#[test]
fn a_dials_roots_that_hold_no_certificate_are_the_public_authorities() {
    let ours = pem();
    let listener = host(&config(None, Some(&ours)));
    assert_eq!(
        reaches(&host(&config(Some(&ours), None)), &listener),
        Ok(()),
        "CONTROL"
    );
    let empty = CapiTlsConfig {
        root_ca_pem: Some(Vec::new()),
        verify_name_on_connect: true,
        ..CapiTlsConfig::default()
    };
    assert!(
        reaches(&host(&empty), &listener).is_err(),
        "a public authority vouched for a chain of its own root"
    );
    let refused = CapiTlsConfig {
        refuse_empty_roots: true,
        ..empty.try_clone().expect("the heap has room")
    };
    assert!(matches!(quic_tls(&refused), Err(HostTlsError::Material(_))));
    for refuse_empty_roots in [false, true] {
        let mutual_listener = CapiTlsConfig {
            require_client_auth: true,
            root_ca_pem: Some(Vec::new()),
            refuse_empty_roots,
            ..config(None, Some(&ours))
        };
        assert!(
            matches!(quic_tls(&mutual_listener), Err(HostTlsError::Material(_))),
            "a mutual listener with nothing to verify a client by, refusing such roots: {refuse_empty_roots}"
        );
    }
    let mutual_dial = CapiTlsConfig {
        require_client_auth: true,
        connect_cert_pem: Some(ours.chain.clone()),
        connect_key_pem: Some(ours.key.clone().into()),
        ..empty
    };
    assert!(quic_tls(&mutual_dial).is_ok());
}

/// A role whose material the config does not give is not carried: no listener without a pair, and
/// half a pair or a mutual listener without roots refuses the value. Turned red by a listener made
/// with no certificate, or half a pair taken for none.
#[test]
fn a_role_the_config_gives_no_material_for_is_refused() {
    let ours = pem();
    let dial_only = host(&config(Some(&ours), None));
    assert!(matches!(
        dial_only.listen(LOOPBACK, QuicStreams::DEFAULT.into(), "", None),
        Err(LinkOpenError::Unsupported)
    ));
    let half = CapiTlsConfig {
        listen_cert_pem: Some(ours.chain.clone()),
        ..CapiTlsConfig::default()
    };
    assert!(matches!(quic_tls(&half), Err(HostTlsError::Config(_))));
    let mutual = CapiTlsConfig {
        require_client_auth: true,
        ..config(None, Some(&ours))
    };
    assert!(matches!(quic_tls(&mutual), Err(HostTlsError::Config(_))));
}

/// A PEM of the material that makes nothing is refused with which PEM it is and its reader's own
/// error, apart from the library's refusal: a chain cut before its end, a key PEM that holds no
/// key, and roots cut before their end; the whole material is the control. Turned red by
/// `RustlsTls::identity` or `RustlsTls::roots` folding a material error into `HostTlsError::Tls`.
#[test]
fn a_pem_that_makes_nothing_is_refused_by_which_pem_and_why() {
    use wz_tls_rustls::{MaterialCause, MaterialPart};

    let ours = pem();
    assert!(
        quic_tls(&config(Some(&ours), Some(&ours))).is_ok(),
        "CONTROL"
    );
    let refused = |config: &CapiTlsConfig| match quic_tls(config) {
        Err(HostTlsError::Material(error)) => Some((error.part, error.cause)),
        _ => None,
    };
    let chain = CapiTlsConfig {
        listen_cert_pem: Some(cut(&ours.chain)),
        ..config(Some(&ours), Some(&ours))
    };
    assert!(matches!(
        refused(&chain),
        Some((MaterialPart::Chain, MaterialCause::Pem(_)))
    ));
    let key = CapiTlsConfig {
        listen_key_pem: Some(ours.chain.clone().into()),
        ..config(Some(&ours), Some(&ours))
    };
    assert!(matches!(
        refused(&key),
        Some((MaterialPart::Key, MaterialCause::Pem(_)))
    ));
    let roots = CapiTlsConfig {
        root_ca_pem: Some(cut(&ours.root)),
        ..config(Some(&ours), Some(&ours))
    };
    assert!(matches!(
        refused(&roots),
        Some((MaterialPart::Roots, MaterialCause::Pem(_)))
    ));
}

/// The PEM of a refused material that is at fault is told apart, and none of a material that is not:
/// roots that hold no certificate only for a caller that refuses them, a chain and a key by the one
/// of the two that holds nothing, and a key that is another chain's as no pair of it. Turned red by
/// `RustlsTls::pair_fault` answering another part than the one refused, or by `RustlsTls::roots_fault`
/// taking no word of its caller's.
#[test]
fn the_pem_at_fault_is_told_apart_from_the_rest() {
    use crate::tls::PemFault;

    let (ours, other) = (pem(), pem());
    let key = |bytes: &[u8]| bytes.to_vec().into();
    let roots = |pem: &[u8], refuses| RustlsTls::roots_fault(pem, refuses).map(|(at, _)| at);
    let pair = |chain: &[u8], own: &[u8]| RustlsTls::pair_fault(chain, &key(own)).map(|(at, _)| at);
    const TEXT: &[u8] = b"a note, and no PEM";
    assert_eq!(roots(&ours.root, true), None, "CONTROL");
    assert_eq!(roots(TEXT, true), Some(PemFault::NoCertificate));
    assert_eq!(roots(TEXT, false), None);
    assert_eq!(
        roots(&cut(&ours.root), false),
        Some(PemFault::NoCertificate)
    );
    assert_eq!(pair(&ours.chain, &ours.key), None, "CONTROL");
    assert_eq!(pair(TEXT, &ours.key), Some(PemFault::NoCertificate));
    assert_eq!(pair(&ours.chain, TEXT), Some(PemFault::NoKey));
    assert_eq!(pair(&ours.chain, &other.key), Some(PemFault::NotAPair));
}

/// Made for links that read their material where each is made, a dial whose half the material
/// cannot make, or one told its files were not read, leaves the value with its listener and no
/// dial; a listener's half that cannot be made still refuses the value; the whole material makes
/// both (the control). Turned red by `HostTls::from_config_at_link` or `quic_tls_at_link`
/// refusing the value for its dial, or keeping a dial of the public roots in place of the unread
/// ones.
#[test]
fn material_read_at_the_link_drops_a_dial_it_cannot_make_and_keeps_the_listener() {
    use crate::tls::HostTls;
    let at_link = |config: &CapiTlsConfig, dials: bool| {
        HostTls::<host::TcpDial, host::Clock, RustlsTls>::from_config_at_link(
            host::TcpDial::DEFAULT,
            config,
            1_000,
            &host::Clock,
            dials,
        )
    };
    let ours = pem();
    let whole = config(Some(&ours), Some(&ours));
    let made = at_link(&whole, true).expect("CONTROL");
    assert!(made.dial_roots().is_some(), "CONTROL");
    let made = quic_tls_at_link(&whole, true).expect("CONTROL");
    assert!(
        made.client().is_some() && made.server().is_some(),
        "CONTROL"
    );

    let unread = at_link(&whole, false).expect("the listener is made");
    assert!(unread.dial_roots().is_none() && unread.carries_any());
    let unread = quic_tls_at_link(&whole, false).expect("the listener is made");
    assert!(unread.client().is_none() && unread.server().is_some());

    let broken_roots = CapiTlsConfig {
        root_ca_pem: Some(cut(&ours.root)),
        ..whole.try_clone().expect("the heap has room")
    };
    let made = at_link(&broken_roots, true).expect("the listener is made");
    assert!(made.dial_roots().is_none() && made.carries_any());
    let made = quic_tls_at_link(&broken_roots, true).expect("the listener is made");
    assert!(made.client().is_none() && made.server().is_some());
    assert!(matches!(
        quic_tls(&broken_roots),
        Err(HostTlsError::Material(_))
    ));

    let broken_chain = CapiTlsConfig {
        listen_cert_pem: Some(cut(&ours.chain)),
        ..whole.try_clone().expect("the heap has room")
    };
    assert!(matches!(
        at_link(&broken_chain, true),
        Err(HostTlsError::Material(_))
    ));
    assert!(matches!(
        quic_tls_at_link(&broken_chain, true),
        Err(HostTlsError::Material(_))
    ));
}
