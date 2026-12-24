// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The RSA identity a node's `transport/auth/pubkey` keys name, read from the document and
//! checked as the `rsa` crate checks a key it decodes, held as the validated PKCS#1 DER of the
//! private key. An engine builds its key object from those bytes; this crate links no
//! cryptography, only the PKCS#1 encoding and the big-integer arithmetic of the checks.
//!
//! # The checks are rsa 0.9.10's, no more and no fewer
//!
//! A key the open accepts is one `rsa::RsaPrivateKey::from_pkcs1_pem` (or `read_pkcs1_pem_file`)
//! accepts, and a public key is one `rsa::RsaPublicKey::from_pkcs1_pem` accepts, with the same
//! error value: the PEM and DER decoding is the `pkcs1` crate's own (its blanket
//! `DecodeRsaPrivateKey` / `DecodeRsaPublicKey` impls over the two `TryFrom` impls below, as
//! `rsa` reaches them), and what `rsa` checks of the decoded integers is transcribed here from
//! its source, cited at each check. `tests` pins the verdicts against `rsa` itself.

use std::path::Path;

use num_bigint_dig::BigUint;
use num_integer::Integer;
use num_traits::{One, ToPrimitive};
use pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
use zeroize::Zeroizing;

use crate::pubkey_pem::PubKeyPemConfig;

/// rsa 0.9.10 `src/key.rs` @ `pub const MIN_PUB_EXPONENT: u64 = 2;`.
const MIN_PUB_EXPONENT: u64 = 2;
/// rsa 0.9.10 `src/key.rs` @ `pub const MAX_PUB_EXPONENT: u64 = (1 << 33) - 1;`.
const MAX_PUB_EXPONENT: u64 = (1 << 33) - 1;
/// rsa 0.9.10 `src/key.rs` @ `pub const MAX_SIZE: usize = 4096;`, the bound
/// `RsaPublicKey::new` applies and `RsaPrivateKey::from_components` does not.
const MAX_SIZE: usize = 4096;

/// A node's RSA identity: the PKCS#1 DER of its private key, checked as `rsa` checks it, and
/// whose public half is the configured public key. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct PubKeyIdentity {
    private_key_der: Zeroizing<Vec<u8>>,
}

impl PubKeyIdentity {
    /// The private key as PKCS#1 DER (`RSAPrivateKey`), which `rsa`'s `from_pkcs1_der` accepts.
    pub fn private_key_pkcs1_der(&self) -> &[u8] {
        &self.private_key_der
    }
}

impl core::fmt::Debug for PubKeyIdentity {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("PubKeyIdentity(..)")
    }
}

/// Why an RSA identity could not be built from config.
#[derive(Debug)]
pub enum PubKeyLoadError {
    /// A public key was given without its private half.
    MissingPrivateKey {
        /// Whether the half that WAS given came from `*_pem` or `*_file`.
        from_file: bool,
    },
    /// A private key was given without its public half.
    MissingPublicKey {
        /// Whether the half that WAS given came from `*_pem` or `*_file`.
        from_file: bool,
    },
    /// The public key could not be decoded (or its file could not be read).
    PublicKey(pkcs1::Error),
    /// The private key could not be decoded (or its file could not be read).
    PrivateKey(pkcs1::Error),
    /// The configured public key is not the public half of the configured
    /// private key. See [`identity_from_config`] for why this is refused here.
    Mismatched,
}

impl core::fmt::Display for PubKeyLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let src = |from_file: &bool| if *from_file { "file" } else { "PEM" };
        match self {
            Self::MissingPrivateKey { from_file } => {
                write!(f, "missing Rsa Private Key: {}", src(from_file))
            }
            Self::MissingPublicKey { from_file } => {
                write!(f, "missing Rsa Public Key: {}", src(from_file))
            }
            Self::PublicKey(e) => write!(f, "invalid Rsa Public Key: {e}"),
            Self::PrivateKey(e) => write!(f, "invalid Rsa Private Key: {e}"),
            Self::Mismatched => write!(
                f,
                "the configured Rsa Public Key is not the public half of the \
                 configured Rsa Private Key"
            ),
        }
    }
}

impl std::error::Error for PubKeyLoadError {}

