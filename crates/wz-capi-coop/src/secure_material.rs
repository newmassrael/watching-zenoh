// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's secure links (`tls/` and `quic/`) are made of, from the certificate material
//! its plan read and the files of it the open left unread (the `tls-material-at-link` policy):
//! the material the links take, whether a dial may be made of it, and the first secure listener
//! the plan states, refused in upstream's words where upstream's listener would not be added. An
//! ABI hands what this answers to `crate::tls::HostTls::from_session_at_link` and
//! `crate::quic::HostQuic::from_session_at_link`.

use std::borrow::Cow;
use std::fmt;
use std::net::SocketAddr;

use wz_open_plan::open_plan::{EndpointMaterial, TlsFileUnread, TlsSwitchUnread, TlsUnread};
use wz_platform::tls_material::{CapiTlsConfig, EndpointTls, TlsRole};
use wz_session_core::bounded::heap_text_copy;

/// The scheme of a listener the secure links carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secure {
    /// `tls/`.
    Tls,
    /// `quic/`, and `quic-datagram/`, whose listener upstream makes by the same builder.
    Quic,
}

impl Secure {
    /// The name upstream's words give the scheme.
    fn upstream_name(self) -> &'static str {
        match self {
            Self::Tls => "TLS",
            Self::Quic => "QUIC",
        }
    }
}

/// The scheme and the address of `endpoint` when it is a listener of a scheme in `carried`, the
/// secure links the build has: the address as the locator states it, before its metadata and its
/// configuration.
pub fn secure_listener<'e>(endpoint: &'e str, carried: &[Secure]) -> Option<(Secure, &'e str)> {
    let (scheme, rest) = endpoint.split_once('/')?;
    let secure = match scheme {
        "tls" => Secure::Tls,
        "quic" | "quic-datagram" => Secure::Quic,
        _ => return None,
    };
    if !carried.contains(&secure) {
        return None;
    }
    let address = rest.split(['?', '#']).next().unwrap_or(rest);
    Some((secure, address))
}

/// What a session's secure links are made of ([`material_of`]).
#[derive(Debug)]
pub struct Material {
    /// The certificate material.
    pub tls: CapiTlsConfig,
    /// Whether a dial may be made of it: `false` where a file of the dial's half could not be read
    /// (`tls-material-at-link`), so each secure dial is refused, never made of the public roots
    /// in place of the roots that could not be read; and where its roots file holds nothing and
    /// the session refuses such roots (`tls-empty-roots-refused`).
    pub dials: bool,
    /// The first secure listener the plan states, and the address upstream names it by, which a
    /// listener's half that cannot be made refuses the open at.
    pub listener: Option<(Secure, SocketAddr)>,
}

/// Why the secure links of a session cannot be made, each said in upstream's words where
/// upstream's link says it ([`fmt::Display`]).
#[derive(Debug)]
pub enum MaterialRefused {
    /// The host's lookup of a secure listener's address failed, in the host's words, which
    /// upstream's `?` on the lookup hands on.
    Lookup(std::io::Error),
    /// A secure listener's address resolved to nothing
    /// (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
    /// `None => bail!("Couldn't resolve TLS locator address: {}", address),`,
    /// `io/zenoh-link-commons/src/quic/utils.rs` @
    /// `None => bail!("Couldn't resolve QUIC locator address: {}", address),`).
    Unresolved {
        /// The listener's scheme.
        secure: Secure,
        /// The address as the locator states it.
        address: String,
    },
    /// The listener's half cannot be made, for `why` ([`listen_half_refused`]), and upstream's
    /// listener is not added (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
    /// `.map_err(|e| zerror!("Cannot create a new TLS listener on {addr}. {e}"))?;`,
    /// `io/zenoh-link-commons/src/quic/unicast.rs` @
    /// `.map_err(|e| zerror!("Cannot create a new QUIC listener on {addr}: {e}"))?;`).
    Listener {
        /// The listener's scheme.
        secure: Secure,
        /// The address upstream names it by.
        addr: SocketAddr,
        /// Why, in upstream's words.
        why: String,
    },
    /// The heap had no room for the material the links take. It says nothing of the material.
    NoMemory,
}

