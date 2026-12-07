// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's secure links (`tls/` and `quic/`) are made of, from the certificate material
//! its plan read and the files of it the open left unread (the `tls-material-at-link` policy):
//! the material the links take, whether a dial may be made of it, and the first secure listener
//! the plan states, refused in upstream's words where upstream's listener would not be added. An
//! ABI hands what this answers to `crate::tls::HostTls::from_config_at_link` and
//! `crate::quic::quic_tls_at_link`.

use std::borrow::Cow;
use std::fmt;
use std::net::SocketAddr;

use wz_open_plan::open_plan::{TlsFileUnread, TlsUnread};
use wz_platform::tls_material::CapiTlsConfig;

/// The scheme of a listener the secure links carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secure {
    /// `tls/`.
    Tls,
    /// `quic/`.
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
        "quic" => Secure::Quic,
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
pub struct Material<'a> {
    /// The certificate material.
    pub tls: Cow<'a, CapiTlsConfig>,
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
        }
    }
}

impl std::error::Error for MaterialRefused {}

/// The material a session's secure links are made of: `stated`, the plan's, where the plan
/// `listen`s on a secure listener of a scheme in `carried`; and without the listener's half
/// where it states none, which upstream reads only as it makes such a listener, so a session that
/// states half a listener's material and listens on no secure port opens, as upstream's does. A
/// stated listener whose half lacks what upstream's server reads, or whose file the open left
/// `unread`, is refused at the first such listener ([`MaterialRefused::Listener`]). A file of
/// the dial's half left unread leaves the dial unmade ([`Material::dials`]); a certificate or
/// roots file that holds nothing is the PEM of no certificate, as upstream reads an empty file,
/// which a dial takes for the public authorities alone unless the session refuses such roots
/// (`CapiTlsConfig::refuse_empty_roots`, the `tls-empty-roots-refused` policy).
pub fn material_of<'a>(
    stated: &'a CapiTlsConfig,
    unread: &TlsUnread,
    listen: &[String],
    carried: &[Secure],
) -> Result<Material<'a>, MaterialRefused> {
    let mutual = stated.require_client_auth;
    let empty = Some(TlsFileUnread::Empty);
    let roots_read = match &unread.root_ca_certificate {
        None => true,
        Some(TlsFileUnread::Empty) => !stated.refuse_empty_roots,
        Some(TlsFileUnread::Failed(_)) => false,
    };
    let dials = roots_read
        && !(mutual
            && (unread.connect_certificate.is_some() || unread.connect_private_key.is_some()));
    let read_empty = |pem: &Option<Vec<u8>>, kept: &Option<TlsFileUnread>| {
        if *kept == empty {
            Some(Vec::new())
        } else {
            pem.clone()
        }
    };
    let Some((secure, address)) = listen.iter().find_map(|at| secure_listener(at, carried)) else {
        return Ok(Material {
            tls: Cow::Owned(CapiTlsConfig {
                listen_cert_pem: None,
                listen_key_pem: None,
                root_ca_pem: read_empty(&stated.root_ca_pem, &unread.root_ca_certificate),
                ..stated.clone()
            }),
            dials,
            listener: None,
        });
    };
    let addr = resolved(secure, address)?;
    if let Some(why) = listen_half_refused(stated, unread) {
        return Err(MaterialRefused::Listener { secure, addr, why });
    }
    let tls = if unread.listen_certificate == empty || unread.root_ca_certificate == empty {
        Cow::Owned(CapiTlsConfig {
            listen_cert_pem: read_empty(&stated.listen_cert_pem, &unread.listen_certificate),
            root_ca_pem: read_empty(&stated.root_ca_pem, &unread.root_ca_certificate),
            ..stated.clone()
        })
    } else {
        Cow::Borrowed(stated)
    };
    Ok(Material {
        tls,
        dials,
        listener: Some((secure, addr)),
    })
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

/// Why upstream's server makes no listener of `tls`'s listener half before it parses it, in its
/// words and in the order it reads the half (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `.map_err(|e| zerror!("Invalid TLS private key file: {}", e))?)`,
/// `Err(zerror!("Empty TLS key.").into())`, `Err(zerror!("Missing TLS private key.").into())`,
/// `.map_err(|e| zerror!("Invalid TLS certificate file: {}", e))?);`,
/// `Err(zerror!("Missing tls certificates.").into())`,
/// `|| Err(zerror!("Missing root certificates while mTLS is enabled.")),`): its key, then its
/// chain, each a file the open left unread (`unread`, with what reading it answered) or none,
/// then the roots mutual TLS verifies a client by, a file that could not be opened quoted in the
/// host's words as upstream's `?` on it hands them on. `None` for a half that passes those
/// reads; what its PEM makes is the library's to judge.
pub fn listen_half_refused(tls: &CapiTlsConfig, unread: &TlsUnread) -> Option<String> {
    match (&unread.listen_private_key, tls.listen_key_pem.as_deref()) {
        (Some(TlsFileUnread::Failed(host)), _) => {
            return Some(format!("Invalid TLS private key file: {host}"))
        }
        (Some(TlsFileUnread::Empty), _) => return Some(String::from("Empty TLS key.")),
        (None, None) => return Some(String::from("Missing TLS private key.")),
        (None, Some(key)) if key.is_empty() => return Some(String::from("Empty TLS key.")),
        (None, Some(_)) => {}
    }
    match (&unread.listen_certificate, &tls.listen_cert_pem) {
        (Some(TlsFileUnread::Failed(host)), _) => {
            return Some(format!("Invalid TLS certificate file: {host}"))
        }
        (None, None) => return Some(String::from("Missing tls certificates.")),
        (Some(TlsFileUnread::Empty), _) | (None, Some(_)) => {}
    }
    if tls.require_client_auth {
        match (&unread.root_ca_certificate, &tls.root_ca_pem) {
            (Some(TlsFileUnread::Failed(host)), _) => return Some(host.clone()),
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
            listen_key_pem: key,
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
            let made = material_of(tls, unread, &[], BOTH).expect("no listener to refuse");
            (made.dials, made.tls.root_ca_pem.clone())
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
        let none = material_of(&half, &read, &[], BOTH).expect("CONTROL: no listener");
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
            material_of(&half, &read, &tls, &[Secure::Quic]).is_ok(),
            "a scheme the build does not carry"
        );
        let refused = material_of(&half, &read, &tls, BOTH).expect_err("no key");
        assert_eq!(
            refused.to_string(),
            "Cannot create a new TLS listener on 127.0.0.1:7447. Missing TLS private key."
        );
        let quic = ["quic/127.0.0.1:7447".to_owned()];
        let refused = material_of(&half, &read, &quic, BOTH).expect_err("no key");
        assert_eq!(
            refused.to_string(),
            "Cannot create a new QUIC listener on 127.0.0.1:7447: Missing TLS private key."
        );
    }
}
