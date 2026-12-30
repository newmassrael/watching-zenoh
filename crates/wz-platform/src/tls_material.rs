// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The TLS material a C-ABI `z_open` carries, already RESOLVED to PEM bytes.
//!
//! It is the platform's because both engines take it: the tokio engine builds rustls configs from
//! these bytes, and the cooperative engine builds the Mbed TLS channel's identity and roots from
//! the same ones. What each does with them is the engine's; that the edge which holds the key
//! spellings resolved "path or base64" before this value was made is not (the reading is
//! `wz-tls-pem`'s).

use alloc::string::String;
use alloc::vec::Vec;

use crate::secret_bytes::{copy_of, SecretBytes};

/// The TLS material a C-ABI `z_open` carries, already RESOLVED to PEM bytes.
///
/// R311y534 — this replaces the two `Option<String>` listen-cert PATHS the quic
/// acceptor used to take, and the reason is that the pico key set is wider than
/// a pair of paths in two independent directions. Each certificate value has a
/// PATH form and a `*_BASE64` inline form (`Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY`
/// vs `..._BASE64_KEY`), and the upstream examples use the INLINE one by default
/// — their PEM blobs are compiled into the program. And the dial side needs
/// material the listen side never did: a root CA to verify the peer against, a
/// name-verification policy, and an optional client cert for mTLS.
///
/// So the shim resolves "path or base64" ONCE, on the ABI side where the key
/// numbers live, and hands PEM BYTES across. That keeps the engines free of
/// key-encoding knowledge and makes the two forms indistinguishable downstream,
/// which is what they are: `-C ca.pem` and the inline bundle are the same trust
/// decision written two ways.
///
/// All fields default to `None`/`false`, which is the cert-free tcp/udp/ws path
/// — [`Default`] is what a non-TLS `z_open` passes.
///
/// `Debug` is written out and never prints a PEM: the two private-key fields are secrets, and
/// the certificate fields are shown by size only so that the output of a logged config stays
/// the same shape whether or not a field is public.
///
/// It has no `Clone`, which ends the program where the heap has no room for a block of the copy, and
/// so neither has what holds it: a copy is asked for with [`Self::try_clone`].
///
/// ```compile_fail,E0277
/// fn copied<T: Clone>() {}
/// copied::<wz_platform::tls_material::CapiTlsConfig>();
/// ```
#[derive(Default)]
pub struct CapiTlsConfig {
    /// The trust bundle a `tls/...` DIAL verifies the peer's server cert
    /// against (pico `Z_CONFIG_TLS_ROOT_CA_CERTIFICATE{,_BASE64}_KEY`). `None`
    /// leaves a `tls/...` dial without TLS material, which the runtime reports
    /// as an unsupported dial rather than silently dialing in the clear.
    pub root_ca_pem: Option<Vec<u8>>,
    /// Whether the peer cert must name the dialed host (pico
    /// `Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY`, zenoh's `verify_name_on_connect`). Both
    /// upstreams check the name unless told not to; the stock pico examples state `"false"`
    /// themselves, as they dial a numeric `tls/127.0.0.1:<port>` while their bundled cert names
    /// `localhost`. [`Default`] leaves it `false` as part of the cert-free value a non-TLS open
    /// passes; an edge that reads TLS keys states it itself.
    pub verify_name_on_connect: bool,
    /// The client cert a MUTUAL-TLS dial presents (pico
    /// `Z_CONFIG_TLS_CONNECT_CERTIFICATE{,_BASE64}_KEY` + its private key),
    /// gated by `Z_CONFIG_TLS_ENABLE_MTLS_KEY`. Both-or-neither.
    pub connect_cert_pem: Option<Vec<u8>>,
    pub connect_key_pem: Option<SecretBytes>,
    /// The cert chain + private key a `tls/...` or `quic/...` LISTEN presents
    /// (pico `Z_CONFIG_TLS_LISTEN_{CERTIFICATE,PRIVATE_KEY}{,_BASE64}_KEY`).
    /// zenoh feeds ONE tls block to both backends, so one pair serves both.
    pub listen_cert_pem: Option<Vec<u8>>,
    pub listen_key_pem: Option<SecretBytes>,
    /// Require and verify a CLIENT cert on the accept side (pico
    /// `Z_CONFIG_TLS_ENABLE_MTLS_KEY` read by a listener). The bundle is
    /// [`Self::root_ca_pem`], mirroring pico, which uses the one CA value for
    /// both roles.
    pub require_client_auth: bool,
    /// Whether a dial refuses [`Self::root_ca_pem`] when it holds no certificate (the session's
    /// `tls-empty-roots-refused` policy, zenoh-pico's reading). Off, as zenoh, such a dial
    /// verifies the server against the library's public authorities alone, as one with no roots
    /// does. A listener under mutual TLS refuses such roots either way.
    pub refuse_empty_roots: bool,
    /// Whether a `tls/` or `quic/` link is closed when the certificate chain its peer presented
    /// expires (zenoh's `transport/link/tls/close_link_on_expiration`, off unless stated). Read
    /// only by an engine that closes such a link; zenoh-pico states no such key.
    pub close_link_on_expiration: bool,
    /// The pre-shared key a link's two ends prove in place of certificates (RFC 4279), stated on
    /// its endpoint alone and never beside a certificate, a key or mutual TLS: one stated makes
    /// the link of this key, and every other field is unread for it. Of no bytes without
    /// `tls-psk`, and named in every build, so a value written out field by field is written the
    /// same way whichever crate of the build turned the feature on.
    pub psk: PskMaterial,
}

