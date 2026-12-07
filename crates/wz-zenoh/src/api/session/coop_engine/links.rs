// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links a session of the cooperative engine opens over: the host's sockets ([`super::host`]),
//! with the secure channel's `tls/` links over its TCP where the build carries them
//! (`transport_tls`) and its QUIC connections over its UDP beside them (`transport_quic`), both
//! made of the one certificate material the document states (`transport/link/tls`), as zenoh feeds
//! one TLS block to both links. Material that cannot make a channel refuses the open, and never
//! leaves a session without the protection the document asked for.

use wz_open_plan::open_plan::OpenPlan;
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_platform::tls_material::CapiTlsConfig;
use zenoh_result::ZResult;

use super::host;

// How the host opens the connections a secure channel runs over.
#[cfg(all(feature = "transport_tls", not(windows)))]
use wz_runtime_posix::stream::PosixTcpDial as TcpDial;
#[cfg(all(feature = "transport_tls", windows))]
use wz_runtime_posix::windows::stream::WindowsTcpDial as TcpDial;

// The datagram sockets the host's QUIC connections run over.
#[cfg(all(feature = "transport_quic", not(windows)))]
use wz_runtime_posix::net::PosixUdpSocket as Udp;
#[cfg(all(feature = "transport_quic", windows))]
use wz_runtime_posix::windows::net::WindowsUdpSocket as Udp;

/// The host's links, whose `tls/` links run over the secure channel where the build has it.
#[cfg(feature = "transport_tls")]
type Secured = <host::Links as wz_capi_coop::ComposedLinks>::WithTls<
    wz_capi_coop::tls::HostTls<TcpDial, host::Clock>,
>;
#[cfg(not(feature = "transport_tls"))]
type Secured = host::Links;

/// [`Secured`] holding their sockets in a place that holds a QUIC connection too, which they place
/// for the QUIC links beside them.
#[cfg(feature = "transport_quic")]
type Placed = <Secured as wz_capi_coop::ComposedLinks>::PlacedIn<
    wz_capi_coop::OneOf<
        <Secured as wz_capi_coop::ComposedLinks>::Place,
        wz_capi_coop::quic::QuicConnection<Udp>,
    >,
>;

/// The links a session opens over: [`Secured`], and the host's QUIC connections beside them where
/// the build has them.
#[cfg(feature = "transport_quic")]
pub(super) type Links = wz_capi_coop::quic::WithQuic<Placed, Udp>;
#[cfg(not(feature = "transport_quic"))]
pub(super) type Links = Secured;

/// The links a session of `plan` opens over, whose timers read `clock`: the host's, over the
/// secure channel and beside the QUIC connections the build carries, made of the plan's
/// certificate material. An inbound `tls/` handshake is given the time the plan gives an accepted
/// link's (`transport/unicast/accept_timeout`), as the session's own handshake is.
pub(super) fn made(plan: &OpenPlan, clock: &host::Clock) -> ZResult<Links> {
    let links = host::links(&plan.session_policy);
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let material = material(plan)?;
    #[cfg(feature = "transport_tls")]
    let links = links.with_tls(
        wz_capi_coop::tls::HostTls::from_config(TcpDial, &material, plan.accept.timeout_ms, clock)
            .map_err(|refused| {
                zerror!("`transport/link/tls` cannot make the `tls/` link's channel: {refused}")
            })?,
    );
    #[cfg(feature = "transport_quic")]
    let links = {
        let tls = wz_capi_coop::quic::quic_tls(&material).map_err(|refused| {
            zerror!("`transport/link/tls` cannot make the `quic/` link's TLS: {refused}")
        })?;
        wz_capi_coop::quic::with_quic::<Placed, Udp>(links.placed_in(), (), tls).waited_by_owner()
    };
    #[cfg(not(feature = "transport_tls"))]
    let _ = clock;
    #[cfg(not(any(feature = "transport_tls", feature = "transport_quic")))]
    let _ = plan;
    Ok(links)
}