/// The node's RSA identity from the four config keys, read and checked — the wz analogue of
/// zenoh `AuthPubKey::from_config`. An engine builds its key from the identity this returns.
///
/// `Ok(None)` means "pubkey is not configured", which is upstream's answer when
/// none of the four keys is present; the caller decides whether that is fine.
///
/// # Precedence and the asymmetric refusals are upstream's
///
/// The inline PEM pair is tried FIRST and the file pair second, and giving one
/// half of either pair is an ERROR rather than a fall-through to the other pair.
/// Both are load-bearing: an operator who sets `public_key_pem` and misspells
/// `private_key_pem` must be told, not silently demoted to the file pair or to no
/// identity at all.
///
/// # The one stated divergence: a mismatched pair is refused HERE
///
/// Upstream stores the configured public key ALONGSIDE the private one and
/// advertises it on the wire, so a mismatched pair is accepted by `from_config`
/// and fails later — the peer encrypts its challenge under a key this node has no
/// private half for, and the handshake dies on a decrypt error with no mention of
/// config. wz's pubkey method (`wz_auth::pubkey::PubKeyMethod`) DERIVES its
/// public key from its private one (`RsaPublicKey::from(&private_key)`), so the
/// same mismatched config would otherwise be silently repaired here and diverge
/// the other way — wz completing a handshake upstream refuses.
///
/// Refusing at load is the only one of the three that is both faithful in OUTCOME
/// (the pair authenticates nobody either way) and honest about WHY. It moves the
/// refusal earlier and names the cause; it never accepts a configuration upstream
/// rejects, nor rejects one upstream accepts and uses.
pub fn identity_from_config(
    config: PubKeyPemConfig<'_>,
) -> Result<Option<PubKeyIdentity>, PubKeyLoadError> {
    // First, inline PEM text — upstream's first arm.
    match (config.public_key_pem, config.private_key_pem) {
        (Some(public), Some(private)) => {
            let public =
                CheckedPublic::from_pkcs1_pem(public).map_err(PubKeyLoadError::PublicKey)?;
            let private =
                CheckedPrivate::from_pkcs1_pem(private).map_err(PubKeyLoadError::PrivateKey)?;
            return checked_pair(public, private).map(Some);
        }
        (Some(_), None) => return Err(PubKeyLoadError::MissingPrivateKey { from_file: false }),
        (None, Some(_)) => return Err(PubKeyLoadError::MissingPublicKey { from_file: false }),
        (None, None) => {}
    }

    // Second, PEM files — upstream's second arm.
    match (config.public_key_file, config.private_key_file) {
        (Some(public), Some(private)) => {
            let public = CheckedPublic::read_pkcs1_pem_file(Path::new(public))
                .map_err(PubKeyLoadError::PublicKey)?;
            let private = CheckedPrivate::read_pkcs1_pem_file(Path::new(private))
                .map_err(PubKeyLoadError::PrivateKey)?;
            return checked_pair(public, private).map(Some);
        }
        (Some(_), None) => return Err(PubKeyLoadError::MissingPrivateKey { from_file: true }),
        (None, Some(_)) => return Err(PubKeyLoadError::MissingPublicKey { from_file: true }),
        (None, None) => {}
    }

    Ok(None)
}

/// Refuse a public key that is not the public half of `private`: `rsa` compares
/// `RsaPublicKey::from(&private)` with the configured one, which is `n` and `e` both.
fn checked_pair(
    public: CheckedPublic,
    private: CheckedPrivate,
) -> Result<PubKeyIdentity, PubKeyLoadError> {
    if public.n == private.n && public.e == private.e {
        Ok(PubKeyIdentity {
            private_key_der: private.der,
        })
    } else {
        Err(PubKeyLoadError::Mismatched)
    }
}

/// A public key `rsa::RsaPublicKey::from_pkcs1_der` accepts: its two integers.
struct CheckedPublic {
    n: BigUint,
    e: BigUint,
}

/// A private key `rsa::RsaPrivateKey::from_pkcs1_der` accepts: its public integers and its DER.
struct CheckedPrivate {
    n: BigUint,
    e: BigUint,
    der: Zeroizing<Vec<u8>>,
}

