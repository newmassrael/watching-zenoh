//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of
// the secure links of the cooperative engine;
// upstream has no file of them, and none of them is upstream's.

//! The `tls/` and `quic/` links of a session of the cooperative engine over the host's sockets, made of
//! the certificate material the document and the endpoints name, whose files the engine reads: two
//! sessions meet over each, and material that cannot make a channel refuses the listener's open or the
//! dial in upstream's words.

use std::path::PathBuf;

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use wz_host_test_support::stall::until;
use zenoh::{Config, Session, Wait};

use super::{opened, put_reaches, reached_at};

/// Each scheme of the build with upstream's name of its listener and what joins that to a reason.
const SCHEMES: &[(&str, &str, &str)] = &[
    #[cfg(feature = "transport_tls")]
    ("tls", "TLS", ". "),
    #[cfg(feature = "transport_quic")]
    ("quic", "QUIC", ": "),
];

/// The PEM files of a root and of the chain and key of a node it issued for 127.0.0.1, which proves
/// itself as a server and as a client, in a directory of their own that goes with the value.
struct Material(PathBuf);

impl Material {
    fn issued(name: &str) -> Self {
        Self::issued_for(
            name,
            SanType::IpAddress(std::net::Ipv4Addr::LOCALHOST.into()),
        )
    }