/// The scheme of a listener the secure links carry.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Secure {
    #[cfg(feature = "transport_tls")]
    Tls,
    #[cfg(feature = "transport_quic")]
    Quic,
}

/// The scheme and the address of `endpoint` when it is a listener this build's secure links
/// carry: the address as the locator states it, before its metadata and its configuration.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn secure_listener(endpoint: &str) -> Option<(Secure, &str)> {
    let (scheme, rest) = endpoint.split_once('/')?;
    let secure = match scheme {
        #[cfg(feature = "transport_tls")]
        "tls" => Secure::Tls,
        #[cfg(feature = "transport_quic")]
        "quic" => Secure::Quic,
        _ => return None,
    };
    let address = rest.split(['?', '#']).next().unwrap_or(rest);
    Some((secure, address))
}

/// The material a session's secure links are made of: the plan's, where the plan states a
/// `tls/` or `quic/` listener; and without the listener's half where it states none, which
/// upstream reads only as it makes such a listener, so a session that states half a listener's
/// material and listens on no secure port opens, as upstream's does. A stated listener whose half
/// lacks what upstream's server reads refuses the open in upstream's words, at the first such
/// listener (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
/// `.map_err(|e| zerror!("Cannot create a new TLS listener on {addr}. {e}"))?;`,
/// `io/zenoh-link-commons/src/quic/unicast.rs` @
/// `.map_err(|e| zerror!("Cannot create a new QUIC listener on {addr}: {e}"))?;`).
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn material(plan: &OpenPlan) -> ZResult<std::borrow::Cow<'_, CapiTlsConfig>> {
    let Some((secure, address)) = plan.listen.iter().find_map(|at| secure_listener(at)) else {
        return Ok(std::borrow::Cow::Owned(CapiTlsConfig {
            listen_cert_pem: None,
            listen_key_pem: None,
            ..plan.tls.clone()
        }));
    };
    let Some(why) = listen_half_refused(&plan.tls) else {
        return Ok(std::borrow::Cow::Borrowed(&plan.tls));
    };
    let addr = resolved(secure, address)?;
    match secure {
        #[cfg(feature = "transport_tls")]
        Secure::Tls => Err(zerror!("Cannot create a new TLS listener on {addr}. {why}").into()),
        #[cfg(feature = "transport_quic")]
        Secure::Quic => Err(zerror!("Cannot create a new QUIC listener on {addr}: {why}").into()),
    }
}

/// The address upstream names a `secure` listener at `address` by: the first the host resolves it
/// to, which it does before it reads the material, so a name that resolves to nothing refuses in
/// those words first (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `None => bail!("Couldn't resolve TLS locator address: {}", address),`,
/// `io/zenoh-link-commons/src/quic/utils.rs` @
/// `None => bail!("Couldn't resolve QUIC locator address: {}", address),`), and a lookup that fails
/// refuses with the host's own error, as upstream's `?` on it does.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn resolved(secure: Secure, address: &str) -> ZResult<std::net::SocketAddr> {
    let found = std::net::ToSocketAddrs::to_socket_addrs(address)?.next();
    found.ok_or_else(|| {
        let scheme = match secure {
            #[cfg(feature = "transport_tls")]
            Secure::Tls => "TLS",
            #[cfg(feature = "transport_quic")]
            Secure::Quic => "QUIC",
        };
        zerror!("Couldn't resolve {scheme} locator address: {address}").into()
    })
}