/// rsa 0.9.10 `src/encoding.rs` @ `fn verify_algorithm_id(algorithm: &pkcs8::AlgorithmIdentifierRef)`.
/// The PKCS#1 decoders hand the RSA identifier themselves, so this holds by construction; it is
/// kept so the two `TryFrom` impls read as `rsa`'s do.
fn verify_algorithm_id(algorithm: &pkcs8::AlgorithmIdentifierRef) -> pkcs8::spki::Result<()> {
    algorithm.assert_algorithm_oid(pkcs1::ALGORITHM_OID)?;

    if algorithm.parameters_any()? != pkcs8::der::asn1::Null.into() {
        return Err(pkcs8::spki::Error::KeyMalformed);
    }

    Ok(())
}

/// rsa 0.9.10 `src/encoding.rs` @ `impl TryFrom<pkcs8::PrivateKeyInfo<'_>> for RsaPrivateKey {`.
impl TryFrom<pkcs8::PrivateKeyInfo<'_>> for CheckedPrivate {
    type Error = pkcs8::Error;

    fn try_from(private_key_info: pkcs8::PrivateKeyInfo<'_>) -> pkcs8::Result<Self> {
        verify_algorithm_id(&private_key_info.algorithm)?;

        let pkcs1_key = pkcs1::RsaPrivateKey::try_from(private_key_info.private_key)?;

        // Multi-prime RSA keys not currently supported
        if pkcs1_key.version() != pkcs1::Version::TwoPrime {
            return Err(pkcs1::Error::Version.into());
        }

        let n = BigUint::from_bytes_be(pkcs1_key.modulus.as_bytes());
        let e = BigUint::from_bytes_be(pkcs1_key.public_exponent.as_bytes());
        let d = Zeroizing::new(BigUint::from_bytes_be(
            pkcs1_key.private_exponent.as_bytes(),
        ));
        let primes = Zeroizing::new(vec![
            BigUint::from_bytes_be(pkcs1_key.prime1.as_bytes()),
            BigUint::from_bytes_be(pkcs1_key.prime2.as_bytes()),
        ]);
        // `RsaPrivateKey::from_components(n, e, d, primes)`, whose prime recovery runs only for
        // fewer than two primes and so never on this path, then `k.validate()?`; any error is
        // `.map_err(|_| pkcs8::Error::KeyMalformed)`.
        validate(&n, &e, &d, &primes).map_err(|_| pkcs8::Error::KeyMalformed)?;
        Ok(Self {
            n,
            e,
            der: Zeroizing::new(private_key_info.private_key.to_vec()),
        })
    }
}

/// rsa 0.9.10 `src/encoding.rs` @ `impl TryFrom<pkcs8::SubjectPublicKeyInfoRef<'_>> for RsaPublicKey {`.
impl TryFrom<pkcs8::SubjectPublicKeyInfoRef<'_>> for CheckedPublic {
    type Error = pkcs8::spki::Error;

    fn try_from(spki: pkcs8::SubjectPublicKeyInfoRef<'_>) -> pkcs8::spki::Result<Self> {
        verify_algorithm_id(&spki.algorithm)?;

        let pkcs1_key = pkcs1::RsaPublicKey::try_from(
            spki.subject_public_key
                .as_bytes()
                .ok_or(pkcs8::spki::Error::KeyMalformed)?,
        )?;
        let n = BigUint::from_bytes_be(pkcs1_key.modulus.as_bytes());
        let e = BigUint::from_bytes_be(pkcs1_key.public_exponent.as_bytes());
        // `RsaPublicKey::new(n, e)`, which is `new_with_max_size(n, e, Self::MAX_SIZE)`.
        check_public_with_max_size(&n, &e, Some(MAX_SIZE))
            .map_err(|_| pkcs8::spki::Error::KeyMalformed)?;
        Ok(Self { n, e })
    }
}

/// A check `rsa` refuses a key by; which one is not part of the verdict, since both decoders
/// fold every one into `KeyMalformed`.
struct Refused;

/// rsa 0.9.10 `src/key.rs` @ `fn check_public_with_max_size(` (lines 501-533).
fn check_public_with_max_size(
    n: &BigUint,
    e: &BigUint,
    max_size: Option<usize>,
) -> Result<(), Refused> {
    if let Some(max_size) = max_size {
        if n.bits() > max_size {
            return Err(Refused);
        }
    }

    let e_u64 = e.to_u64().ok_or(Refused)?;

    if e >= n || n.is_even() {
        return Err(Refused);
    }

    if e.is_even() {
        return Err(Refused);
    }

    if e_u64 < MIN_PUB_EXPONENT {
        return Err(Refused);
    }

    if e_u64 > MAX_PUB_EXPONENT {
        return Err(Refused);
    }

    Ok(())
}