impl fmt::Display for MaterialRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lookup(host) => write!(f, "{host}"),
            Self::Unresolved { secure, address } => write!(
                f,
                "Couldn't resolve {} locator address: {address}",
                secure.upstream_name()
            ),
            Self::Listener {
                secure: Secure::Tls,
                addr,
                why,
            } => write!(f, "Cannot create a new TLS listener on {addr}. {why}"),
            Self::Listener {
                secure: Secure::Quic,
                addr,
                why,
            } => write!(f, "Cannot create a new QUIC listener on {addr}: {why}"),
            Self::NoMemory => f.write_str("no memory for the certificate material of a link"),
        }
    }
}

impl std::error::Error for MaterialRefused {}

/// The material a session's secure links are made of: `stated`, the plan's, where the plan
/// `listen`s on a secure listener of a scheme in `carried` that states no material of its own
/// (`own`, which [`endpoint_tls`] judges); and without the listener's half where it states none,
/// which upstream reads only as it makes such a listener, so a session that states half a
/// listener's material and listens on no secure port opens, as upstream's does. A stated listener
/// whose half lacks what upstream's server reads, or whose file the open left `unread`, is refused
/// at the first such listener ([`MaterialRefused::Listener`]). A file of the dial's half left
/// unread leaves the dial unmade ([`Material::dials`]); a certificate or roots file that holds
/// nothing is the PEM of no certificate, as upstream reads an empty file, which a dial takes for
/// the public authorities alone unless the session refuses such roots
/// (`CapiTlsConfig::refuse_empty_roots`, the `tls-empty-roots-refused` policy). A copy the heap has
/// no room for is refused as such ([`MaterialRefused::NoMemory`]).
pub fn material_of(
    stated: &CapiTlsConfig,
    unread: &TlsUnread,
    listen: &[String],
    own: &[EndpointMaterial],
    carried: &[Secure],
) -> Result<Material, MaterialRefused> {
    let dials = dials_of(stated, unread);
    let Some((secure, address)) = listen
        .iter()
        .enumerate()
        .filter(|(row, _)| {
            !own.iter()
                .any(|stated| stated.role == TlsRole::Listen && stated.row == *row)
        })
        .find_map(|(_, at)| secure_listener(at, carried))
    else {
        return Ok(Material {
            tls: CapiTlsConfig {
                listen_cert_pem: None,
                listen_key_pem: None,
                ..with_empty_files(stated, unread)?
            },
            dials,
            listener: None,
        });
    };
    let addr = resolved(secure, address)?;
    if let Some(why) = listen_half_refused(stated, unread) {
        return Err(MaterialRefused::Listener { secure, addr, why });
    }
    Ok(Material {
        tls: with_empty_files(stated, unread)?,
        dials,
        listener: Some((secure, addr)),
    })
}

/// Whether a dial may be made of `stated`, whose files the open left `unread`: not where its
/// roots file could not be read, or holds nothing and `stated` refuses such roots, nor under mutual
/// TLS where a file of its own pair could not be read ([`Material::dials`]).
fn dials_of(stated: &CapiTlsConfig, unread: &TlsUnread) -> bool {
    let roots_read = match &unread.root_ca_certificate {
        None => true,
        Some(TlsFileUnread::Empty) => !stated.refuse_empty_roots,
        Some(TlsFileUnread::Failed(_) | TlsFileUnread::NotBase64(_)) => false,
    };
    roots_read
        && !(stated.require_client_auth
            && (unread.connect_certificate.is_some() || unread.connect_private_key.is_some()))
}