/// Why upstream's server makes no listener of `tls`'s listener half, in its words and in the
/// order it reads the half (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `bail!("No private key found for TLS server.");`): its key, then its chain, then a private key
/// among the key's PEM blocks, then the roots mutual TLS verifies a client by. `None` for a half
/// that passes those reads; the library judges the rest.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn listen_half_refused(tls: &CapiTlsConfig) -> Option<&'static str> {
    // The labels of the PEM blocks upstream reads a server's key from: RSA, PKCS #8 and SEC1.
    const KEY_LABELS: [&[u8]; 3] = [
        b"-----BEGIN RSA PRIVATE KEY-----",
        b"-----BEGIN PRIVATE KEY-----",
        b"-----BEGIN EC PRIVATE KEY-----",
    ];
    let Some(key) = tls.listen_key_pem.as_deref() else {
        return Some("Missing TLS private key.");
    };
    if key.is_empty() {
        return Some("Empty TLS key.");
    }
    if tls.listen_cert_pem.is_none() {
        return Some("Missing tls certificates.");
    }
    let holds_key = KEY_LABELS
        .iter()
        .any(|label| key.windows(label.len()).any(|block| block == *label));
    if !holds_key {
        return Some("No private key found for TLS server.");
    }
    if tls.require_client_auth && tls.root_ca_pem.is_none() {
        return Some("Missing root certificates while mTLS is enabled.");
    }
    None
}