/// rsa 0.9.10 `src/key.rs` @ `pub fn validate(&self) -> Result<()> {` (lines 387-418):
/// `check_public(self)` (no size bound), the product of the primes, and `de ≡ 1 mod p-1`.
fn validate(n: &BigUint, e: &BigUint, d: &BigUint, primes: &[BigUint]) -> Result<(), Refused> {
    check_public_with_max_size(n, e, None)?;

    // Check that Πprimes == n.
    let mut m = BigUint::one();
    for prime in primes {
        // Any primes ≤ 1 will cause divide-by-zero panics later.
        if *prime <= BigUint::one() {
            return Err(Refused);
        }
        m *= prime;
    }
    if m != *n {
        return Err(Refused);
    }

    // Check that de ≡ 1 mod p-1, for each prime.
    let mut de = Zeroizing::new(e.clone());
    *de *= d.clone();
    for prime in primes {
        let congruence: BigUint = &*de % (prime - BigUint::one());
        if !congruence.is_one() {
            return Err(Refused);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    //! Every verdict here is compared with the one `rsa` gives the same text, through the loader
    //! the tokio runtime used before this module: a check added or dropped above turns a case red.
    use super::*;
    use pkcs1::der::{Document, Encode};
    use pkcs1::{LineEnding, UintRef};
    use rand::{rngs::StdRng, SeedableRng};
    use rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey};
    use rsa::traits::{PrivateKeyParts, PublicKeyParts};

    /// What `rsa` says of an inline pair: the key, or the refusal as text.
    fn rsa_verdict(public: &str, private: &str) -> Result<rsa::RsaPrivateKey, String> {
        use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
        let public = rsa::RsaPublicKey::from_pkcs1_pem(public)
            .map_err(|e| format!("{:?}", PubKeyLoadError::PublicKey(e)))?;
        let private = rsa::RsaPrivateKey::from_pkcs1_pem(private)
            .map_err(|e| format!("{:?}", PubKeyLoadError::PrivateKey(e)))?;
        if rsa::RsaPublicKey::from(&private) != public {
            return Err(format!("{:?}", PubKeyLoadError::Mismatched));
        }
        Ok(private)
    }

    /// What this module says of the same pair, the identity read back by `rsa`.
    fn our_verdict(public: &str, private: &str) -> Result<rsa::RsaPrivateKey, String> {
        identity_from_config(PubKeyPemConfig {
            public_key_pem: Some(public),
            private_key_pem: Some(private),
            ..PubKeyPemConfig::default()
        })
        .map(|identity| {
            let identity = identity.expect("a stated pair is an identity or a refusal");
            <rsa::RsaPrivateKey as rsa::pkcs1::DecodeRsaPrivateKey>::from_pkcs1_der(
                identity.private_key_pkcs1_der(),
            )
            .expect("an identity held is a key rsa reads")
        })
        .map_err(|e| format!("{e:?}"))
    }

    /// The key of `seed`, small for test speed.
    fn keypair(seed: u64) -> rsa::RsaPrivateKey {
        rsa::RsaPrivateKey::new(&mut StdRng::seed_from_u64(seed), 512)
            .expect("512-bit test RSA key")
    }

    fn uint(value: &BigUintRsa) -> Vec<u8> {
        value.to_bytes_be()
    }

    type BigUintRsa = rsa::BigUint;

    /// A private key's PEM with the given integers, the others taken from `key`.
    fn private_pem(key: &rsa::RsaPrivateKey, edit: impl FnOnce(&mut [Vec<u8>; 8])) -> String {
        let primes = key.primes();
        let mut parts = [
            uint(key.n()),
            uint(key.e()),
            uint(key.d()),
            uint(&primes[0]),
            uint(&primes[1]),
            uint(&(key.d() % (&primes[0] - 1u8))),
            uint(&(key.d() % (&primes[1] - 1u8))),
            vec![1],
        ];
        edit(&mut parts);
        let der = pkcs1::RsaPrivateKey {
            modulus: UintRef::new(&parts[0]).expect("modulus"),
            public_exponent: UintRef::new(&parts[1]).expect("e"),
            private_exponent: UintRef::new(&parts[2]).expect("d"),
            prime1: UintRef::new(&parts[3]).expect("p"),
            prime2: UintRef::new(&parts[4]).expect("q"),
            exponent1: UintRef::new(&parts[5]).expect("dp"),
            exponent2: UintRef::new(&parts[6]).expect("dq"),
            coefficient: UintRef::new(&parts[7]).expect("qinv"),
            other_prime_infos: None,
        }
        .to_der()
        .expect("private DER");
        Document::try_from(der)
            .expect("document")
            .to_pem("RSA PRIVATE KEY", LineEnding::LF)
            .expect("private PEM")
    }

    /// A public key's PEM with modulus `n` and exponent `e`, big-endian.
    fn public_pem(n: &[u8], e: &[u8]) -> String {
        let der = pkcs1::RsaPublicKey {
            modulus: UintRef::new(n).expect("modulus"),
            public_exponent: UintRef::new(e).expect("e"),
        }
        .to_der()
        .expect("public DER");
        Document::try_from(der)
            .expect("document")
            .to_pem("RSA PUBLIC KEY", LineEnding::LF)
            .expect("public PEM")
    }

    /// `value` plus `by`, big-endian.
    fn plus(value: &[u8], by: u32) -> Vec<u8> {
        (BigUintRsa::from_bytes_be(value) + by).to_bytes_be()
    }

    /// Both verdicts on one pair, held equal, and ours returned for the case's own claim.
    fn judged(public: &str, private: &str) -> Result<rsa::RsaPrivateKey, String> {
        let ours = our_verdict(public, private);
        assert_eq!(ours, rsa_verdict(public, private), "the verdict is rsa's");
        ours
    }

    #[test]
    fn a_valid_pair_is_the_identity_rsa_reads() {
        let key = keypair(1);
        let public = rsa::RsaPublicKey::from(&key)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = key.to_pkcs1_pem(LineEnding::LF).expect("private PEM");
        assert_eq!(
            judged(&public, &private),
            Ok(key),
            "the identity held is the key"
        );
    }

    #[test]
    fn a_public_key_that_is_not_the_private_keys_half_is_refused() {
        let key = keypair(2);
        let private = private_pem(&key, |_| {});
        let n = uint(key.n());
        let e = uint(key.e());
        // Another odd modulus of the same size, and another odd exponent in range.
        assert!(judged(&public_pem(&plus(&n, 2), &e), &private).is_err());
        assert!(judged(&public_pem(&n, &plus(&e, 2)), &private).is_err());
        assert_eq!(
            our_verdict(&public_pem(&plus(&n, 2), &e), &private),
            Err(format!("{:?}", PubKeyLoadError::Mismatched))
        );
    }

    #[test]
    fn a_private_key_whose_primes_do_not_make_its_modulus_is_refused() {
        let key = keypair(3);
        let public = public_pem(&uint(key.n()), &uint(key.e()));
        let private = private_pem(&key, |parts| parts[3] = plus(&parts[3], 2));
        assert!(judged(&public, &private).is_err());
        let one_as_prime = private_pem(&key, |parts| parts[3] = vec![1]);
        assert!(judged(&public, &one_as_prime).is_err());
    }

    #[test]
    fn a_private_key_whose_exponent_does_not_invert_e_is_refused() {
        let key = keypair(4);
        let public = public_pem(&uint(key.n()), &uint(key.e()));
        let private = private_pem(&key, |parts| parts[2] = plus(&parts[2], 2));
        assert!(judged(&public, &private).is_err());
        // CONTROL: the same edit of a field rsa does not check is held.
        let unchecked = private_pem(&key, |parts| parts[5] = plus(&parts[5], 2));
        assert!(judged(&public, &unchecked).is_ok());
    }

    #[test]
    fn a_public_modulus_over_4096_bits_is_refused() {
        let key = keypair(5);
        let private = private_pem(&key, |_| {});
        let mut wide = vec![0u8; 4097_usize.div_ceil(8)];
        wide[0] = 0x01;
        *wide.last_mut().expect("bytes") = 0x01;
        assert!(judged(&public_pem(&wide, &uint(key.e())), &private).is_err());
        let mut at_bound = vec![0xffu8; 4096 / 8];
        at_bound[0] = 0x80;
        assert_eq!(
            our_verdict(&public_pem(&at_bound, &uint(key.e())), &private),
            Err(format!("{:?}", PubKeyLoadError::Mismatched)),
            "CONTROL: a 4096-bit modulus is read, and refused only as not the key's half"
        );
        assert_eq!(
            rsa_verdict(&public_pem(&at_bound, &uint(key.e())), &private),
            Err(format!("{:?}", PubKeyLoadError::Mismatched))
        );
    }

    #[test]
    fn a_public_exponent_out_of_range_is_refused() {
        let key = keypair(6);
        let n = uint(key.n());
        let private = private_pem(&key, |_| {});
        for e in [
            vec![1u8],
            vec![4],
            ((1u64 << 33) + 1).to_be_bytes().to_vec(),
            vec![0x01; 9],
        ] {
            assert!(judged(&public_pem(&n, &e), &private).is_err(), "e = {e:?}");
        }
        // The private key's own exponent is held to the same range.
        let over = ((1u64 << 33) + 1).to_be_bytes().to_vec();
        let edited = private_pem(&key, |parts| parts[1] = over.clone());
        assert!(judged(&public_pem(&n, &uint(key.e())), &edited).is_err());
    }

    #[test]
    fn an_even_modulus_and_a_text_that_is_not_a_key_are_refused() {
        let key = keypair(7);
        let private = private_pem(&key, |_| {});
        let mut even = uint(key.n());
        *even.last_mut().expect("bytes") &= 0xfe;
        assert!(judged(&public_pem(&even, &uint(key.e())), &private).is_err());
        let public = public_pem(&uint(key.n()), &uint(key.e()));
        assert!(judged("not a key", &private).is_err());
        assert!(judged(&public, "not a key").is_err());
        assert!(
            judged(&private, &private).is_err(),
            "a private key's label is not a public one"
        );
    }

    #[test]
    fn a_file_pair_is_read_as_rsa_reads_it() {
        let key = keypair(8);
        let public = rsa::RsaPublicKey::from(&key)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = key.to_pkcs1_pem(LineEnding::LF).expect("private PEM");
        let dir = tempfile::tempdir().expect("dir");
        let public_path = dir.path().join("public.pem");
        let private_path = dir.path().join("private.pem");
        std::fs::write(&public_path, &public).expect("write");
        std::fs::write(&private_path, private.as_bytes()).expect("write");
        let held = identity_from_config(PubKeyPemConfig {
            public_key_file: public_path.to_str(),
            private_key_file: private_path.to_str(),
            ..PubKeyPemConfig::default()
        })
        .expect("a readable pair")
        .expect("an identity");
        assert_eq!(
            <rsa::RsaPrivateKey as rsa::pkcs1::DecodeRsaPrivateKey>::from_pkcs1_der(
                held.private_key_pkcs1_der()
            )
            .ok(),
            rsa_verdict(&public, &private).ok()
        );
        let missing = identity_from_config(PubKeyPemConfig {
            public_key_file: public_path.to_str(),
            private_key_file: Some("/nonexistent/wz-private.pem"),
            ..PubKeyPemConfig::default()
        });
        assert!(matches!(missing, Err(PubKeyLoadError::PrivateKey(_))));
    }

    #[test]
    fn half_a_pair_is_refused_and_no_key_is_no_identity() {
        assert!(matches!(
            identity_from_config(PubKeyPemConfig::default()),
            Ok(None)
        ));
        let half = identity_from_config(PubKeyPemConfig {
            public_key_pem: Some("x"),
            ..PubKeyPemConfig::default()
        });
        assert!(matches!(
            half,
            Err(PubKeyLoadError::MissingPrivateKey { from_file: false })
        ));
        let half = identity_from_config(PubKeyPemConfig {
            private_key_file: Some("x"),
            ..PubKeyPemConfig::default()
        });
        assert!(matches!(
            half,
            Err(PubKeyLoadError::MissingPublicKey { from_file: true })
        ));
    }

    #[test]
    fn the_identity_is_never_printed() {
        let key = keypair(9);
        let public = rsa::RsaPublicKey::from(&key)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = key.to_pkcs1_pem(LineEnding::LF).expect("private PEM");
        let held = identity_from_config(PubKeyPemConfig {
            public_key_pem: Some(public.as_str()),
            private_key_pem: Some(private.as_str()),
            ..PubKeyPemConfig::default()
        })
        .expect("valid")
        .expect("held");
        assert_eq!(format!("{held:?}"), "PubKeyIdentity(..)");
    }
}