/// A copy of `stated`, whose roots and listener's chain are the PEM of no certificate where their
/// file the open left `unread` holds nothing, as upstream reads an empty file.
fn with_empty_files(
    stated: &CapiTlsConfig,
    unread: &TlsUnread,
) -> Result<CapiTlsConfig, MaterialRefused> {
    let mut tls = stated.try_clone().ok_or(MaterialRefused::NoMemory)?;
    let empty = Some(TlsFileUnread::Empty);
    if unread.listen_certificate == empty {
        tls.listen_cert_pem = Some(Vec::new());
    }
    if unread.root_ca_certificate == empty {
        tls.root_ca_pem = Some(Vec::new());
    }
    Ok(tls)
}

/// The material of each endpoint of the plan's `connect` and `listen` that stated its own
/// (`own`, the plan's `endpoint_tls`), by the text and the row the engine is handed it with
/// (`crate::endpoint_tails::engine_text`). Read at the link (`at_link`), a dial whose files or
/// switches could not be read is left unmade ([`EndpointTls::dials`]), and a secure listener of a
/// scheme in `carried` whose half cannot be made refuses the open in upstream's words, as the
/// session's does ([`material_of`]); otherwise every file was read at the open and the material is
/// whole.
pub fn endpoint_tls(
    connect: &[String],
    listen: &[String],
    own: &[EndpointMaterial],
    at_link: bool,
    carried: &[Secure],
) -> Result<Vec<EndpointTls>, MaterialRefused> {
    let mut made = Vec::new();
    made.try_reserve_exact(own.len())
        .map_err(|_| MaterialRefused::NoMemory)?;
    for material in own {
        let stated = match material.role {
            TlsRole::Dial => connect.get(material.row),
            TlsRole::Listen => listen.get(material.row),
        };
        // A row of the plan's own lists always holds its endpoint.
        let Some(stated) = stated else {
            continue;
        };
        if at_link && material.role == TlsRole::Listen {
            if let Some((secure, address)) = secure_listener(stated, carried) {
                let addr = resolved(secure, address)?;
                let refused = match &material.switch_unread {
                    Some(switch) => Some(switch_refused(switch)),
                    None => listen_half_refused(&material.tls, &material.unread),
                };
                if let Some(why) = refused {
                    return Err(MaterialRefused::Listener { secure, addr, why });
                }
            }
        }
        let endpoint = match crate::endpoint_tails::engine_text(stated) {
            Cow::Borrowed(text) => heap_text_copy(text).ok_or(MaterialRefused::NoMemory)?,
            Cow::Owned(text) => text,
        };
        made.push(EndpointTls {
            endpoint,
            row: material.row,
            role: material.role,
            tls: with_empty_files(&material.tls, &material.unread)?,
            dials: material.switch_unread.is_none() && dials_of(&material.tls, &material.unread),
            handshake_timeout_ms: material.handshake_timeout_ms,
        });
    }
    Ok(made)
}

/// The scheme and the address upstream names the listener on `endpoint` by, one of a scheme in
/// `carried`, as [`material_of`] names the session's: `None` for one no secure link carries. For an
/// ABI that says why the links it made of [`endpoint_tls`]'s material refused that listener's.
pub fn listener_at(
    endpoint: &str,
    carried: &[Secure],
) -> Result<Option<(Secure, SocketAddr)>, MaterialRefused> {
    secure_listener(endpoint, carried)
        .map(|(secure, address)| Ok((secure, resolved(secure, address)?)))
        .transpose()
}

/// The address upstream names a `secure` listener at `address` by: the first the host resolves it
/// to, which it does before it reads the material, so a name that resolves to nothing is refused
/// first ([`MaterialRefused::Unresolved`]), and a lookup that fails is refused with the host's
/// own error ([`MaterialRefused::Lookup`]).
fn resolved(secure: Secure, address: &str) -> Result<SocketAddr, MaterialRefused> {
    let found = std::net::ToSocketAddrs::to_socket_addrs(address)
        .map_err(MaterialRefused::Lookup)?
        .next();
    found.ok_or_else(|| MaterialRefused::Unresolved {
        secure,
        address: address.to_owned(),
    })
}

