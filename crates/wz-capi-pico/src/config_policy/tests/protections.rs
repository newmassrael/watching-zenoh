// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A protection a document asks for and no session gives refuses the open, by its name
//! (`crate::protections`), and one it states off, or as zenoh's own default, does not.

use super::{read_open_of, Config};
use crate::protections::Unkept;
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_OK};
use crate::session::OpenRefused;
use alloc::string::{String, ToString};

const CONNECT: u8 = crate::config::Z_CONFIG_CONNECT_KEY;
const TCP: &str = "tcp/127.0.0.1:7447";

/// A client's config that dials `endpoint` and was handed `documents`, one after another.
fn dialling(endpoint: &str, documents: &[&str]) -> Config {
    let mut config = Config::new();
    for document in documents {
        assert_eq!(config.document(document), Z_OK, "{document}");
    }
    assert_eq!(config.state_mut().insert(CONNECT, endpoint), Z_OK);
    config
}

/// The code the open refuses `config` with for a protection it asks for, and the names it tells,
/// or `None` for a config it takes.
fn unkept(config: &Config) -> Option<(ZResult, String)> {
    let named = Unkept::of(
        config.state(),
        &crate::session::open_config(config.state()).expect("a mode of the build's"),
    );
    match read_open_of(config) {
        Err(OpenRefused::Unkept) => Some((
            OpenRefused::Unkept.code(),
            named.expect("what refused it is named").to_string(),
        )),
        Err(other) => panic!("CONTROL: the open refuses the config for another cause: {other:?}"),
        Ok(()) => {
            assert_eq!(named, None);
            None
        }
    }
}

/// Every member that asks for a protection, in each form that asks, refuses the open under its own
/// name, with the code of what the library does not support. Turned red by a member stepped over,
/// by one the reader asks by fewer names than zenoh has, or by a line that names another.
#[test]
fn a_protection_a_document_asks_for_refuses_the_open_by_its_name() {
    for (document, name) in [
        ("{ access_control: { enabled: true } }", "access_control"),
        (
            "{ access_control: { rules: [ {} ], default_permission: 'deny', enabled: true } }",
            "access_control",
        ),
        (
            "{ low_pass_filter: [ { size_limit: 8 } ] }",
            "low_pass_filter",
        ),
        (
            "{ transport: { auth: { usrpwd: { user: 'a', password: null } } } }",
            "transport/auth",
        ),
        (
            "{ transport: { auth: { usrpwd: { user: null, dictionary_file: '/d' } } } }",
            "transport/auth",
        ),
        (
            "{ transport: { auth: { pubkey: { known_keys_file: '/k' }, usrpwd: {} } } }",
            "transport/auth",
        ),
        (
            "{ transport: { link: { tls: { enable_mtls: true } } } }",
            "transport/link/tls",
        ),
        (
            "{ transport: { link: { tls: { close_link_on_expiration: true } } } }",
            "transport/link/tls",
        ),
        (
            "{ transport: { link: { tls: { enable_mtls: false, root_ca_certificate: '/c' } } } }",
            "transport/link/tls",
        ),
        (
            "{ transport: { link: { tls: { listen_private_key_base64: 'AA==' } } } }",
            "transport/link/tls",
        ),
        (
            "{ transport: { link: { protocols: ['tls'] } } }",
            "transport/link/protocols",
        ),
        (
            "{ transport: { link: { protocols: [] } } }",
            "transport/link/protocols",
        ),
        (
            "{ transport: { link: { protocols: ['no-such-link'] } } }",
            "transport/link/protocols",
        ),
    ] {
        assert_eq!(
            unkept(&dialling(TCP, &[document])),
            Some((ZEXT_ERR_UNSUPPORTED, name.to_string())),
            "{document}"
        );
    }
    let both =
        "{ access_control: { enabled: true }, transport: { auth: { usrpwd: { user: 'a' } } } }";
    assert_eq!(
        unkept(&dialling(TCP, &[both])),
        Some((
            ZEXT_ERR_UNSUPPORTED,
            "access_control, transport/auth".to_string()
        )),
        "each is named"
    );
}

/// A member that states what zenoh does with none of it asks for nothing and the session opens, and
/// so do the names of `transport/link/tls` that ask for no protection. Turned red by a guard that
/// refuses whatever a member states.
#[test]
fn a_protection_a_document_states_off_opens() {
    for document in [
        "{}",
        "{ access_control: null }",
        "{ access_control: {} }",
        "{ access_control: { enabled: false, default_permission: 'deny', rules: [ {} ] } }",
        "{ access_control: { default_permission: 'deny' } }",
        "{ low_pass_filter: null }",
        "{ low_pass_filter: [] }",
        "{ transport: { auth: null } }",
        "{ transport: { auth: { usrpwd: { user: null, password: null, dictionary_file: null }, \
           pubkey: { public_key_pem: null, key_size: null } } } }",
        "{ transport: { link: { tls: null } } }",
        "{ transport: { link: { tls: { enable_mtls: false, verify_name_on_connect: true, \
           close_link_on_expiration: false, root_ca_certificate: null } } } }",
        "{ transport: { link: { tls: { verify_name_on_connect: false } } } }",
        "{ transport: { link: { tls: { so_sndbuf: 65536, so_rcvbuf: 65536 } } } }",
        "{ transport: { link: { protocols: null } } }",
        "{ transport: { link: { protocols: ['quic', 'tcp'] } } }",
    ] {
        assert_eq!(unkept(&dialling(TCP, &[document])), None, "{document}");
    }
}

