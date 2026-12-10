// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The material a channel is made of, read on its own: an identity and its zid, and roots, as a
//! build without the channel (`channel` off) reads them too. The channel's sessions meet in
//! `channel`.

use std::string::String;
use std::vec;
use std::vec::Vec;

use core::net::{IpAddr, Ipv4Addr};

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use wz_session_core::credential_identity::zid_from_spki_der;

use crate::{Identity, MaterialCause, MaterialError, MaterialPart, Roots};

#[cfg(feature = "channel")]
mod channel;

/// A certificate authority: a P-256 key and its self-signed root.
struct Authority {
    key: KeyPair,
    cert: rcgen::Certificate,
}

/// An end certificate an authority issued, with its key.
struct End {
    key: KeyPair,
    cert: rcgen::Certificate,
}

impl Authority {
    fn new() -> Self {
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("parameters");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let cert = params.self_signed(&key).expect("a root");
        Self { key, cert }
    }

    /// An end certificate for `usage` covering `localhost` and 127.0.0.1, valid within `years`
    /// (from and to) when given.
    fn issue(&self, usage: ExtendedKeyUsagePurpose, years: Option<(i32, i32)>) -> End {
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = CertificateParams::new(vec![String::from("localhost")]).expect("params");
        params
            .subject_alt_names
            .push(SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        params.extended_key_usages = vec![usage];
        if let Some((from, to)) = years {
            params.not_before = rcgen::date_time_ymd(from, 1, 1);
            params.not_after = rcgen::date_time_ymd(to, 1, 1);
        }
        let cert = params
            .signed_by(&key, &self.cert, &self.key)
            .expect("an end certificate");
        End { key, cert }
    }

    fn server(&self) -> End {
        self.issue(ExtendedKeyUsagePurpose::ServerAuth, None)
    }

    fn client(&self) -> End {
        self.issue(ExtendedKeyUsagePurpose::ClientAuth, None)
    }
}

impl End {
    fn zid(&self) -> [u8; 16] {
        zid_from_spki_der(&self.key.public_key_der())
    }
}

/// An identity names the zid its end certificate's key names, which is the one a peer computes
/// from the chain it is presented, and not its authority's. Turned red by a zid read off another
/// certificate of the chain, or by another hash of the key.
#[test]
fn an_identity_names_the_zid_of_its_end_certificates_key() {
    let authority = Authority::new();
    let end = authority.client();
    let chain = [end.cert.pem(), authority.cert.pem()].concat();
    let identity =
        Identity::from_pem(chain.as_bytes(), end.key.serialize_pem().as_bytes()).expect("a chain");
    assert_eq!(identity.zid(), Ok(end.zid()));
    assert_ne!(
        identity.zid(),
        Ok(zid_from_spki_der(&authority.key.public_key_der())),
        "the end's key, not its authority's"
    );
}

/// Roots for a dial that hold no certificate are the public authorities alone, as zenoh's dial
/// reads them, where the same PEM read as the roots a listener verifies clients by is refused (the
/// CONTROL, `Roots::of`); a dial's roots that hold a certificate add it to the authorities, and a
/// PEM that does not parse is refused for a dial too. Turned red by a dial's roots read as a
/// listener's (`Roots::for_dial` asking for a client verifier), or a PEM error taken for roots
/// that hold nothing.
#[test]
fn roots_for_a_dial_that_hold_no_certificate_are_the_public_authorities() {
    use rustls::pki_types::pem::Error as PemError;

    let public = webpki_roots::TLS_SERVER_ROOTS.len();
    assert!(
        matches!(
            Roots::of(Some(b"no PEM here")),
            Err(MaterialError {
                part: MaterialPart::Roots,
                cause: MaterialCause::Verifier(rustls::server::VerifierBuilderError::NoRootAnchors)
            })
        ),
        "CONTROL: the roots a listener verifies clients by"
    );
    for empty in [&b""[..], b"no PEM here"] {
        let roots = Roots::for_dial(empty).expect("roots that hold no certificate");
        assert_eq!(roots.servers().roots.len(), public);
        assert!(roots.clients().is_none());
    }
    let ca = Authority::new();
    let pem = ca.cert.pem();
    let rooted = Roots::for_dial(pem.as_bytes()).expect("roots of one authority");
    assert_eq!(rooted.servers().roots.len(), public + 1);
    let cut = &pem[..pem.rfind("-----END").expect("an end marker")];
    assert!(matches!(
        Roots::for_dial(cut.as_bytes()),
        Err(MaterialError {
            part: MaterialPart::Roots,
            cause: MaterialCause::Pem(PemError::MissingSectionEnd { .. })
        })
    ));
}

/// Material that does not parse is refused with the PEM it was read from and the PEM reader's own
/// error, kept whole: a chain cut before its end, a key PEM that holds no key and one cut before
/// its end, and roots cut before their end; the whole material is the control. Turned red by a
/// cause folded into one error (`Identity::from_pem`, `Roots::of`), or a PEM named for another.
#[test]
fn material_that_does_not_parse_names_its_pem_and_the_readers_error() {
    use rustls::pki_types::pem::Error as PemError;

    let ca = Authority::new();
    let end = ca.server();
    let cert = end.cert.pem();
    let key = end.key.serialize_pem();
    assert!(
        Identity::from_pem(cert.as_bytes(), key.as_bytes()).is_ok(),
        "CONTROL"
    );
    let cut = |pem: &str| String::from(&pem[..pem.rfind("-----END").expect("an end marker")]);
    assert!(matches!(
        Identity::from_pem(cut(&cert).as_bytes(), key.as_bytes()),
        Err(MaterialError {
            part: MaterialPart::Chain,
            cause: MaterialCause::Pem(PemError::MissingSectionEnd { .. })
        })
    ));
    assert!(matches!(
        Identity::from_pem(cert.as_bytes(), cert.as_bytes()),
        Err(MaterialError {
            part: MaterialPart::Key,
            cause: MaterialCause::Pem(PemError::NoItemsFound)
        })
    ));
    assert!(matches!(
        Identity::from_pem(cert.as_bytes(), cut(&key).as_bytes()),
        Err(MaterialError {
            part: MaterialPart::Key,
            cause: MaterialCause::Pem(PemError::MissingSectionEnd { .. })
        })
    ));
    assert!(Roots::of(Some(ca.cert.pem().as_bytes())).is_ok(), "CONTROL");
    assert!(matches!(
        Roots::of(Some(cut(&ca.cert.pem()).as_bytes())),
        Err(MaterialError {
            part: MaterialPart::Roots,
            cause: MaterialCause::Pem(PemError::MissingSectionEnd { .. })
        })
    ));
}