/// The pre-shared key of a link's material, when one is stated ([`CapiTlsConfig::psk`]): with
/// `tls-psk`, the key or none; without it, nothing, and of no bytes.
#[derive(Default, PartialEq, Eq)]
pub struct PskMaterial(#[cfg(feature = "tls-psk")] Option<TlsPsk>);

impl PskMaterial {
    /// The material of `psk`.
    #[cfg(feature = "tls-psk")]
    pub fn of(psk: TlsPsk) -> Self {
        Self(Some(psk))
    }

    /// A copy of the key stated, if one is; `None` where the heap has no room for it.
    fn try_clone(&self) -> Option<Self> {
        #[cfg(feature = "tls-psk")]
        {
            let Some(psk) = &self.0 else {
                return Some(Self(None));
            };
            psk.try_clone().map(Self::of)
        }
        #[cfg(not(feature = "tls-psk"))]
        {
            Some(Self())
        }
    }

    /// Whether a key is stated.
    fn is_stated(&self) -> bool {
        #[cfg(feature = "tls-psk")]
        {
            self.0.is_some()
        }
        #[cfg(not(feature = "tls-psk"))]
        {
            false
        }
    }

    /// The key stated, if one is.
    #[cfg(feature = "tls-psk")]
    pub fn get(&self) -> Option<&TlsPsk> {
        self.0.as_ref()
    }
}

#[cfg(feature = "tls-psk")]
impl core::fmt::Debug for PskMaterial {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(not(feature = "tls-psk"))]
impl core::fmt::Debug for PskMaterial {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("None")
    }
}

/// A pre-shared key and the identity it is named by, as a link's TLS material.
///
/// `Debug` shows the length of the key and never its bytes.
#[cfg(feature = "tls-psk")]
#[derive(PartialEq, Eq)]
pub struct TlsPsk {
    /// The key's bytes, [`Self::KEY_MIN`] to [`Self::KEY_MAX`] of them.
    pub key: SecretBytes,
    /// The identity a dial names the key by and a listener requires, 1 to
    /// [`Self::IDENTITY_MAX`] bytes.
    pub identity: Vec<u8>,
    /// Whether a stream link of the key takes TLS 1.2 with a peer that speaks no TLS 1.3. A
    /// channel that has no such exchange of a key refuses the material.
    pub takes_tls12: bool,
}

#[cfg(feature = "tls-psk")]
impl TlsPsk {
    /// The fewest bytes of a key: 128 bits.
    pub const KEY_MIN: usize = 16;
    /// The most bytes of a key, the buffer a secure channel holds it in: 256 bits.
    pub const KEY_MAX: usize = 32;
    /// The most bytes of an identity, the buffer a secure channel holds it in.
    pub const IDENTITY_MAX: usize = 128;