/// Why upstream's link of an endpoint whose `switch` it cannot read is not made, in its words, which
/// its two links share (`io/zenoh-link-commons/src/quic/utils.rs` @
/// `.map_err(|_| zerror!("Unknown close on expiration argument: {}", s))?,`,
/// `.map_err(|_| zerror!("Unknown enable mTLS argument: {}", s))?,`,
/// `.map_err(|_| zerror!("Unknown server name verification argument: {}", s))?,`).
fn switch_refused(switch: &TlsSwitchUnread) -> String {
    let named = match switch.key {
        "enable_mtls" => "enable mTLS",
        "verify_name_on_connect" => "server name verification",
        _ => "close on expiration",
    };
    format!("Unknown {named} argument: {}", switch.value)
}

/// Why upstream's server makes no listener of `tls`'s listener half before it parses it, in its
/// words and in the order it reads the half (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `.map_err(|e| zerror!("Invalid TLS private key file: {}", e))?)`,
/// `Err(zerror!("Empty TLS key.").into())`, `Err(zerror!("Missing TLS private key.").into())`,
/// `.map_err(|e| zerror!("Invalid TLS certificate file: {}", e))?);`,
/// `Err(zerror!("Missing tls certificates.").into())`,
/// `|| Err(zerror!("Missing root certificates while mTLS is enabled.")),`): its key, then its
/// chain, each a file the open left unread (`unread`, with what reading it answered), a text that is
/// not base64 (`io/zenoh-link-commons/src/quic/utils.rs` @
/// `.map_err(|e| zerror!("Unable to perform base64 decoding: {e:?}"))?)`), or none, then the roots
/// mutual TLS verifies a client by, a file that could not be opened quoted in the
/// host's words as upstream's `?` on it hands them on. `None` for a half that passes those
/// reads; what its PEM makes is the library's to judge.
pub fn listen_half_refused(tls: &CapiTlsConfig, unread: &TlsUnread) -> Option<String> {
    match (&unread.listen_private_key, tls.listen_key_pem.as_deref()) {
        (Some(TlsFileUnread::Failed(host)), _) => {
            return Some(format!("Invalid TLS private key file: {host}"))
        }
        (Some(TlsFileUnread::NotBase64(why)), _) => return Some(not_base64(why)),
        (Some(TlsFileUnread::Empty), _) => return Some(String::from("Empty TLS key.")),
        (None, None) => return Some(String::from("Missing TLS private key.")),
        (None, Some([])) => return Some(String::from("Empty TLS key.")),
        (None, Some(_)) => {}
    }
    match (&unread.listen_certificate, &tls.listen_cert_pem) {
        (Some(TlsFileUnread::Failed(host)), _) => {
            return Some(format!("Invalid TLS certificate file: {host}"))
        }
        (Some(TlsFileUnread::NotBase64(why)), _) => return Some(not_base64(why)),
        (None, None) => return Some(String::from("Missing tls certificates.")),
        (Some(TlsFileUnread::Empty), _) | (None, Some(_)) => {}
    }
    if tls.require_client_auth {
        match (&unread.root_ca_certificate, &tls.root_ca_pem) {
            (Some(TlsFileUnread::Failed(host)), _) => return Some(host.clone()),
            (Some(TlsFileUnread::NotBase64(why)), _) => return Some(not_base64(why)),
            (None, None) => {
                return Some(String::from(
                    "Missing root certificates while mTLS is enabled.",
                ))
            }
            (Some(TlsFileUnread::Empty), _) | (None, Some(_)) => {}
        }
    }
    None
}