#[cfg(all(test, any(feature = "transport_tls", feature = "transport_quic")))]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use rcgen::{
        BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair,
        KeyUsagePurpose, SanType,
    };
    use zenoh_core::Wait;

    use crate::api::config::Config;

    /// The PEM files of a root and of the chain and key of a server it issued for 127.0.0.1, in a
    /// directory of their own that goes with the value.
    struct Material(PathBuf);

    impl Material {
        fn issued(name: &str) -> Self {
            let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
            let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
            let ca = params.self_signed(&ca_key).expect("a root");
            let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
            let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
            params
                .subject_alt_names
                .push(SanType::IpAddress(std::net::Ipv4Addr::LOCALHOST.into()));
            params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            let chain = params.signed_by(&key, &ca, &ca_key).expect("a server");
            let dir = std::env::temp_dir()
                .join(format!("wz-zenoh-coop-links-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("a directory of the test's");
            for (file, pem) in [
                ("root.pem", ca.pem()),
                ("chain.pem", chain.pem()),
                ("key.pem", key.serialize_pem()),
            ] {
                std::fs::write(dir.join(file), pem).expect("the PEM is written");
            }
            Self(dir)
        }

        fn path(&self, file: &str) -> String {
            self.0.join(file).display().to_string()
        }
    }

    impl Drop for Material {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A loopback port nothing holds for TCP or UDP, below every platform's ephemeral range, each
    /// handed out once, as the tests of a process run side by side.
    fn free_port() -> u16 {
        use std::sync::atomic::{AtomicU16, Ordering};

        static HANDED_OUT: AtomicU16 = AtomicU16::new(0);
        let start = 34_000 + (std::process::id() % 2_000) as u16;
        (0..2_000)
            .map(|_| start + HANDED_OUT.fetch_add(1, Ordering::Relaxed) % 2_000)
            .find(|port| {
                std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok()
                    && std::net::UdpSocket::bind(("127.0.0.1", *port)).is_ok()
            })
            .expect("a free port below the ephemeral range")
    }

    /// A peer that looks for nobody, listening on `listen` and dialling `connect`, under the
    /// `transport/link/tls` keys `tls` states.
    fn peer(listen: &str, connect: &str, tls: &str) -> Config {
        node("peer", listen, connect, tls)
    }

    /// A node of `mode` that looks for nobody, as [`peer`] is.
    fn node(mode: &str, listen: &str, connect: &str, tls: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "{mode}",
                  listen: {{ endpoints: [{listen}] }},
                  connect: {{ endpoints: [{connect}] }},
                  scouting: {{ multicast: {{ enabled: false }} }},
                  transport: {{ link: {{ tls: {{ {tls} }} }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// The keys of `material` a listener presents and a dial verifies by.
    fn whole(material: &Material) -> String {
        format!(
            r#"root_ca_certificate: "{}", listen_certificate: "{}", listen_private_key: "{}""#,
            material.path("root.pem"),
            material.path("chain.pem"),
            material.path("key.pem"),
        )
    }

    /// The ids `session` sees as peers, once it sees one or after five seconds.
    fn peers_of(session: &crate::Session) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let peers: Vec<String> = session
                .info()
                .peers_zid()
                .wait()
                .map(|zid| zid.to_string())
                .collect();
            if !peers.is_empty() || Instant::now() > deadline {
                return peers;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What a put from `from` of `payload` reaches a subscriber of `to` with, put again until
    /// it arrives or five seconds pass: the subscriber's declaration crosses the link first.
    fn put_reaches(from: &crate::Session, to: &crate::Session, payload: &str) -> Option<String> {
        let key = "lab/coop/links/put";
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = to
            .declare_subscriber(key)
            .callback(move |sample| {
                let payload = sample.payload().to_bytes();
                let _ = sender
                    .lock()
                    .unwrap()
                    .send(String::from_utf8_lossy(&payload).into_owned());
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            from.put(key, payload).wait().expect("puts");
            if let Ok(heard) = received.recv_timeout(Duration::from_millis(100)) {
                return Some(heard);
            }
        }
        None
    }

    /// The replies a get from `from` is handed by a queryable of `to` that answers `answer`,
    /// asked again until one arrives or five seconds pass.
    fn get_answers(
        from: &crate::Session,
        to: &crate::Session,
        answer: &'static str,
    ) -> Vec<String> {
        let key = "lab/coop/links/get";
        let _queryable = to
            .declare_queryable(key)
            .callback(move |query| {
                let key = query.key_expr().clone();
                query.reply(key, answer).wait().expect("replies");
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let answered: Vec<String> = from
                .get(key)
                .timeout(Duration::from_secs(1))
                .wait()
                .expect("asks")
                .iter()
                .map(|reply| {
                    let sample = reply.result().expect("a sample");
                    String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned()
                })
                .collect();
            if !answered.is_empty() || Instant::now() > deadline {
                return answered;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Two sessions over `scheme`'s link of the loopback, each under the whole of `material`,
    /// see each other by the ids they opened with, carry a put and a get between them, and close.
    fn meet_and_carry_over(scheme: &str, material: &Material) {
        let endpoint = format!(r#""{scheme}/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, "", &whole(material)))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint, &whole(material)))
            .wait()
            .expect("the dialling peer opens");
        assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
        assert_eq!(peers_of(&listener), vec![dialler.zid().to_string()]);
        let payload = format!("over {scheme}");
        assert_eq!(
            put_reaches(&dialler, &listener, &payload).as_deref(),
            Some(payload.as_str())
        );
        assert_eq!(get_answers(&dialler, &listener, "answered"), ["answered"]);
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }

    /// A `tls/` listener presents the chain the document names and a dial verifies it by the
    /// root it names, so the two sessions meet over the secure channel and a put and a get pass;
    /// first over `tcp/` under the same document, the control that needs no channel. Turned red
    /// by links made without the secure channel (`made`'s `with_tls`), or one made of no
    /// material.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_put_and_a_get_pass_over_a_tls_link_of_the_documents_material() {
        let material = Material::issued("tls");
        meet_and_carry_over("tcp", &material);
        meet_and_carry_over("tls", &material);
    }

    /// The same over a `quic/` link, whose TLS is made of the one `transport/link/tls` block.
    /// Turned red by links made without the QUIC connections beside them (`made`'s
    /// `with_quic`), or a QUIC TLS made of no material.
    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_put_and_a_get_pass_over_a_quic_link_of_the_documents_material() {
        let material = Material::issued("quic");
        meet_and_carry_over("tcp", &material);
        meet_and_carry_over("quic", &material);
    }

    /// Why an open of `config` is refused, failing the test when it opens.
    fn refusal(config: Config) -> String {
        match crate::open(config).wait() {
            Ok(_) => panic!("the open is refused"),
            Err(refused) => refused.to_string(),
        }
    }

    /// A `scheme` listener whose half of the material lacks what upstream's server reads refuses
    /// the open with upstream's sentence, each joined to its reason by `joiner`; the same
    /// listener under the whole material opens first, and the same half beside a `tcp/`
    /// listener alone opens, as upstream reads the half only as it makes a secure listener.
    fn refuses_half_of_a_listener(scheme: &str, upstream: &str, joiner: &str) {
        let material = Material::issued(&format!("{scheme}-half"));
        let port = free_port();
        let endpoint = format!(r#""{scheme}/127.0.0.1:{port}""#);
        crate::open(peer(&endpoint, "", &whole(&material)))
            .wait()
            .expect("the listener under the whole material opens")
            .close()
            .wait()
            .expect("closes");
        let chain_alone = format!(r#"listen_certificate: "{}""#, material.path("chain.pem"));
        crate::open(peer(
            &format!(r#""tcp/127.0.0.1:{}""#, free_port()),
            "",
            &chain_alone,
        ))
        .wait()
        .expect("half the material beside no secure listener opens")
        .close()
        .wait()
        .expect("closes");
        let said = |why: &str| {
            format!("Cannot create a new {upstream} listener on 127.0.0.1:{port}{joiner}{why}")
        };
        let refused = refusal(peer(&endpoint, "", &chain_alone));
        assert!(
            refused.contains(&said("Missing TLS private key.")),
            "{refused}"
        );
        let chain_for_key = format!(
            r#"listen_certificate: "{}", listen_private_key: "{}""#,
            material.path("chain.pem"),
            material.path("chain.pem"),
        );
        let refused = refusal(peer(&endpoint, "", &chain_for_key));
        assert!(
            refused.contains(&said("No private key found for TLS server.")),
            "{refused}"
        );
    }

    /// A listener named by a host is refused at the first address the host resolves the name to,
    /// as upstream names it, and a name that resolves to nothing is refused before the material is
    /// read at all; the same listener at its numeric address is the control. Turned red by a
    /// refusal that names the locator's text (`material`'s `resolved`), or one that reads the
    /// material of a listener whose name does not resolve.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_listener_named_by_a_host_is_refused_at_the_address_it_resolves_to() {
        let material = Material::issued("tls-named");
        let chain_alone = format!(r#"listen_certificate: "{}""#, material.path("chain.pem"));
        let port = free_port();
        let refused = refusal(peer(
            &format!(r#""tls/127.0.0.1:{port}""#),
            "",
            &chain_alone,
        ));
        assert!(
            refused.contains(&format!(
                "Cannot create a new TLS listener on 127.0.0.1:{port}. "
            )),
            "CONTROL: {refused}"
        );
        let first = std::net::ToSocketAddrs::to_socket_addrs(&("localhost", port))
            .expect("the host resolves its own name")
            .next()
            .expect("an address");
        let refused = refusal(peer(
            &format!(r#""tls/localhost:{port}""#),
            "",
            &chain_alone,
        ));
        assert!(
            refused.contains(&format!("Cannot create a new TLS listener on {first}. ")),
            "{refused}"
        );
        let refused = refusal(peer(r#""tls/nowhere.invalid:7447""#, "", &chain_alone));
        assert!(
            !refused.contains("Cannot create a new TLS listener"),
            "{refused}"
        );
    }

    /// Turned red by a refusal in wz's words where upstream's TLS listener says its own
    /// (`material`), or by half a listener's material refused where no `tls/` listener reads
    /// it.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_tls_listener_of_half_its_material_refuses_in_upstreams_words() {
        refuses_half_of_a_listener("tls", "TLS", ". ");
    }

    /// Turned red as the TLS one is, for a `quic/` listener, whose sentence joins by a colon.
    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_quic_listener_of_half_its_material_refuses_in_upstreams_words() {
        refuses_half_of_a_listener("quic", "QUIC", ": ");
    }

    /// A client that dials a `scheme` listener whose chain another root issued is refused as
    /// upstream's client is when no endpoint answers; the same client trusting the listener's root
    /// opens first. Turned red by a dial that does not verify the chain by the document's root.
    fn a_dial_trusting_another_root_is_refused(scheme: &str) {
        let material = Material::issued(&format!("{scheme}-server"));
        let other = Material::issued(&format!("{scheme}-other"));
        let endpoint = format!(r#""{scheme}/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, "", &whole(&material)))
            .wait()
            .expect("the listening peer opens");
        let trusting = |root: &Material| {
            let root = format!(r#"root_ca_certificate: "{}""#, root.path("root.pem"));
            node("client", "", &endpoint, &root)
        };
        crate::open(trusting(&material))
            .wait()
            .expect("a client trusting the listener's root opens")
            .close()
            .wait()
            .expect("closes");
        let refused = refusal(trusting(&other));
        assert!(
            refused.starts_with("Unable to connect to any of"),
            "{refused}"
        );
        listener.close().wait().expect("closes");
    }

    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_tls_dial_trusting_another_root_is_refused() {
        a_dial_trusting_another_root_is_refused("tls");
    }

    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_quic_dial_trusting_another_root_is_refused() {
        a_dial_trusting_another_root_is_refused("quic");
    }

    /// A listener's half is read in upstream's order and sentences: its key, then its chain, then
    /// a private key among the key's blocks, then the roots mutual TLS verifies a client by; a
    /// half that passes them is left to the library. Turned red by a reason in another order or
    /// words (`listen_half_refused`), or a key of one of upstream's three kinds refused.
    #[test]
    fn a_listeners_half_is_read_in_upstreams_order() {
        use wz_platform::tls_material::CapiTlsConfig;

        let key = |label: &str| {
            Some(format!("-----BEGIN {label}-----\nAAAA\n-----END {label}-----\n").into_bytes())
        };
        let half = |cert: Option<&[u8]>, key: Option<Vec<u8>>| CapiTlsConfig {
            listen_cert_pem: cert.map(<[u8]>::to_vec),
            listen_key_pem: key,
            ..CapiTlsConfig::default()
        };
        for label in ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"] {
            assert_eq!(
                super::listen_half_refused(&half(Some(b"chain"), key(label))),
                None,
                "{label}"
            );
        }
        assert_eq!(
            super::listen_half_refused(&half(None, None)),
            Some("Missing TLS private key."),
            "the key is read before the chain"
        );
        assert_eq!(
            super::listen_half_refused(&half(None, Some(Vec::new()))),
            Some("Empty TLS key.")
        );
        assert_eq!(
            super::listen_half_refused(&half(None, key("PRIVATE KEY"))),
            Some("Missing tls certificates.")
        );
        assert_eq!(
            super::listen_half_refused(&half(Some(b"chain"), key("CERTIFICATE"))),
            Some("No private key found for TLS server.")
        );
        let mutual = CapiTlsConfig {
            require_client_auth: true,
            ..half(Some(b"chain"), key("PRIVATE KEY"))
        };
        assert_eq!(
            super::listen_half_refused(&mutual),
            Some("Missing root certificates while mTLS is enabled.")
        );
        let rooted = CapiTlsConfig {
            root_ca_pem: Some(b"root".to_vec()),
            ..mutual
        };
        assert_eq!(super::listen_half_refused(&rooted), None);
    }

    /// A listener is a secure one by its scheme alone, and its address is the locator's before
    /// its metadata and its configuration. Turned red by a `tcp/` listener read as a secure one
    /// (`secure_listener`), or an address that keeps what follows it.
    #[test]
    fn a_secure_listener_is_named_by_its_scheme_and_address() {
        assert_eq!(super::secure_listener("tcp/127.0.0.1:7447"), None);
        assert_eq!(super::secure_listener("tls"), None);
        #[cfg(feature = "transport_tls")]
        assert_eq!(
            super::secure_listener("tls/127.0.0.1:7447?iface=lo#rel=1"),
            Some((super::Secure::Tls, "127.0.0.1:7447"))
        );
        #[cfg(not(feature = "transport_tls"))]
        assert_eq!(super::secure_listener("tls/127.0.0.1:7447"), None);
        #[cfg(feature = "transport_quic")]
        assert_eq!(
            super::secure_listener("quic/[::1]:7447#rel=1"),
            Some((super::Secure::Quic, "[::1]:7447"))
        );
        #[cfg(not(feature = "transport_quic"))]
        assert_eq!(super::secure_listener("quic/[::1]:7447"), None);
    }
}