    /// A copy of the key and its name; `None` where the heap has no room for one of them.
    pub fn try_clone(&self) -> Option<Self> {
        Some(Self {
            key: self.key.try_clone()?,
            identity: copy_of(&self.identity)?,
            takes_tls12: self.takes_tls12,
        })
    }
}

#[cfg(feature = "tls-psk")]
impl core::fmt::Debug for TlsPsk {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TlsPsk")
            .field("key", &format_args!("{} bytes", self.key.len()))
            .field("identity", &String::from_utf8_lossy(&self.identity))
            .field("takes_tls12", &self.takes_tls12)
            .finish()
    }
}

/// A PEM field as `None` or `Some(<n> bytes)`: the size says whether material arrived, the
/// bytes themselves are not for a log.
struct PemSize<'a>(Option<&'a [u8]>);

impl core::fmt::Debug for PemSize<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            None => f.write_str("None"),
            Some(pem) => write!(f, "Some({} bytes)", pem.len()),
        }
    }
}

impl core::fmt::Debug for CapiTlsConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut shown = f.debug_struct("CapiTlsConfig");
        shown
            .field("root_ca_pem", &PemSize(self.root_ca_pem.as_deref()))
            .field("verify_name_on_connect", &self.verify_name_on_connect)
            .field(
                "connect_cert_pem",
                &PemSize(self.connect_cert_pem.as_deref()),
            )
            .field("connect_key_pem", &PemSize(self.connect_key_pem.as_deref()))
            .field("listen_cert_pem", &PemSize(self.listen_cert_pem.as_deref()))
            .field("listen_key_pem", &PemSize(self.listen_key_pem.as_deref()))
            .field("require_client_auth", &self.require_client_auth)
            .field("refuse_empty_roots", &self.refuse_empty_roots)
            .field("close_link_on_expiration", &self.close_link_on_expiration);
        // Shown where a key can be stated, so a build without one shows what it always did.
        #[cfg(feature = "tls-psk")]
        shown.field("psk", &self.psk);
        shown.finish()
    }
}

/// The half of a link a value of TLS material is made for: the end that dials, or the end that
/// listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsRole {
    /// The end that dials an endpoint.
    Dial,
    /// The end that listens on an endpoint.
    Listen,
}

/// The material of one endpoint whose locator states TLS keys of its own, already laid over the
/// session's by the edge that holds the key spellings.
#[derive(Debug)]
pub struct EndpointTls {
    /// The endpoint's text as the engine is handed it: what its dial or its listen names it by.
    pub endpoint: String,
    /// The endpoint's row among those of its role the engine is handed, in the order it is handed
    /// them: what tells apart two endpoints whose texts are one, which the engine is handed
    /// without the config their material was read from.
    pub row: usize,
    /// Whether the endpoint is dialled or listened on.
    pub role: TlsRole,
    /// The material a link of the endpoint is made of.
    pub tls: CapiTlsConfig,
    /// Whether a dial of the endpoint may be made of that material: `false` where the edge read the
    /// material where the link is made and a file of the dial's half could not be read, so the
    /// endpoint's dial is refused as it is made, never made of other material in its place.
    pub dials: bool,
    /// How long a listener of the endpoint gives a peer to finish the handshake, where its locator
    /// states it; `None` keeps the session's.
    pub handshake_timeout_ms: Option<u64>,
}

/// Whether a dial is made of the session's own material, and what becomes of the session where
/// that material makes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionDial {
    /// A dial of an endpoint the session is told to dial may be made of it: material that makes
    /// none refuses the session.
    #[default]
    Stated,
    /// Only a node the session finds, or is told of, is dialled with it: material that makes no
    /// dial refuses that dial as it is made, and the session stands.
    Found,
    /// As [`Self::Found`], and the edge could not read the material: the dial is refused as it is
    /// made, never made of other material in its place.
    Unread,
}

