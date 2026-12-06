// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links a session of the cooperative engine opens over: the host's sockets ([`super::host`]),
//! with the secure channel's `tls/` links over its TCP where the build carries them
//! (`transport_tls`) and its QUIC connections over its UDP beside them (`transport_quic`), both
//! made of the one certificate material the document states (`transport/link/tls`), as zenoh feeds
//! one TLS block to both links. Material that cannot make a channel refuses the open, and never
//! leaves a session without the protection the document asked for.

use wz_open_plan::open_plan::OpenPlan;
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
    #[cfg(feature = "transport_tls")]
    let links = links.with_tls(
        wz_capi_coop::tls::HostTls::from_config(TcpDial, &plan.tls, plan.accept.timeout_ms, clock)
            .map_err(|refused| {
                zerror!("`transport/link/tls` cannot make the `tls/` link's channel: {refused}")
            })?,
    );
    #[cfg(feature = "transport_quic")]
    let links = {
        let tls = wz_capi_coop::quic::quic_tls(&plan.tls).map_err(|refused| {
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
        Config::from_json5(&format!(
            r#"{{ mode: "peer",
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

    /// Two sessions over `scheme`'s link of the loopback, each under the material it is given,
    /// see each other by the ids they opened with, and close.
    fn meet_over(scheme: &str, material: &Material) {
        let endpoint = format!(r#""{scheme}/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, "", &whole(material)))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint, &whole(material)))
            .wait()
            .expect("the dialling peer opens");
        assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
        assert_eq!(peers_of(&listener), vec![dialler.zid().to_string()]);
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }

    /// A `tls/` listener presents the chain the document names and a dial verifies it by the
    /// root it names, so the two sessions meet over the secure channel. Turned red by links made
    /// without the secure channel (`made`'s `with_tls`), or one made of no material.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn two_sessions_meet_over_a_tls_link_of_the_documents_material() {
        meet_over("tls", &Material::issued("tls"));
    }

    /// The same over a `quic/` link, whose TLS is made of the one `transport/link/tls` block.
    /// Turned red by links made without the QUIC connections beside them (`made`'s
    /// `with_quic`), or a QUIC TLS made of no material.
    #[cfg(feature = "transport_quic")]
    #[test]
    fn two_sessions_meet_over_a_quic_link_of_the_documents_material() {
        meet_over("quic", &Material::issued("quic"));
    }

    /// A listener's chain without its key cannot make a channel: the open is refused by the key
    /// and opens nothing, never a session without the protection the document asked for.
    #[test]
    fn material_that_cannot_make_a_channel_refuses_the_open() {
        let material = Material::issued("half");
        let half = format!(r#"listen_certificate: "{}""#, material.path("chain.pem"));
        let Err(refused) = crate::open(peer(r#""tcp/127.0.0.1:0""#, "", &half)).wait() else {
            panic!("half a listener's material is refused");
        };
        assert!(
            refused
                .to_string()
                .contains("`transport/link/tls` cannot make"),
            "{refused}"
        );
    }
}