/// The list of links is asked of every endpoint the config names, those it dials and the one it
/// listens on, and no name the list has beside them, one no link has among them, refuses a session.
/// Turned red by a list asked of the first endpoint alone, or by a listener's left out.
#[test]
fn the_list_of_links_is_asked_of_every_endpoint() {
    let listing = |names: &str| {
        alloc::format!("{{ mode: 'peer', transport: {{ link: {{ protocols: [{names}] }} }} }}")
    };
    let refused = Some((ZEXT_ERR_UNSUPPORTED, "transport/link/protocols".to_string()));
    let tcp = listing("'no-such-link', 'tcp', 'serial'");
    assert_eq!(
        unkept(&dialling(TCP, &[&tcp])),
        None,
        "CONTROL: a link it names"
    );
    assert_eq!(
        unkept(&dialling(TCP, &[&listing("'no-such-link'")])),
        refused
    );
    #[cfg(feature = "peer")]
    {
        let listening = |document: &str| {
            let mut config = Config::new();
            assert_eq!(config.document(document), Z_OK);
            let listen = crate::config::Z_CONFIG_LISTEN_KEY;
            assert_eq!(config.state_mut().insert(listen, TCP), Z_OK);
            config
        };
        assert_eq!(unkept(&listening(&tcp)), None, "CONTROL: a listener of it");
        assert_eq!(unkept(&listening(&listing("'tls', 'udp'"))), refused);
    }
}

/// A listener whose document alone states `enable_mtls` would ask no peer for a certificate, so its
/// open refuses, whatever of the material its keys and its endpoint state. Turned red by a reading
/// that asks the document only where the config states no material of its own.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn a_listener_whose_document_alone_asks_for_mutual_tls_is_refused() {
    let mut config = Config::new();
    assert_eq!(
        config.document("{ mode: 'peer', transport: { link: { tls: { enable_mtls: true } } } }"),
        Z_OK
    );
    let listen = "tls/127.0.0.1:7447#listen_certificate=/c;listen_private_key=/k;\
                  root_ca_certificate=/r";
    let key = crate::config::Z_CONFIG_LISTEN_KEY;
    assert_eq!(config.state_mut().insert(key, listen), Z_OK);
    assert_eq!(
        unkept(&config),
        Some((ZEXT_ERR_UNSUPPORTED, "transport/link/tls".to_string()))
    );
}

/// A document that states a member off takes back what one before it asked, one that does not state
/// it leaves the ask as it was, and the same text handed to the next config asks again. Turned red
/// by asks kept for good, by asks forgotten at the next document, or by a document known by its
/// text and not asked.
#[test]
fn a_later_document_takes_back_the_ask_it_states_off() {
    const ASKS: &str = "{ access_control: { enabled: true }, \
                          transport: { link: { protocols: ['tls'] } } }";
    let refused = |names: &str| Some((ZEXT_ERR_UNSUPPORTED, names.to_string()));
    let both = refused("access_control, transport/link/protocols");
    assert_eq!(unkept(&dialling(TCP, &[ASKS])), both, "CONTROL");
    assert_eq!(
        unkept(&dialling(TCP, &[ASKS])),
        both,
        "of a text read before"
    );
    assert_eq!(
        unkept(&dialling(TCP, &[ASKS, "{ timestamping: {} }"])),
        both
    );
    assert_eq!(
        unkept(&dialling(
            TCP,
            &[ASKS, "{ access_control: { enabled: false } }"]
        )),
        refused("transport/link/protocols")
    );
    assert_eq!(
        unkept(&dialling(
            TCP,
            &[ASKS, "{ transport: { link: { protocols: ['tcp'] } } }"]
        )),
        refused("access_control")
    );
}

/// zenoh's own reference document asks for no protection: a peer that listens where its program
/// says opens over it. Turned red by a guard that takes one of its defaults for an ask.
#[cfg(feature = "peer")]
#[test]
fn zenohs_reference_document_opens() {
    let mut config = Config::new();
    assert_eq!(
        config.document(include_str!("../../../../wz-zenoh/DEFAULT_CONFIG.json5")),
        Z_OK
    );
    let listen = crate::config::Z_CONFIG_LISTEN_KEY;
    assert_eq!(config.state_mut().insert(listen, TCP), Z_OK);
    assert_eq!(unkept(&config), None);
}