/// Upstream's words for a material whose text is not base64, for `why`.
fn not_base64(why: &str) -> String {
    format!("Unable to perform base64 decoding: {why}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: &[Secure] = &[Secure::Tls, Secure::Quic];

    /// A listener is a secure one by its scheme alone, where the build carries that scheme, and
    /// its address is the locator's before its metadata and its configuration. Turned red by a
    /// `tcp/` listener read as a secure one, a scheme the build does not carry read as one, or an
    /// address that keeps what follows it.
    #[test]
    fn a_secure_listener_is_named_by_its_scheme_and_address() {
        assert_eq!(
            secure_listener("tls/127.0.0.1:7447?iface=lo#rel=1", BOTH),
            Some((Secure::Tls, "127.0.0.1:7447")),
            "CONTROL"
        );
        assert_eq!(
            secure_listener("quic/[::1]:7447#rel=1", BOTH),
            Some((Secure::Quic, "[::1]:7447"))
        );
        assert_eq!(
            secure_listener("quic-datagram/127.0.0.1:7447", BOTH),
            Some((Secure::Quic, "127.0.0.1:7447"))
        );
        assert_eq!(secure_listener("tcp/127.0.0.1:7447", BOTH), None);
        assert_eq!(secure_listener("tls", BOTH), None);
        assert_eq!(secure_listener("tls/127.0.0.1:7447", &[Secure::Quic]), None);
        assert_eq!(secure_listener("quic/[::1]:7447", &[Secure::Tls]), None);
    }

    /// A listener's half is read in upstream's order and sentences before its PEM is parsed: its
    /// key, then its chain, each a file the open left unread with what reading it answered, a file
    /// that holds nothing, or none, then the roots mutual TLS verifies a client by, a file of them
    /// that could not be opened quoted in the host's words; a half that passes them is left to the
    /// library. Turned red by a reason in another order or words (`listen_half_refused`), or a
    /// dial's roots read as a listener's.
    #[test]
    fn a_listeners_half_is_read_in_upstreams_order() {
        const HOST: &str = "No such file or directory (os error 2)";
        let pem = || Some(b"PEM".to_vec());
        let half = |cert: Option<Vec<u8>>, key: Option<Vec<u8>>| CapiTlsConfig {
            listen_cert_pem: cert,
            listen_key_pem: key.map(Into::into),
            ..CapiTlsConfig::default()
        };
        let failed = || Some(TlsFileUnread::Failed(String::from(HOST)));
        let read = TlsUnread::default();
        let refused = |tls: &CapiTlsConfig, unread: &TlsUnread| listen_half_refused(tls, unread);
        assert_eq!(refused(&half(pem(), pem()), &read), None, "CONTROL");
        assert_eq!(
            refused(&half(None, None), &read).as_deref(),
            Some("Missing TLS private key."),
            "the key is read before the chain"
        );
        assert_eq!(
            refused(&half(None, Some(Vec::new())), &read).as_deref(),
            Some("Empty TLS key.")
        );
        let key_unread = TlsUnread {
            listen_private_key: failed(),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, None), &key_unread),
            Some(format!("Invalid TLS private key file: {HOST}"))
        );
        let key_empty = TlsUnread {
            listen_private_key: Some(TlsFileUnread::Empty),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, None), &key_empty).as_deref(),
            Some("Empty TLS key.")
        );
        assert_eq!(
            refused(&half(None, pem()), &read).as_deref(),
            Some("Missing tls certificates.")
        );
        let chain_unread = TlsUnread {
            listen_certificate: failed(),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, pem()), &chain_unread),
            Some(format!("Invalid TLS certificate file: {HOST}"))
        );
        let chain_empty = TlsUnread {
            listen_certificate: Some(TlsFileUnread::Empty),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, pem()), &chain_empty),
            None,
            "a chain of no certificate is the library's to judge"
        );
        let not_base64 = || Some(TlsFileUnread::NotBase64(String::from("InvalidByte(0, 33)")));
        let words = "Unable to perform base64 decoding: InvalidByte(0, 33)";
        let key_text = TlsUnread {
            listen_private_key: not_base64(),
            ..TlsUnread::default()
        };
        let chain_text = TlsUnread {
            listen_certificate: not_base64(),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, None), &key_text).as_deref(),
            Some(words)
        );
        assert_eq!(
            refused(&half(None, pem()), &chain_text).as_deref(),
            Some(words)
        );
        let roots_unread = TlsUnread {
            root_ca_certificate: failed(),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(pem(), pem()), &roots_unread),
            None,
            "a dial's roots are no listener's"
        );
        let mutual = CapiTlsConfig {
            require_client_auth: true,
            ..half(pem(), pem())
        };
        assert_eq!(
            refused(&mutual, &read).as_deref(),
            Some("Missing root certificates while mTLS is enabled.")
        );
        assert_eq!(refused(&mutual, &roots_unread).as_deref(), Some(HOST));
        let rooted = CapiTlsConfig {
            root_ca_pem: pem(),
            ..mutual
        };
        assert_eq!(refused(&rooted, &read), None);
    }

    /// A roots file that holds nothing, read at the link, is roots of no certificate: a dial takes
    /// them for the public authorities alone and is made, as zenoh's is, unless the session
    /// refuses such roots (`tls-empty-roots-refused`), where the dial is left unmade; a roots file
    /// that could not be read leaves it unmade either way, and a roots file read whole makes it
    /// (the CONTROL). Turned red by an empty roots file taken for one that could not be read
    /// (`roots_read`), or by a refusal that ignores the policy.
    #[test]
    fn a_dial_whose_root_file_holds_nothing_trusts_the_public_authorities() {
        let rooted = CapiTlsConfig {
            root_ca_pem: Some(b"PEM".to_vec()),
            ..CapiTlsConfig::default()
        };
        let made = |tls: &CapiTlsConfig, unread: &TlsUnread| {
            let made = material_of(tls, unread, &[], &[], BOTH).expect("no listener to refuse");
            (made.dials, made.tls.root_ca_pem)
        };
        assert!(
            made(&rooted, &TlsUnread::default()).0,
            "CONTROL: roots read whole make the dial"
        );
        let empty = TlsUnread {
            root_ca_certificate: Some(TlsFileUnread::Empty),
            ..TlsUnread::default()
        };
        let unrooted = CapiTlsConfig::default();
        assert_eq!(made(&unrooted, &empty), (true, Some(Vec::new())));
        let refusing = CapiTlsConfig {
            refuse_empty_roots: true,
            ..CapiTlsConfig::default()
        };
        assert!(!made(&refusing, &empty).0, "the session refuses such roots");
        let failed = TlsUnread {
            root_ca_certificate: Some(TlsFileUnread::Failed(String::from("gone"))),
            ..TlsUnread::default()
        };
        assert!(!made(&unrooted, &failed).0, "roots that could not be read");
    }

    /// The first secure listener the build carries is the one a half that cannot be made is
    /// refused at, in upstream's words for its scheme; a listener of a scheme the build does not
    /// carry, and a session with no secure listener, are not refused for it, and the listener's
    /// half is dropped where no listener takes it (the CONTROL). Turned red by a listener of a
    /// scheme the build lacks read as one (`carried`), or a refusal in other words
    /// (`MaterialRefused`'s `Display`).
    #[test]
    fn a_secure_listener_whose_half_cannot_be_made_is_refused_in_upstreams_words() {
        let half = CapiTlsConfig {
            listen_cert_pem: Some(b"PEM".to_vec()),
            ..CapiTlsConfig::default()
        };
        let read = TlsUnread::default();
        let none = material_of(&half, &read, &[], &[], BOTH).expect("CONTROL: no listener");
        assert_eq!(
            none.tls.listen_cert_pem, None,
            "CONTROL: the half is dropped"
        );
        assert!(none.listener.is_none());
        let tls = [
            "tcp/127.0.0.1:7447".to_owned(),
            "tls/127.0.0.1:7447".to_owned(),
        ];
        assert!(
            material_of(&half, &read, &tls, &[], &[Secure::Quic]).is_ok(),
            "a scheme the build does not carry"
        );
        let refused = material_of(&half, &read, &tls, &[], BOTH).expect_err("no key");
        assert_eq!(
            refused.to_string(),
            "Cannot create a new TLS listener on 127.0.0.1:7447. Missing TLS private key."
        );
        let quic = ["quic/127.0.0.1:7447".to_owned()];
        let refused = material_of(&half, &read, &quic, &[], BOTH).expect_err("no key");
        assert_eq!(
            refused.to_string(),
            "Cannot create a new QUIC listener on 127.0.0.1:7447: Missing TLS private key."
        );
    }
    /// Each allocation of the material the links take refused alone, for the session's and an
    /// endpoint's own: it is whole, or refused for want of memory. The CONTROL is the making whose
    /// every allocation is given, the last of each. Turned red by a block asked for by a door that
    /// ends the program, or by a refusal said of the listener.
    #[cfg(any(
        feature = "link-dispatch",
        feature = "tls-mbedtls",
        feature = "tls-rustls"
    ))]
    #[test]
    fn the_material_is_whole_or_refused_at_each_allocation_refused_alone() {
        use crate::tests::redial_heap::refused_at;

        let whole = || CapiTlsConfig {
            root_ca_pem: Some(b"PEM".to_vec()),
            listen_cert_pem: Some(b"PEM".to_vec()),
            listen_key_pem: Some(b"KEY".to_vec().into()),
            ..CapiTlsConfig::default()
        };
        let session = whole();
        let own = [EndpointMaterial {
            role: TlsRole::Dial,
            row: 0,
            tls: whole(),
            unread: TlsUnread::default(),
            handshake_timeout_ms: None,
            switch_unread: None,
        }];
        let connect = ["tls/127.0.0.1:7447".to_owned()];
        let of_session = || {
            material_of(&session, &TlsUnread::default(), &[], &[], BOTH)
                .map(|made| assert_eq!(made.tls.root_ca_pem, session.root_ca_pem))
        };
        let of_endpoint = || {
            endpoint_tls(&connect, &[], &own, true, BOTH)
                .map(|made| assert_eq!(made[0].tls.listen_key_pem, session.listen_key_pem))
        };
        // The three parts, and for an endpoint its row and its text beside them.
        type Making<'a> = &'a dyn Fn() -> Result<(), MaterialRefused>;
        let forms: [(Making<'_>, usize); 2] = [(&of_session, 3), (&of_endpoint, 5)];
        for (make, blocks) in forms {
            for given in 0..=blocks {
                let mut made = None;
                let (_, reached) = refused_at(given, || made = Some(make()));
                assert_eq!(reached, given < blocks, "allocation {given} of {blocks}");
                match made.expect("the making answered") {
                    Ok(()) => assert!(!reached, "whole without allocation {given}"),
                    Err(MaterialRefused::NoMemory) => assert!(reached, "CONTROL"),
                    Err(refused) => panic!("not for want of memory: {refused}"),
                }
            }
        }
    }

    /// An endpoint's own material is handed by the text and the row the engine is handed it with;
    /// read at the link, a dial whose roots file could not be read is left unmade, and a secure
    /// listener of its own whose half cannot be made refuses the open in upstream's words, while
    /// the session's half is judged at none of those listeners. Turned red by an endpoint handed
    /// by its stated text, a row of the other role, a dial made of roots that could not be read,
    /// or a listener of its own judged by the session's half.
    #[test]
    fn an_endpoints_own_material_is_handed_by_the_engines_text_and_judged_alone() {
        let own = |role, row, tls: CapiTlsConfig, unread: TlsUnread| EndpointMaterial {
            role,
            row,
            tls,
            unread,
            handshake_timeout_ms: Some(500),
            switch_unread: None,
        };
        let connect = [
            "tcp/127.0.0.1:7446".to_owned(),
            "tls/127.0.0.1:7447#root_ca_certificate_file=x;so_sndbuf=4096".to_owned(),
        ];
        let listen =
            ["tls/127.0.0.1:7448#listen_certificate_file=c;listen_private_key_file=k".to_owned()];
        let whole_listener = CapiTlsConfig {
            listen_cert_pem: Some(b"PEM".to_vec()),
            listen_key_pem: Some(b"KEY".to_vec().into()),
            ..CapiTlsConfig::default()
        };
        let failed_roots = TlsUnread {
            root_ca_certificate: Some(TlsFileUnread::Failed(String::from("gone"))),
            ..TlsUnread::default()
        };
        let stated = [
            own(TlsRole::Dial, 1, CapiTlsConfig::default(), failed_roots),
            own(TlsRole::Listen, 0, whole_listener, TlsUnread::default()),
        ];
        let made =
            endpoint_tls(&connect, &listen, &stated, true, BOTH).expect("the listener is whole");
        let [dial, listener] = made.as_slice() else {
            panic!("one of each role: {made:?}");
        };
        assert_eq!(
            (dial.role, dial.row, dial.endpoint.as_str()),
            (TlsRole::Dial, 1, "tls/127.0.0.1:7447#so_sndbuf=4096")
        );
        assert!(!dial.dials, "roots that could not be read");
        assert_eq!(
            (listener.role, listener.row, listener.endpoint.as_str()),
            (TlsRole::Listen, 0, "tls/127.0.0.1:7448")
        );
        assert!(listener.dials);
        assert_eq!(listener.handshake_timeout_ms, Some(500));

        let half = CapiTlsConfig {
            listen_cert_pem: Some(b"PEM".to_vec()),
            ..CapiTlsConfig::default()
        };
        let read = TlsUnread::default();
        assert!(
            material_of(&half, &read, &listen, &stated, BOTH)
                .expect("no listener of the session's")
                .listener
                .is_none(),
            "a listener of its own is not the session's"
        );
        assert!(
            material_of(&half, &read, &listen, &[], BOTH).is_err(),
            "CONTROL: the session's own listener"
        );
        let halved = [own(TlsRole::Listen, 0, half, TlsUnread::default())];
        let refused = endpoint_tls(&connect, &listen, &halved, true, BOTH).expect_err("no key");
        assert_eq!(
            refused.to_string(),
            "Cannot create a new TLS listener on 127.0.0.1:7448. Missing TLS private key."
        );
        // Read at the open, the material is the channel's to judge where it is made.
        assert!(endpoint_tls(&connect, &listen, &halved, false, BOTH).is_ok());
    }

    /// A switch of an endpoint its link cannot read refuses the open at the endpoint's own listener,
    /// in upstream's words for the switch and before the half is read, and leaves the endpoint's
    /// dial unmade, which fails alone; the same material with every switch read makes both (the
    /// CONTROL). Turned red by a switch passed over (`EndpointMaterial::switch_unread`), or one said
    /// in another's words (`switch_refused`).
    #[test]
    fn an_endpoints_switch_its_link_cannot_read_is_refused_in_upstreams_words() {
        let connect = ["quic/127.0.0.1:7447".to_owned()];
        let listen = ["quic/127.0.0.1:7448".to_owned()];
        let made = |role, unread: Option<&'static str>| {
            let own = EndpointMaterial {
                role,
                row: 0,
                tls: CapiTlsConfig {
                    listen_cert_pem: Some(b"PEM".to_vec()),
                    listen_key_pem: unread.is_none().then(|| b"KEY".to_vec().into()),
                    ..CapiTlsConfig::default()
                },
                unread: TlsUnread::default(),
                handshake_timeout_ms: None,
                switch_unread: unread.map(|key| TlsSwitchUnread {
                    key,
                    value: String::from("maybe"),
                }),
            };
            endpoint_tls(&connect, &listen, &[own], true, BOTH)
                .map(|made| made[0].dials)
                .map_err(|refused| refused.to_string())
        };
        assert_eq!(made(TlsRole::Listen, None), Ok(true), "CONTROL");
        assert_eq!(made(TlsRole::Dial, None), Ok(true), "CONTROL");
        for (key, named) in [
            ("close_link_on_expiration", "close on expiration"),
            ("enable_mtls", "enable mTLS"),
            ("verify_name_on_connect", "server name verification"),
        ] {
            let said = format!(
                "Cannot create a new QUIC listener on 127.0.0.1:7448: Unknown {named} argument: maybe"
            );
            assert_eq!(made(TlsRole::Listen, Some(key)), Err(said));
            assert_eq!(made(TlsRole::Dial, Some(key)), Ok(false), "{key}");
        }
    }
}
