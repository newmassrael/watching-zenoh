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

/// A `tls/` endpoint whose `#` config states material of its own is made of it, laid over the
/// document's as zenoh lays an endpoint's keys over its link's
/// (`io/zenoh-transport/src/unicast/manager.rs` @
/// `config.extend_from_iter(endpoint.config().iter());`): the listener presents the chain its
/// endpoint names and the dial verifies it by the root its endpoint names, each over a
/// document that names another issuer's, so the two meet only where each endpoint's own
/// material wins. Turned red by an open that refuses the keys (`crate::endpoint_tails`), or
/// links made of the document's material alone.
#[cfg(feature = "transport_tls")]
#[test]
fn a_tls_link_is_made_of_the_material_its_endpoint_states() {
    let own = Material::issued("endpoint-own");
    let other = Material::issued("endpoint-other");
    let listen = format!(
        "tls/127.0.0.1:0#listen_certificate_file={};listen_private_key_file={}",
        own.path("chain.pem"),
        own.path("key.pem"),
    );
    let listener = opened(node("peer", &[&listen], &[], &other.whole()));
    let at = reached_at(&listener);
    let at = at.split('#').next().expect("a locator");
    let connect = format!("{at}#root_ca_certificate_file={}", own.path("root.pem"));
    let dialler = opened(node("peer", &[], &[&connect], &other.whole()));
    assert_eq!(put_reaches(&dialler, &listener, "own"), "own");
    assert_eq!(peers_of(&dialler), [listener.zid().to_string()]);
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