/// The TLS material of a session's links: the session's own, and that of each endpoint whose
/// locator states keys of its own.
///
/// zenoh-pico reads a `tls/` locator's `#` config with its link's keys and fills each key the
/// locator leaves out from the session's config before the link is made, for a dial and a listen
/// alike, so an endpoint's material differs from its neighbour's only by what its own locator
/// states. The merge is the edge's, which knows the key spellings; an engine only asks which
/// material a link of an endpoint is made of ([`Self::for_link`]).
#[derive(Debug, Default)]
pub struct SessionTls {
    /// The material the session's keys state: what a link of an endpoint without keys of its own
    /// is made of, and every link of an endpoint the session found rather than was told.
    pub session: CapiTlsConfig,
    /// Whether a dial is made of [`Self::session`].
    pub dial: SessionDial,
    /// The endpoints whose locator states keys of its own, each with its merged material.
    pub endpoints: Vec<EndpointTls>,
}

impl SessionTls {
    /// The material a link of `endpoint` in `role` is made of: the endpoint's own when its locator
    /// stated keys, the session's otherwise. `endpoint` is the text the engine was handed; an
    /// engine that holds its endpoints by that text alone, and not by their rows, is answered the
    /// first endpoint's of two whose texts are one.
    pub fn for_link(&self, role: TlsRole, endpoint: &str) -> &CapiTlsConfig {
        self.endpoints
            .iter()
            .find(|own| own.role == role && own.endpoint == endpoint)
            .map_or(&self.session, |own| &own.tls)
    }

    /// Whether anything here may be refused when a channel is made of it: material the session
    /// states, or an endpoint that states keys of its own. Without it, an engine whose links take no
    /// channel has none to make.
    pub fn states_material(&self) -> bool {
        self.session.states_material() || !self.endpoints.is_empty()
    }

    /// State whether the dials of this material refuse roots that hold no certificate
    /// ([`CapiTlsConfig::refuse_empty_roots`]): the session's policy, stated over the session's
    /// material and each endpoint's alike.
    pub fn refuse_empty_roots(&mut self, refuse: bool) {
        self.session.refuse_empty_roots = refuse;
        for own in &mut self.endpoints {
            own.tls.refuse_empty_roots = refuse;
        }
    }
}

impl From<CapiTlsConfig> for SessionTls {
    fn from(session: CapiTlsConfig) -> Self {
        Self {
            session,
            ..Self::default()
        }
    }
}

impl CapiTlsConfig {
    /// A copy of the material, each part in a block of its own and each key's wiped as the first is;
    /// `None`, and nothing kept, where the heap has no room for one of them.
    pub fn try_clone(&self) -> Option<Self> {
        let pem = |held: &Option<Vec<u8>>| match held {
            Some(pem) => copy_of(pem).map(Some),
            None => Some(None),
        };
        let key = |held: &Option<SecretBytes>| match held {
            Some(key) => key.try_clone().map(Some),
            None => Some(None),
        };
        Some(Self {
            root_ca_pem: pem(&self.root_ca_pem)?,
            verify_name_on_connect: self.verify_name_on_connect,
            connect_cert_pem: pem(&self.connect_cert_pem)?,
            connect_key_pem: key(&self.connect_key_pem)?,
            listen_cert_pem: pem(&self.listen_cert_pem)?,
            listen_key_pem: key(&self.listen_key_pem)?,
            require_client_auth: self.require_client_auth,
            refuse_empty_roots: self.refuse_empty_roots,
            close_link_on_expiration: self.close_link_on_expiration,
            psk: self.psk.try_clone()?,
        })
    }

    /// Whether any certificate, private key or pre-shared key is stated, whichever end it is for.
    // Every field is named, so one added is judged here.
    fn states_material(&self) -> bool {
        let Self {
            root_ca_pem,
            verify_name_on_connect: _,
            connect_cert_pem,
            connect_key_pem,
            listen_cert_pem,
            listen_key_pem,
            require_client_auth: _,
            refuse_empty_roots: _,
            close_link_on_expiration: _,
            psk,
        } = self;
        root_ca_pem.is_some()
            || connect_cert_pem.is_some()
            || connect_key_pem.is_some()
            || listen_cert_pem.is_some()
            || listen_key_pem.is_some()
            || psk.is_stated()
    }