    /// [`Self::issued`] for a node of the name `whose`.
    fn issued_for(name: &str, whose: SanType) -> Self {
        let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ca = params.self_signed(&ca_key).expect("a root");
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.subject_alt_names.push(whose);
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        let chain = params.signed_by(&key, &ca, &ca_key).expect("a server");
        let dir =
            std::env::temp_dir().join(format!("wz-zenoh-secure-{name}-{}", std::process::id()));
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

    /// An endpoint's own keys of the pair its link presents as `role`, `listen` or `connect`.
    fn presented(&self, role: &str) -> String {
        format!(
            "{role}_certificate_file={};{role}_private_key_file={}",
            self.path("chain.pem"),
            self.path("key.pem"),
        )
    }

    /// An endpoint's own key of the root its link verifies by.
    fn trusted(&self) -> String {
        format!("root_ca_certificate_file={}", self.path("root.pem"))
    }

    /// The document's keys of the chain and the key a listener presents, from these two files.
    fn listens_by(&self, chain: &str, key: &str) -> String {
        format!(
            r#"listen_certificate: "{}", listen_private_key: "{}""#,
            self.path(chain),
            self.path(key)
        )
    }

    /// The document's key of the root a dial verifies by.
    fn roots(&self) -> String {
        format!(r#"root_ca_certificate: "{}""#, self.path("root.pem"))
    }

    /// The keys a listener presents and a dial verifies by.
    fn whole(&self) -> String {
        format!(
            "{}, {}",
            self.roots(),
            self.listens_by("chain.pem", "key.pem")
        )
    }
}

impl Drop for Material {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A node of `mode` that looks for nobody, listening on `listen` and dialling `connect`, under the
/// `transport/link/tls` keys `tls` states. Its lease and its gets outlast any run, so no keep-alive
/// reads what a missed wake left unread and no get ends by its time.
fn node(mode: &str, listen: &[&str], connect: &[&str], tls: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "{mode}",
              listen: {{ endpoints: {listen:?} }},
              connect: {{ endpoints: {connect:?} }},
              scouting: {{ multicast: {{ enabled: false }} }},
              queries_default_timeout: 86400000,
              transport: {{ link: {{ tx: {{ lease: 864000000 }}, tls: {{ {tls} }} }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// A peer listening on a port of the loopback the kernel chose, under `tls`, and the locator it says it
/// is reached at.
fn listening(scheme: &str, tls: &str) -> (Session, String) {
    let session = opened(node("peer", &[&format!("{scheme}/127.0.0.1:0")], &[], tls));
    let at = reached_at(&session);
    (session, at)
}

/// [`listening`] whose endpoint states `own`, and the locator a dial adds its own keys to.
fn listening_by(scheme: &str, own: &str, tls: &str) -> (Session, String) {
    let endpoint = format!("{scheme}/127.0.0.1:0#{own}");
    let session = opened(node("peer", &[&endpoint], &[], tls));
    let at = reached_at(&session);
    let at = at.split('#').next().expect("a locator").to_owned();
    (session, at)
}

/// `bytes` in base64, as an endpoint's `_base64` key takes a PEM.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let bits = (0..3).fold(0, |bits, at| {
            bits << 8 | u32::from(three.get(at).copied().unwrap_or(0))
        });
        for digit in 0..4 {
            text.push(if digit <= three.len() {
                char::from(DIGITS[(bits >> (18 - 6 * digit) & 63) as usize])
            } else {
                '='
            });
        }
    }
    text
}

/// Why an open of `config` is refused, failing the test when it opens.
fn refusal(config: Config) -> String {
    match zenoh::open(config).wait() {
        Ok(_) => panic!("the open is refused"),
        Err(refused) => refused.to_string(),
    }
}

/// The ids `session` sees as peers now. A session that has carried a put sees whom it carried it with.
fn peers_of(session: &Session) -> Vec<String> {
    let peers = session.info().peers_zid().wait();
    peers.map(|zid| zid.to_string()).collect()
}

/// The replies each of `gets` gets from `from` is handed, one after another, by a queryable of `to`
/// that answers `answered`, once `from` knows the queryable, whose declaration crosses the link first;
/// a get that ends on an error is read as that error.
fn get_answers(from: &Session, to: &Session, gets: usize) -> Vec<Vec<String>> {
    let key = "lab/links/get";
    let querier = from.declare_querier(key).wait().expect("declares");
    let _queryable = to
        .declare_queryable(key)
        .callback(move |query| {
            let key = query.key_expr().clone();
            query.reply(key, "answered").wait().expect("replies");
        })
        .wait()
        .expect("declares");
    until("a queryable of the key reaching its querier", || {
        let status = querier.matching_status().wait();
        status.expect("a matching status").matching()
    });
    let said =
        |bytes: &zenoh::bytes::ZBytes| String::from_utf8_lossy(&bytes.to_bytes()).into_owned();
    let get = |_| {
        let replies = from.get(key).wait().expect("asks");
        let heard = replies.iter().map(|reply| match reply.result() {
            Ok(sample) => said(sample.payload()),
            Err(error) => format!("an error: {}", said(error.payload())),
        });
        heard.collect()
    };
    (0..gets).map(get).collect()
}

/// A listener presents the chain the document names and a dial verifies it by the root it names, so the
/// two sessions meet, see each other by the ids they opened with, and carry a put and a get, over each
/// secure link and over `tcp/` under the same document, the CONTROL that needs no channel. Turned red by
/// links made without the secure channel (`made`'s `with_tls`, `with_quic`), or one made of no material.
#[test]
fn a_put_and_a_get_pass_over_a_link_of_the_documents_material() {
    let material = Material::issued("whole");
    let schemes = SCHEMES.iter().map(|(scheme, _, _)| *scheme);
    for scheme in ["tcp"].into_iter().chain(schemes) {
        let (listener, at) = listening(scheme, &material.whole());
        let dialler = opened(node("peer", &[], &[&at], &material.whole()));
        assert_eq!(put_reaches(&dialler, &listener, scheme), scheme);
        assert_eq!(peers_of(&dialler), [listener.zid().to_string()]);
        assert_eq!(peers_of(&listener), [dialler.zid().to_string()]);
        assert_eq!(get_answers(&dialler, &listener, 1), [["answered"]]);
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }
}

/// A put and a get pass over a `quic/` link that asks for no reliability (`?rel=0`), whose batches
/// cross on the connection's datagrams alone, as upstream's link of QUIC datagrams carries them, its
/// chain verified as the streamed link's is. Turned red by a build whose `transport_quic_datagram` does
/// not reach the engine, which refuses the listener.
#[cfg(feature = "transport_quic_datagram")]
#[test]
fn a_put_and_a_get_pass_over_a_quic_link_on_datagrams() {
    let material = Material::issued("datagrams");
    let listener = opened(node(
        "peer",
        &["quic/127.0.0.1:0?rel=0"],
        &[],
        &material.whole(),
    ));
    let at = reached_at(&listener);
    assert!(at.ends_with("?rel=0"), "{at}");
    let dialler = opened(node("peer", &[], &[&at], &material.whole()));
    assert_eq!(put_reaches(&dialler, &listener, "datagram"), "datagram");
    assert_eq!(peers_of(&dialler), [listener.zid().to_string()]);
    assert_eq!(get_answers(&dialler, &listener, 1), [["answered"]]);
}

/// A secure endpoint whose `#` config states material of its own is made of it, laid over the
/// document's as zenoh lays an endpoint's keys over its link's
/// (`io/zenoh-transport/src/unicast/manager.rs` @
/// `config.extend_from_iter(endpoint.config().iter());`): the listener presents the chain its
/// endpoint states and the dial verifies it by the root its endpoint states, each over a
/// document that names another issuer's, so the two meet only where each endpoint's own
/// material wins, stated by file, by the PEM itself and by its base64, and beside a key of the
/// link's socket, which the engine is handed in the endpoint's text. Turned red by an open that
/// refuses the keys (`wz_capi_coop::endpoint_tails`), links made of the document's material
/// alone, or an endpoint whose material is lost by the text it is handed as.
#[test]
fn a_secure_link_is_made_of_the_material_its_endpoint_states() {
    let own = Material::issued("endpoint-own");
    let other = Material::issued("endpoint-other");
    let pem = |file: &str| std::fs::read_to_string(own.path(file)).expect("the PEM");
    let coded = |file: &str| base64(pem(file).as_bytes());
    let stated = [
        (
            format!("dscp=8;{}", own.presented("listen")),
            format!("dscp=8;{}", own.trusted()),
        ),
        (
            format!(
                "listen_certificate_raw={};listen_private_key_raw={}",
                pem("chain.pem"),
                pem("key.pem")
            ),
            format!("root_ca_certificate_raw={}", pem("root.pem")),
        ),
        (
            format!(
                "listen_certificate_base64={};listen_private_key_base64={}",
                coded("chain.pem"),
                coded("key.pem")
            ),
            format!("root_ca_certificate_base64={}", coded("root.pem")),
        ),
    ];
    for (scheme, _, _) in SCHEMES {
        for (listens, dials) in &stated {
            let (listener, at) = listening_by(scheme, listens, &other.whole());
            let connect = format!("{at}#{dials}");
            let dialler = opened(node("client", &[], &[&connect], &other.whole()));
            assert_eq!(put_reaches(&dialler, &listener, scheme), *scheme);
            // CONTROL: the document's root does not vouch for what the endpoint presents.
            let refused = refusal(node("client", &[], &[&at], &other.whole()));
            assert!(
                refused.starts_with("Unable to connect to any of"),
                "{refused}"
            );
        }
    }
}

/// The switches an endpoint states are its own link's: a listener whose endpoint asks for mutual TLS
/// takes the client whose endpoint presents the pair its root vouches for, and refuses the one that
/// presents none; a dial whose endpoint leaves its server's name unchecked reaches a listener of
/// another name, which one that checks it does not; and links told to close at their peer's expiry
/// carry a put while its chain is valid. No document states any of the three. Turned red by a
/// switch of an endpoint not laid over the session's material (`endpoint_material_of`), or a link
/// made of the session's (`QuicMaterial for HostQuic`).
#[test]
fn an_endpoints_own_switches_are_its_links() {
    let ours = Material::issued("switches");
    let named = Material::issued_for(
        "switches-named",
        SanType::DnsName("elsewhere.example".try_into().expect("a name")),
    );
    let (presents, trusts) = (ours.presented("listen"), ours.trusted());
    let refused = |connect: String| {
        let refused = refusal(node("client", &[], &[&connect], ""));
        assert!(
            refused.starts_with("Unable to connect to any of"),
            "{refused}"
        );
    };
    for (scheme, _, _) in SCHEMES {
        let mutual = format!("{presents};{trusts};enable_mtls=true;close_link_on_expiration=true");
        let (listener, at) = listening_by(scheme, &mutual, "");
        let vouched = format!(
            "{at}#{};{trusts};enable_mtls=true;close_link_on_expiration=true",
            ours.presented("connect")
        );
        let dialler = opened(node("client", &[], &[&vouched], ""));
        assert_eq!(put_reaches(&dialler, &listener, scheme), *scheme);
        refused(format!("{at}#{trusts}"));

        let (listener, at) = listening_by(scheme, &named.presented("listen"), "");
        let unchecked = format!("{at}#{};verify_name_on_connect=false", named.trusted());
        let dialler = opened(node("client", &[], &[&unchecked], ""));
        assert_eq!(put_reaches(&dialler, &listener, scheme), *scheme);
        refused(format!("{at}#{}", named.trusted()));
    }
}

/// An endpoint of a secure link that states a key its link does not read refuses the open, to dial and
/// to listen on, wherever the key stands beside the checks of its peer and where it is one of them
/// misspelt, which upstream's links pass over without a word. Each dial states a check that would
/// refuse it or none, and the CONTROL is the same dial with its keys alone. Turned red by an open
/// that passes over the key.
#[test]
fn a_secure_endpoint_that_states_a_key_its_link_does_not_read_opens_nothing() {
    let ours = Material::issued("unread-key");
    let other = Material::issued("unread-key-other");
    for (scheme, _, _) in SCHEMES {
        let (listener, at) = listening(scheme, &ours.whole());
        let dial = |own: &str| node("client", &[], &[&format!("{at}#{own}")], &ours.roots());
        let dialler = opened(dial("verify_name_on_connect=true"));
        assert_eq!(put_reaches(&dialler, &listener, scheme), *scheme);
        let listen = |own: &str| {
            let endpoint = format!("{scheme}/127.0.0.1:0#{own}");
            node("peer", &[&endpoint], &[], &ours.whole())
        };
        for config in [
            dial("none=lo;verify_name_on_connect=true"),
            dial("verify_names_on_connect=true"),
            dial(&format!("none=lo;{}", other.trusted())),
            listen("none=lo;enable_mtls=true"),
            listen("enable_mlts=true"),
        ] {
            let refused = refusal(config);
            assert!(refused.contains("EndpointKeyUnread"), "{scheme}: {refused}");
        }
    }
}

/// A listener whose own endpoint states what does not make it is refused at its open with upstream's
/// sentence, at its own address and not at that of the listener before it, which the document's
/// material makes: each switch that is neither `true` nor `false`, a text that is not base64, a key
/// file that is not there and a chain cut short. A switch a dial alone reads refuses nothing (the
/// CONTROL), and a dial whose endpoint states one of them is refused as any that reaches nobody.
/// Turned red by a value refused at the open in wz's words (`endpoint_material_of`), or a chain's
/// error said at the first secure listener's address (`in_upstreams_words`).
#[test]
fn an_endpoints_own_material_that_does_not_make_it_refuses_in_upstreams_words() {
    const BEFORE: &str = "127.0.0.1:0";
    const OWN: &str = "127.0.0.2:0";
    let material = Material::issued("endpoint-half");
    let chain = std::fs::read_to_string(material.path("chain.pem")).expect("the chain");
    let cut = &chain[..chain.rfind("-----END").expect("an end marker")];
    let not_there = std::fs::read(material.path("no-such-key.pem"));
    let not_there = not_there.expect_err("the file is not there");
    for (scheme, upstream, joiner) in SCHEMES {
        let beside = |own: &str| {
            let listen = [
                format!("{scheme}/{BEFORE}"),
                format!("{scheme}/{OWN}#{own}"),
            ];
            node("peer", &[&listen[0], &listen[1]], &[], &material.whole())
        };
        drop(opened(beside("verify_name_on_connect=maybe")));
        for (own, why) in [
            (
                "close_link_on_expiration=maybe".to_owned(),
                "Unknown close on expiration argument: maybe".to_owned(),
            ),
            (
                "enable_mtls=maybe".to_owned(),
                "Unknown enable mTLS argument: maybe".to_owned(),
            ),
            (
                "listen_private_key_base64=!!!!".to_owned(),
                "Unable to perform base64 decoding: InvalidByte(0, 33)".to_owned(),
            ),
            (
                format!(
                    "listen_private_key_file={}",
                    material.path("no-such-key.pem")
                ),
                format!("Invalid TLS private key file: {not_there}"),
            ),
            (
                format!("listen_certificate_raw={cut}"),
                r#"Error processing server certificate: section end "CERTIFICATE" missing."#
                    .to_owned(),
            ),
        ] {
            let refused = refusal(beside(&own));
            let said = format!("Cannot create a new {upstream} listener on {OWN}{joiner}{why}");
            assert!(refused.contains(&said), "{said}\nis not in\n{refused}");
        }
        let (_listener, at) = listening(scheme, &material.whole());
        for own in ["enable_mtls=maybe", "root_ca_certificate_base64=!!!!"] {
            let connect = format!("{at}#{own}");
            let refused = refusal(node("client", &[], &[&connect], &material.whole()));
            assert!(
                refused.starts_with("Unable to connect to any of"),
                "{refused}"
            );
        }
    }
}

/// A `quic/` endpoint that states how its connections size and send their datagrams, or the waits
/// between its dials, opens and carries a put, each key stated on the listener and on the dial. A
/// value of the first three no link reads refuses the listener's open in upstream's words, which
/// name no listener, and a client's as one that reaches nobody. Turned red by a key the open refuses
/// (`wz_capi_coop::endpoint_tails`, `quic_keys`), or a value refused in other words
/// (`listeners_tuned`).
#[cfg(feature = "transport_quic")]
#[test]
fn a_quic_endpoint_says_how_its_connections_are_tuned() {
    let material = Material::issued("tuned");
    let whole = material.whole();
    for own in [
        "initial_mtu=1400",
        "mtu_discovery_interval_secs=5",
        "segmentation_offload=false",
        "retry_period_init_ms=10",
    ] {
        let (listener, at) = listening_by("quic", own, &whole);
        let dialler = opened(node("client", &[], &[&format!("{at}#{own}")], &whole));
        assert_eq!(put_reaches(&dialler, &listener, own), own);
    }
    let (_listener, at) = listening("quic", &whole);
    for (key, value, why) in [
        ("initial_mtu", "wide", "invalid digit found in string"),
        (
            "mtu_discovery_interval_secs",
            "",
            "cannot parse integer from empty string",
        ),
        (
            "segmentation_offload",
            "1",
            "provided string was not `true` or `false`",
        ),
    ] {
        let own = format!("{key}={value}");
        let listen = format!("quic/127.0.0.1:0#{own}");
        let refused = refusal(node("peer", &[&listen], &[], &whole));
        let said = format!("could not parse QUIC endpoint's {key} value `{value}`: {why}");
        assert!(refused.contains(&said), "{said}\nis not in\n{refused}");
        assert!(!refused.contains("Cannot create a new"), "{refused}");
        let refused = refusal(node("client", &[], &[&format!("{at}#{own}")], &whole));
        assert!(
            refused.starts_with("Unable to connect to any of"),
            "{refused}"
        );
    }
}

/// A put and every get pass a router between two clients whose links share its port's one
/// socket, over `udp/` and over `quic/`, as they do over `tcp/`.
#[cfg(feature = "transport_quic")]
#[test]
fn a_put_and_each_get_pass_a_router_whose_port_is_one_socket() {
    let material = Material::issued("router");
    for scheme in ["tcp", "udp", "quic"] {
        let whole = material.whole();
        let listen = format!("{scheme}/127.0.0.1:0");
        let router = opened(node("router", &[&listen], &[], &whole));
        let at = reached_at(&router);
        let asking = opened(node("client", &[], &[&at], &whole));
        let answering = opened(node("client", &[], &[&at], &whole));
        assert_eq!(put_reaches(&asking, &answering, scheme), scheme);
        assert_eq!(
            get_answers(&asking, &answering, 4),
            [["answered"]; 4],
            "over {scheme}"
        );
        for session in [asking, answering, router] {
            session.close().wait().expect("closes");
        }
    }
}

/// A listener of a secure link whose half of the material does not make it is refused at its open with
/// upstream's sentence and the reason: a key left out, a chain in the key's place, a key file that is
/// not there, with what reading it answered, and a chain cut short. The same listener of the whole
/// material opens (the CONTROL), and so does half the material beside a `tcp/` listener alone, as
/// upstream reads the half only as it makes a secure listener. Turned red by a refusal in wz's words
/// where upstream's listener says its own (`material`), a key file read at the open, or a chain's PEM
/// error said in the PEM reader's own words (`in_upstreams_words`).
#[test]
fn a_listener_of_material_that_does_not_make_it_refuses_in_upstreams_words() {
    let material = Material::issued("half");
    let chain = std::fs::read_to_string(material.path("chain.pem")).expect("the chain");
    let cut = &chain[..chain.rfind("-----END").expect("an end marker")];
    std::fs::write(material.path("cut.pem"), cut).expect("the cut chain is written");
    let not_there = std::fs::read(material.path("no-such-key.pem"));
    let not_there = not_there.expect_err("the file is not there");
    let chain_alone = format!(r#"listen_certificate: "{}""#, material.path("chain.pem"));
    drop(listening("tcp", &chain_alone));
    for (scheme, upstream, joiner) in SCHEMES {
        drop(listening(scheme, &material.whole()));
        for (tls, why) in [
            (chain_alone.clone(), "Missing TLS private key.".to_owned()),
            (
                material.listens_by("chain.pem", "chain.pem"),
                "No private key found for TLS server.".to_owned(),
            ),
            (
                material.listens_by("chain.pem", "no-such-key.pem"),
                format!("Invalid TLS private key file: {not_there}"),
            ),
            (
                material.listens_by("cut.pem", "key.pem"),
                r#"Error processing server certificate: section end "CERTIFICATE" missing."#
                    .to_owned(),
            ),
        ] {
            let endpoint = format!("{scheme}/127.0.0.1:0");
            let refused = refusal(node("peer", &[&endpoint], &[], &tls));
            let said =
                format!("Cannot create a new {upstream} listener on 127.0.0.1:0{joiner}{why}");
            assert!(refused.contains(&said), "{said}\nis not in\n{refused}");
        }
    }
}

/// A listener named by a host is refused at the first address the host resolves the name to, as
/// upstream names it, and a name no host can have, its label past the 63 bytes of RFC 1035 section
/// 2.3.4, is refused before the material is read at all. Turned red by a refusal that names the
/// locator's text (`material`'s `resolved`), or one that reads the material of a listener whose name
/// does not resolve.
#[cfg(feature = "transport_tls")]
#[test]
fn a_listener_named_by_a_host_is_refused_at_the_address_it_resolves_to() {
    let material = Material::issued("named");
    let chain_alone = format!(r#"listen_certificate: "{}""#, material.path("chain.pem"));
    let refused = |endpoint: &str| refusal(node("peer", &[endpoint], &[], &chain_alone));
    let first = std::net::ToSocketAddrs::to_socket_addrs(&("localhost", 0))
        .expect("the host resolves its own name")
        .next()
        .expect("an address");
    let said = refused("tls/localhost:0");
    assert!(
        said.contains(&format!("Cannot create a new TLS listener on {first}. ")),
        "{said}"
    );
    let said = refused(&format!("tls/{}:0", "n".repeat(64)));
    assert!(!said.contains("Cannot create a new TLS listener"), "{said}");
}

/// A dial that does not verify its listener is refused: a client that trusts another root than the one
/// that issued the listener's chain, and one whose root file is not there, are each refused as
/// upstream's client is when no endpoint answers, where a client of the listener's root opens (the
/// CONTROL). A peer whose root file is not there opens, as upstream's does, and meets no peer. Turned red
/// by a dial that does not verify the chain by the document's root, one made of the public roots in the
/// place of a file that is not there (`Material::dials`), a root file read at the open (`tls_of` under
/// `tls-material-at-link`), or a peer's open that waits on a dial it does not reach (`engine-coop`
/// without `wz-capi-coop/listen-in-background`), which never answers.
#[test]
fn a_dial_that_cannot_verify_its_listener_is_refused_and_a_peer_of_it_opens() {
    let material = Material::issued("server");
    let other = Material::issued("other");
    let no_root = format!(
        r#"root_ca_certificate: "{}""#,
        material.path("no-such-root.pem")
    );
    for (scheme, _, _) in SCHEMES {
        let (listener, at) = listening(scheme, &material.whole());
        let client = |tls: &str| node("client", &[], &[&at], tls);
        let rooted = opened(client(&material.roots()));
        assert_eq!(put_reaches(&rooted, &listener, "rooted"), "rooted");
        rooted.close().wait().expect("closes");
        let unrooted = opened(node("peer", &[], &[&at], &no_root));
        // The second refusal is the end of a dial like the peer's, made after it.
        for tls in [&other.roots(), &no_root] {
            let refused = refusal(client(tls));
            assert!(
                refused.starts_with("Unable to connect to any of"),
                "{refused}"
            );
        }
        assert!(peers_of(&unrooted).is_empty());
    }
}