    /// The mTLS client-auth pair (certificate chain, private key), `Some` only when BOTH halves
    /// are present.
    ///
    /// Separate from the fields because "mTLS enabled" and "the material for it
    /// arrived" are two conditions, and a half-configured pair must not silently
    /// degrade to one-way TLS.
    pub fn client_auth_pair(&self) -> Option<(&[u8], &SecretBytes)> {
        match (&self.connect_cert_pem, &self.connect_key_pem) {
            (Some(cert), Some(key)) => Some((cert, key)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn debug_shows_the_size_of_a_pem_and_never_its_bytes() {
        let config = CapiTlsConfig {
            connect_key_pem: Some(b"-----BEGIN PRIVATE KEY-----SECRETCONNECT".to_vec().into()),
            listen_key_pem: Some(b"-----BEGIN PRIVATE KEY-----SECRETLISTEN".to_vec().into()),
            listen_cert_pem: Some(b"-----BEGIN CERTIFICATE-----PUBLIC".to_vec()),
            ..CapiTlsConfig::default()
        };
        let shown = format!("{config:?}");
        assert!(!shown.contains("SECRET"), "a private key leaked: {shown}");
        assert!(!shown.contains("BEGIN"), "a PEM leaked: {shown}");
        assert!(shown.contains("connect_key_pem: Some(40 bytes)"), "{shown}");
        assert!(shown.contains("root_ca_pem: None"), "{shown}");
    }

    /// A pre-shared key is shown by its length and identity, never its bytes. Turned red by a
    /// `Debug` of `TlsPsk` that prints the key.
    #[cfg(feature = "tls-psk")]
    #[test]
    fn debug_shows_the_length_of_a_pre_shared_key_and_never_its_bytes() {
        let config = CapiTlsConfig {
            psk: PskMaterial::of(TlsPsk {
                key: b"SECRETSECRETSECR".to_vec().into(),
                identity: b"wz-node".to_vec(),
                takes_tls12: false,
            }),
            ..CapiTlsConfig::default()
        };
        let shown = format!("{config:?}");
        assert!(!shown.contains("SECRET"), "a key leaked: {shown}");
        assert!(shown.contains("16 bytes"), "{shown}");
        assert!(shown.contains("wz-node"), "{shown}");
    }

    /// Each certificate and key counts as material alone, for either end, and so does an endpoint
    /// that states keys of its own; the switches over them do not. Turned red by a member left out
    /// of `CapiTlsConfig::states_material`, or by `SessionTls::states_material` reading the
    /// session's alone.
    #[test]
    fn any_certificate_or_key_is_material_and_a_switch_is_not() {
        let switches = CapiTlsConfig {
            verify_name_on_connect: true,
            require_client_auth: true,
            refuse_empty_roots: true,
            close_link_on_expiration: true,
            ..CapiTlsConfig::default()
        };
        let switches = SessionTls::from(switches);
        assert!(!switches.states_material());
        let pem = || Some(b"pem".to_vec());
        let key = || Some(SecretBytes::from(b"key".to_vec()));
        let one_each = [
            CapiTlsConfig {
                root_ca_pem: pem(),
                ..CapiTlsConfig::default()
            },
            CapiTlsConfig {
                connect_cert_pem: pem(),
                ..CapiTlsConfig::default()
            },
            CapiTlsConfig {
                connect_key_pem: key(),
                ..CapiTlsConfig::default()
            },
            CapiTlsConfig {
                listen_cert_pem: pem(),
                ..CapiTlsConfig::default()
            },
            CapiTlsConfig {
                listen_key_pem: key(),
                ..CapiTlsConfig::default()
            },
            #[cfg(feature = "tls-psk")]
            CapiTlsConfig {
                psk: PskMaterial::of(TlsPsk {
                    key: b"0123456789abcdef".to_vec().into(),
                    identity: b"wz-node".to_vec(),
                    takes_tls12: false,
                }),
                ..CapiTlsConfig::default()
            },
        ];
        for stated in one_each {
            let shown = format!("{stated:?}");
            assert!(SessionTls::from(stated).states_material(), "{shown}");
        }
        let own = SessionTls {
            endpoints: alloc::vec![EndpointTls {
                endpoint: "tls/127.0.0.1:7447".into(),
                row: 0,
                role: TlsRole::Dial,
                tls: CapiTlsConfig::default(),
                dials: true,
                handshake_timeout_ms: None,
            }],
            ..switches
        };
        assert!(own.states_material(), "an endpoint with keys of its own");
    }

    #[test]
    fn the_client_auth_pair_needs_both_halves() {
        let both = CapiTlsConfig {
            connect_cert_pem: Some(b"cert".to_vec()),
            connect_key_pem: Some(b"key".to_vec().into()),
            ..CapiTlsConfig::default()
        };
        assert_eq!(
            both.client_auth_pair().map(|(cert, key)| (cert, &key[..])),
            Some((b"cert".as_slice(), b"key".as_slice()))
        );

        let cert_only = CapiTlsConfig {
            connect_cert_pem: Some(b"cert".to_vec()),
            ..CapiTlsConfig::default()
        };
        assert_eq!(cert_only.client_auth_pair(), None, "a half is not a pair");
        assert_eq!(CapiTlsConfig::default().client_auth_pair(), None);
    }

    /// An endpoint whose locator stated keys is made of its own material in the role it was
    /// stated for, and every other link of the session's. Turned red by a lookup that ignores the
    /// role or the endpoint's text.
    #[test]
    fn a_link_is_made_of_its_endpoints_material_in_its_role_and_else_the_sessions() {
        let tls = SessionTls {
            session: CapiTlsConfig {
                root_ca_pem: Some(b"session".to_vec()),
                ..CapiTlsConfig::default()
            },
            endpoints: alloc::vec![EndpointTls {
                endpoint: String::from("tls/127.0.0.1:7447"),
                row: 0,
                role: TlsRole::Dial,
                tls: CapiTlsConfig {
                    root_ca_pem: Some(b"own".to_vec()),
                    ..CapiTlsConfig::default()
                },
                dials: true,
                handshake_timeout_ms: None,
            }],
            ..SessionTls::default()
        };
        let roots = |role, endpoint| tls.for_link(role, endpoint).root_ca_pem.as_deref().unwrap();
        assert_eq!(roots(TlsRole::Dial, "tls/127.0.0.1:7447"), b"own");
        assert_eq!(roots(TlsRole::Listen, "tls/127.0.0.1:7447"), b"session");
        assert_eq!(roots(TlsRole::Dial, "tls/127.0.0.1:7448"), b"session");
        let plain = SessionTls::from(CapiTlsConfig::default());
        assert!(plain.endpoints.is_empty());
        assert!(plain
            .for_link(TlsRole::Dial, "tls/127.0.0.1:7447")
            .root_ca_pem
            .is_none());
    }

    /// The session's refusal of roots that hold no certificate is stated over its own material
    /// and each endpoint's alike, and nothing else of them moves. Turned red by an endpoint's
    /// material left out (`SessionTls::refuse_empty_roots`).
    #[test]
    fn a_refusal_of_empty_roots_is_stated_over_every_link_of_the_session() {
        let mut tls = SessionTls {
            session: CapiTlsConfig::default(),
            endpoints: alloc::vec![EndpointTls {
                endpoint: String::from("tls/127.0.0.1:7447"),
                row: 0,
                role: TlsRole::Dial,
                tls: CapiTlsConfig {
                    root_ca_pem: Some(b"own".to_vec()),
                    ..CapiTlsConfig::default()
                },
                dials: true,
                handshake_timeout_ms: None,
            }],
            ..SessionTls::default()
        };
        let refused = |tls: &SessionTls| {
            [
                tls.session.refuse_empty_roots,
                tls.endpoints[0].tls.refuse_empty_roots,
            ]
        };
        assert_eq!(refused(&tls), [false, false], "CONTROL");
        tls.refuse_empty_roots(true);
        assert_eq!(refused(&tls), [true, true]);
        assert_eq!(
            tls.endpoints[0].tls.root_ca_pem.as_deref(),
            Some(&b"own"[..])
        );
        tls.refuse_empty_roots(false);
        assert_eq!(refused(&tls), [false, false]);
    }
}
