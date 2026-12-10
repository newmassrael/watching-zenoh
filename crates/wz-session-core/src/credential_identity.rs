// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The zid a credential's public key names (decision D1 of
//! `docs/session-lifecycle-intent.md`).
//!
//! A zid is sixteen bytes a node chooses for itself, so on its own it proves
//! nothing: any peer can claim any zid. This module fixes the one derivation
//! that makes a zid a claim a peer can only make by holding a private key: the
//! first sixteen bytes of SHA-256 over the DER `SubjectPublicKeyInfo` of the key
//! the peer authenticated with. It is the self-certifying identifier of HIP
//! (RFC 7401, the Host Identity Tag) and of SFS, and it needs no certificate
//! authority: whoever proved possession of the key also proved the zid.
//!
//! The input is the `SubjectPublicKeyInfo` and not a key type, so one rule
//! covers every secure channel that carries a public key, whatever its
//! algorithm (decision D9): today the key of a TLS or QUIC certificate. The key
//! of the public-key authentication extension is deliberately not one: that
//! proof is not bound to the frames after the handshake. A peer whose zid is not
//! derived this way still exchanges data as before; it is only never
//! [`zid_is_bound`].
//!
//! No allocation and no feature gate: the MCU profile shares the rule, and the
//! hash is the `sha2` the cookie path already links. For the same reason the
//! module holds the rule every comparison of two zids rests on, that two
//! spellings of one zid are one zid ([`crate::credential_identity::canonical_zid`],
//! [`crate::credential_identity::zid_from_wire`]).

use sha2::{Digest, Sha256};

/// The width of a zid on the wire at its widest, and of every derived one.
pub const CREDENTIAL_ZID_BYTES: usize = 16;

/// The zid the key in `spki_der` names: the first [`CREDENTIAL_ZID_BYTES`]
/// bytes of SHA-256 over the DER `SubjectPublicKeyInfo`.
pub fn zid_from_spki_der(spki_der: &[u8]) -> [u8; CREDENTIAL_ZID_BYTES] {
    let digest = Sha256::digest(spki_der);
    let mut zid = [0u8; CREDENTIAL_ZID_BYTES];
    for (into, byte) in zid.iter_mut().zip(digest.iter()) {
        *into = *byte;
    }
    zid
}

/// The canonical, length-trimmed form of a zid: the little-endian bytes with the
/// trailing zero high bytes dropped, which is how zenoh sends one.
///
/// The ONE place that rule is written, and in this module because every profile
/// builds it. Two spellings of one zid are the same zid to zenoh, so a comparison
/// of raw bytes would call them two nodes; a caller matching a zid it READ against
/// a zid it PARSED or was given compares both through this
/// (`crate::zid_hex::same_zid`, [`zid_from_wire`]).
pub fn canonical_zid(zid: &[u8]) -> &[u8] {
    let end = zid
        .iter()
        .rposition(|&b| b != 0)
        .map_or(0, |i| i.saturating_add(1));
    zid.get(..end).unwrap_or(zid)
}

/// The zid `wire_zid` spells, read back to sixteen bytes, or `None` for bytes
/// that spell no zid (longer than sixteen, or zero, which no node is).
///
/// The wire form drops a zid's high zero bytes: zenoh writes the little-endian
/// bytes of a non-zero `u128` up to its last non-zero byte
/// (`commons/zenoh-codec/src/core/zenohid.rs` @
/// `self.write(&mut *writer, &x.to_le_bytes()[..x.size()])`), so a zid whose
/// last bytes are zero arrives shorter than sixteen bytes, and two spellings of
/// one zid differ only in those zeros. Upstream compares the `u128`s. The rule
/// that two spellings are one zid is [`canonical_zid`]'s; this writes its value
/// in the sixteen-byte form a derived zid has.
///
/// The bytes are padded whole: a spelling's trailing zeros are the padding's own, so the padded
/// form of every spelling of a zid is one, and the zero id is the one whose sixteen bytes read as
/// the number 0. Out of line: every comparison of a claimed zid reads it.
#[inline(never)]
pub fn zid_from_wire(wire_zid: &[u8]) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
    let mut padded = [0u8; CREDENTIAL_ZID_BYTES];
    padded.get_mut(..wire_zid.len())?.copy_from_slice(wire_zid);
    (u128::from_le_bytes(padded) != 0).then_some(padded)
}

/// The zid a key expression spells, in the sixteen-byte form, or `None` for text a conforming
/// implementation would not accept as one: the lowercase hex zenoh prints (a `u128`, big-endian,
/// no leading zero).
///
/// The ONE place the refusals are written (they were measured against the pinned zenohd, see
/// `zid_hex::zenoh_hex_to_zid`, which is this with the trailing zeros trimmed), and in this module
/// because every profile builds it: a node with no allocator reads the peer a lifecycle key
/// names with it.
///
/// * UPPERCASE hex, a LEADING `0` (which is also how the id `0` is refused), an EMPTY string, and
///   anything `u128::from_str_radix` rejects (non-hex, more than 32 digits) are refused.
/// * A leading `+` IS accepted, as upstream accepts it: `from_str_radix` takes it.
///
/// The digits are read by [`lowercase_hex`], not by `from_str_radix`, whose reader of any radix
/// and either case is a body of its own in the image: the same answers (the corpus of
/// `zid_hex`'s tests holds the two to one answer). Out of line: the lifecycle's readers and the
/// advanced subscriber's reading of a publisher's token all call it.
#[inline(never)]
pub fn zid_from_key_text(hex: &str) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
    if hex.starts_with('0') {
        return None;
    }
    // `from_str_radix` takes one `+` before the digits, and needs a digit after it.
    lowercase_hex(hex.strip_prefix('+').unwrap_or(hex)).map(u128::to_le_bytes)
}

/// The number `digits` spell in hexadecimal of `0-9` and `a-f` alone, or `None` for no digit,
/// any other byte (an uppercase digit, a sign) or a digit past the 128 bits, where
/// `from_str_radix`'s checked product refuses it; zeros before the first nonzero digit are no
/// digit past them. The image's one reader of a zid's digits, whichever spelling reads them
/// (`zid_hex::zid_from_wide_text` and [`zid_from_key_text`]). Out of line, for that reason.
#[inline(never)]
pub fn lowercase_hex(digits: &str) -> Option<u128> {
    if digits.is_empty() {
        return None;
    }
    let mut id: u128 = 0;
    for byte in digits.bytes() {
        let digit = match byte {
            b'0'..=b'9' => byte.wrapping_sub(b'0'),
            b'a'..=b'f' => byte.wrapping_sub(b'a').wrapping_add(10),
            _ => return None,
        };
        if id.leading_zeros() < 4 {
            return None;
        }
        id = id.wrapping_shl(4) | u128::from(digit);
    }
    Some(id)
}

/// Whether the zid a peer claimed on the wire is the zid `credential_zid` names,
/// compared as [`zid_from_wire`] reads it. A claim that spells no zid is never
/// bound.
pub fn zid_is_bound(claimed_wire_zid: &[u8], credential_zid: &[u8; CREDENTIAL_ZID_BYTES]) -> bool {
    zid_from_wire(claimed_wire_zid).is_some_and(|claimed| claimed == *credential_zid)
}

/// The common name a certificate's subject carries, read as upstream zenoh reads the name a TLS
/// link reports: the FIRST attribute of type `commonName` (2.5.4.3) of the subject, in the order
/// its distinguished name holds them, and only when that value is a `NumericString`,
/// `PrintableString`, `UTF8String` or `IA5String` of valid UTF-8; any other first value names
/// none, and no later one is looked at (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
/// `.iter_common_name()`, over x509-parser's `AttributeTypeAndValue::as_str`, which reads those
/// four string types alone).
///
/// `cert_der` is the DER of one X.509 certificate, read field by field as RFC 5280, section 4.1
/// lays it out and in the order x509-parser's `X509Certificate::from_der` walks it, which upstream
/// parses the certificate with before it names the link and refuses the link over
/// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
/// `let (_, cert) = X509Certificate::from_der(item.as_ref())?;`): `Certificate`, its
/// `tbsCertificate` (`version` where present, `serialNumber`, `signature`, `issuer`,
/// `validity`, `subject`, `subjectPublicKeyInfo`, the two unique identifiers and the
/// extensions where present, nothing after), `signatureAlgorithm` and `signatureValue`. Bytes
/// that are no such structure are [`UnreadCertificate`]. A date is read by its type, not its
/// digits, and an extension by its envelope, not its value: the channel that hands the
/// certificate over has verified both. No allocation: the name is borrowed from `cert_der`.
pub fn end_common_name(cert_der: &[u8]) -> Result<Option<&str>, UnreadCertificate> {
    read_certificate(cert_der).ok_or(UnreadCertificate)
}

/// A certificate [`end_common_name`] cannot read as RFC 5280 lays one out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnreadCertificate;

/// The common name of a peer's leaf certificate as a link keeps it and its snapshot reports it:
/// in place, at most [`crate::caps::LINK_COMMON_NAME_BYTES`] bytes, whole.
pub type CommonName = crate::bounded::PlacedText<{ crate::caps::LINK_COMMON_NAME_BYTES }>;

/// Why a link refuses its peer's leaf certificate where it reads the common name
/// ([`link_common_name`], [`held_common_name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommonNameRefused {
    /// The bytes are no certificate RFC 5280 lays out ([`UnreadCertificate`]).
    Unread,
    /// The common name is `len` bytes, longer than a link keeps one
    /// ([`crate::caps::LINK_COMMON_NAME_BYTES`]).
    TooLong {
        /// The common name's length in bytes.
        len: usize,
    },
}

impl core::fmt::Display for CommonNameRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unread => f.write_str("the peer's certificate cannot be read"),
            Self::TooLong { len } => write!(
                f,
                "the common name of the peer's certificate is {len} bytes, longer than \
                 LINK_COMMON_NAME_BYTES ({}): raise CONFIG_WZ_LIMIT_LINK_COMMON_NAME_BYTES",
                crate::caps::LINK_COMMON_NAME_BYTES
            ),
        }
    }
}

/// The common name of the leaf certificate `cert_der` as a link keeps it, `None` for one that
/// names none ([`end_common_name`]). A certificate that cannot be read, or whose common name is
/// longer than a link keeps, is refused, and the link with it: a snapshot of a link never meets a
/// name it could not hold whole.
pub fn link_common_name(cert_der: &[u8]) -> Result<Option<CommonName>, CommonNameRefused> {
    match end_common_name(cert_der) {
        Err(UnreadCertificate) => Err(CommonNameRefused::Unread),
        Ok(None) => Ok(None),
        Ok(Some(name)) => held_common_name(name).map(Some),
    }
}

/// `name` held as a link keeps a common name, refused when it is longer than the bound: the one
/// place the bound is applied, for a channel that reads its peer's certificate with a parser of
/// its own as for [`link_common_name`].
pub fn held_common_name(name: &str) -> Result<CommonName, CommonNameRefused> {
    let mut held = CommonName::new();
    match held.push_str(name) {
        Ok(()) => Ok(held),
        Err(_) => Err(CommonNameRefused::TooLong { len: name.len() }),
    }
}

/// [`end_common_name`], `None` for bytes that are no certificate.
fn read_certificate(der: &[u8]) -> Option<Option<&str>> {
    let (certificate, _) = der_take(DER_SEQUENCE, der)?;
    let (tbs, rest) = der_take(DER_SEQUENCE, certificate)?;
    let rest = der_algorithm(rest)?;
    let rest = der_bit_string(rest)?;
    if !rest.is_empty() {
        return None;
    }
    let rest = match der_element(tbs)? {
        (DER_VERSION, version, rest) => {
            let (_, after) = der_take(DER_INTEGER, version)?;
            after.is_empty().then_some(rest)?
        }
        _ => tbs,
    };
    let (_serial, rest) = der_take(DER_INTEGER, rest)?;
    let rest = der_algorithm(rest)?;
    let (issuer, rest) = der_take(DER_SEQUENCE, rest)?;
    read_name(issuer)?;
    let (validity, rest) = der_take(DER_SEQUENCE, rest)?;
    let validity = der_time(validity)?;
    if !der_time(validity)?.is_empty() {
        return None;
    }
    let (subject, rest) = der_take(DER_SEQUENCE, rest)?;
    let common_name = read_name(subject)?;
    let (key, mut rest) = der_take(DER_SEQUENCE, rest)?;
    if !der_bit_string(der_algorithm(key)?)?.is_empty() {
        return None;
    }
    for optional in [DER_ISSUER_UID, DER_SUBJECT_UID] {
        if let Some((_, after)) = der_take(optional, rest) {
            rest = after;
        }
    }
    if let Some((extensions, after)) = der_take(DER_EXTENSIONS, rest) {
        let (mut each, outside) = der_take(DER_SEQUENCE, extensions)?;
        if !outside.is_empty() {
            return None;
        }
        while !each.is_empty() {
            let (extension, after) = der_take(DER_SEQUENCE, each)?;
            each = after;
            let (_, inner) = der_take(DER_OID, extension)?;
            let inner = der_take(DER_BOOLEAN, inner).map_or(inner, |(_, after)| after);
            let (_, inner) = der_take(DER_OCTET_STRING, inner)?;
            if !inner.is_empty() {
                return None;
            }
        }
        rest = after;
    }
    rest.is_empty().then_some(common_name)
}

/// The first `commonName` of the `Name` whose content is `names`, as [`end_common_name`] reads
/// it (`Some(None)` when the name holds none, or one it does not read), every attribute of the
/// name read for its shape; `None` when the content is no `Name`: a relative name of no
/// attribute is none, as x509-parser reads one of one or more.
fn read_name(mut names: &[u8]) -> Option<Option<&str>> {
    let mut first: Option<Option<&str>> = None;
    while !names.is_empty() {
        let (mut set, after) = der_take(DER_SET, names)?;
        names = after;
        if set.is_empty() {
            return None;
        }
        while !set.is_empty() {
            let (pair, after) = der_take(DER_SEQUENCE, set)?;
            set = after;
            let (kind, value) = der_take(DER_OID, pair)?;
            let (tag, text, after) = der_element(value)?;
            if !after.is_empty() {
                return None;
            }
            if kind == OID_COMMON_NAME && first.is_none() {
                first = Some(match tag {
                    DER_NUMERIC_STRING | DER_PRINTABLE_STRING | DER_UTF8_STRING
                    | DER_IA5_STRING => core::str::from_utf8(text).ok(),
                    _ => None,
                });
            }
        }
    }
    Some(first.flatten())
}

/// What follows the `AlgorithmIdentifier` at the start of `der`: a sequence whose first element
/// is the algorithm's object identifier, its parameters whatever they are.
fn der_algorithm(der: &[u8]) -> Option<&[u8]> {
    let (algorithm, rest) = der_take(DER_SEQUENCE, der)?;
    der_take(DER_OID, algorithm)?;
    Some(rest)
}

/// What follows the `BIT STRING` at the start of `der`, one whose first byte counts the unused
/// bits of its last, at most seven.
fn der_bit_string(der: &[u8]) -> Option<&[u8]> {
    let (bits, rest) = der_take(DER_BIT_STRING, der)?;
    (*bits.first()? <= 7).then_some(rest)
}

/// What follows the `Time` at the start of `der`: a `UTCTime` or a `GeneralizedTime`.
fn der_time(der: &[u8]) -> Option<&[u8]> {
    match der_element(der)? {
        (DER_UTC_TIME | DER_GENERALIZED_TIME, _, rest) => Some(rest),
        _ => None,
    }
}

const DER_BOOLEAN: u8 = 0x01;
const DER_INTEGER: u8 = 0x02;
const DER_BIT_STRING: u8 = 0x03;
const DER_OCTET_STRING: u8 = 0x04;
const DER_OID: u8 = 0x06;
const DER_UTF8_STRING: u8 = 0x0c;
const DER_NUMERIC_STRING: u8 = 0x12;
const DER_PRINTABLE_STRING: u8 = 0x13;
const DER_IA5_STRING: u8 = 0x16;
const DER_UTC_TIME: u8 = 0x17;
const DER_GENERALIZED_TIME: u8 = 0x18;
const DER_SEQUENCE: u8 = 0x30;
const DER_SET: u8 = 0x31;
/// `[0] EXPLICIT Version` of a `tbsCertificate`.
const DER_VERSION: u8 = 0xa0;
/// `[1] IMPLICIT UniqueIdentifier`, the issuer's.
const DER_ISSUER_UID: u8 = 0x81;
/// `[2] IMPLICIT UniqueIdentifier`, the subject's.
const DER_SUBJECT_UID: u8 = 0x82;
/// `[3] EXPLICIT Extensions`.
const DER_EXTENSIONS: u8 = 0xa3;
/// The content of the object identifier 2.5.4.3, `id-at-commonName`.
const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];

/// The content of the element at the start of `der` when its tag is `tag`, and what follows it.
fn der_take(tag: u8, der: &[u8]) -> Option<(&[u8], &[u8])> {
    let (found, content, rest) = der_element(der)?;
    (found == tag).then_some((content, rest))
}

/// The first element of `der`: its tag, its content and what follows it. `None` for a tag of
/// more than one byte, an indefinite length, a length of more than four bytes, or a content that
/// runs past `der`.
fn der_element(der: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = der.split_first()?;
    if tag & 0x1f == 0x1f {
        return None;
    }
    let (&first, mut rest) = rest.split_first()?;
    let len = if first & 0x80 == 0 {
        usize::from(first)
    } else {
        let width = usize::from(first & 0x7f);
        if width == 0 || width > 4 {
            return None;
        }
        let (bytes, after) = rest.split_at_checked(width)?;
        rest = after;
        bytes.iter().try_fold(0usize, |len, &byte| {
            len.checked_mul(256)?.checked_add(usize::from(byte))
        })?
    };
    let (content, after) = rest.split_at_checked(len)?;
    Some((tag, content, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One DER element of `tag` around `content`, its length in the short or the long form.
    fn tlv(tag: u8, content: &[u8]) -> alloc::vec::Vec<u8> {
        let mut out = alloc::vec![tag];
        match u8::try_from(content.len()) {
            Ok(len) if len < 0x80 => out.push(len),
            Ok(len) => out.extend_from_slice(&[0x81, len]),
            Err(_) => {
                let len = u16::try_from(content.len()).expect("a test's length");
                out.push(0x82);
                out.extend_from_slice(&len.to_be_bytes());
            }
        }
        out.extend_from_slice(content);
        out
    }

    /// One RDN of a subject: each attribute's OID content, value tag and value.
    type Rdn<'a> = &'a [(&'a [u8], u8, &'a [u8])];

    /// The DER of a name holding `rdns`' attributes, one RDN for each slice.
    fn name(rdns: &[Rdn<'_>]) -> alloc::vec::Vec<u8> {
        let mut names = alloc::vec::Vec::new();
        for rdn in rdns {
            let mut set = alloc::vec::Vec::new();
            for (oid, tag, value) in rdn.iter() {
                let mut pair = tlv(DER_OID, oid);
                pair.extend(tlv(*tag, value));
                set.extend(tlv(DER_SEQUENCE, &pair));
            }
            names.extend(tlv(DER_SET, &set));
        }
        tlv(DER_SEQUENCE, &names)
    }

    /// An `AlgorithmIdentifier` with no parameters.
    fn algorithm() -> alloc::vec::Vec<u8> {
        tlv(DER_SEQUENCE, &tlv(DER_OID, &[0x2a, 0x86, 0x48]))
    }

    /// The parts of a certificate's `tbsCertificate` and the certificate around them, each a
    /// stand-in of the right shape a test changes to make the certificate another.
    struct Parts {
        version: bool,
        issuer: alloc::vec::Vec<u8>,
        validity: alloc::vec::Vec<u8>,
        subject: alloc::vec::Vec<u8>,
        after_key: alloc::vec::Vec<u8>,
        signature: alloc::vec::Vec<u8>,
    }

    impl Parts {
        /// A certificate whose subject holds `subject`'s attributes.
        fn of(subject: &[Rdn<'_>]) -> Self {
            let mut validity = tlv(DER_UTC_TIME, b"010101000000Z");
            validity.extend(tlv(DER_GENERALIZED_TIME, b"40960101000000Z"));
            Self {
                version: true,
                issuer: name(&[&[(ORG, DER_PRINTABLE_STRING, b"authority")]]),
                validity: tlv(DER_SEQUENCE, &validity),
                subject: name(subject),
                after_key: alloc::vec::Vec::new(),
                signature: tlv(DER_BIT_STRING, &[0u8; 9]),
            }
        }

        fn der(&self) -> alloc::vec::Vec<u8> {
            let mut tbs = alloc::vec::Vec::new();
            if self.version {
                tbs.extend(tlv(DER_VERSION, &tlv(DER_INTEGER, &[2])));
            }
            tbs.extend(tlv(DER_INTEGER, &[0x01, 0x23]));
            tbs.extend(algorithm());
            tbs.extend_from_slice(&self.issuer);
            tbs.extend_from_slice(&self.validity);
            tbs.extend_from_slice(&self.subject);
            // A key long enough that the certificate's length takes the long form.
            let mut key = algorithm();
            key.extend(tlv(DER_BIT_STRING, &[0u8; 200]));
            tbs.extend(tlv(DER_SEQUENCE, &key));
            tbs.extend_from_slice(&self.after_key);
            let mut whole = tlv(DER_SEQUENCE, &tbs);
            whole.extend(algorithm());
            whole.extend_from_slice(&self.signature);
            tlv(DER_SEQUENCE, &whole)
        }
    }

    /// The DER of a certificate whose subject holds `subject`'s attributes, with a version when
    /// `versioned`.
    fn certificate(versioned: bool, subject: &[Rdn<'_>]) -> alloc::vec::Vec<u8> {
        Parts {
            version: versioned,
            ..Parts::of(subject)
        }
        .der()
    }

    const ORG: &[u8] = &[0x55, 0x04, 0x0a];

    /// The common name is the subject's first `commonName`, behind attributes of other types and
    /// in a later RDN, in each of the four string types upstream reads, with or without a
    /// version; the issuer's is not the subject's. Turned red by a reader that takes the issuer's
    /// name, the first attribute whatever its type, or the wrong field of the `tbsCertificate`.
    #[test]
    fn the_end_common_name_is_the_subjects_first_common_name() {
        let cert = certificate(
            true,
            &[
                &[(ORG, DER_UTF8_STRING, b"acme")],
                &[(OID_COMMON_NAME, DER_UTF8_STRING, b"router.example")],
            ],
        );
        assert_eq!(end_common_name(&cert), Ok(Some("router.example")));
        for tag in [
            DER_NUMERIC_STRING,
            DER_PRINTABLE_STRING,
            DER_UTF8_STRING,
            DER_IA5_STRING,
        ] {
            let cert = certificate(false, &[&[(OID_COMMON_NAME, tag, b"0123")]]);
            assert_eq!(end_common_name(&cert), Ok(Some("0123")), "tag {tag:#x}");
        }
        let two = certificate(
            true,
            &[&[
                (ORG, DER_PRINTABLE_STRING, b"acme"),
                (OID_COMMON_NAME, DER_PRINTABLE_STRING, b"first"),
                (OID_COMMON_NAME, DER_PRINTABLE_STRING, b"second"),
            ]],
        );
        assert_eq!(end_common_name(&two), Ok(Some("first")));
        let issued = Parts {
            issuer: name(&[&[(OID_COMMON_NAME, DER_UTF8_STRING, b"authority")]]),
            ..Parts::of(&[])
        };
        assert_eq!(
            end_common_name(&issued.der()),
            Ok(None),
            "the issuer's name"
        );
    }

    /// A link keeps a common name of the bound whole and refuses one byte more, with the
    /// certificate it is read from, naming the length; a certificate that cannot be read is
    /// refused as unread, and one that names none is kept as naming none. Turned red by a name
    /// past the bound kept cut short or blank, or by a refusal of a name at the bound.
    #[test]
    fn a_link_refuses_a_common_name_past_the_bound_it_keeps() {
        let bound = crate::caps::LINK_COMMON_NAME_BYTES;
        let at_bound = "n".repeat(bound);
        let kept = held_common_name(&at_bound).expect("a name at the bound");
        assert_eq!(kept.as_str(), at_bound);
        let past = "n".repeat(bound + 1);
        assert_eq!(
            held_common_name(&past),
            Err(CommonNameRefused::TooLong { len: bound + 1 })
        );
        let long = certificate(
            true,
            &[&[(OID_COMMON_NAME, DER_UTF8_STRING, past.as_bytes())]],
        );
        assert_eq!(
            link_common_name(&long),
            Err(CommonNameRefused::TooLong { len: bound + 1 })
        );
        let named = certificate(true, &[&[(OID_COMMON_NAME, DER_UTF8_STRING, b"peer")]]);
        assert_eq!(
            link_common_name(&named).map(|name| name.map(|name| name.as_str().len())),
            Ok(Some(4))
        );
        let unnamed = certificate(true, &[&[(ORG, DER_UTF8_STRING, b"acme")]]);
        assert_eq!(link_common_name(&unnamed), Ok(None));
        assert_eq!(link_common_name(&[]), Err(CommonNameRefused::Unread));
    }

    /// A subject with no `commonName`, and a first common name in a string type upstream does not
    /// read (a `BMPString`, 0x1e) or of bytes that are no UTF-8, name none of a certificate that
    /// reads; a later common name is not looked at once the first is unread. Turned red by a
    /// reader that falls through to a later name, decodes another string type, or refuses a
    /// certificate for a name it does not read.
    #[test]
    fn a_certificate_whose_first_common_name_is_unread_names_none() {
        assert_eq!(
            end_common_name(&certificate(true, &[&[(ORG, DER_UTF8_STRING, b"acme")]])),
            Ok(None)
        );
        assert_eq!(end_common_name(&certificate(true, &[])), Ok(None));
        let bmp = certificate(
            true,
            &[
                &[(OID_COMMON_NAME, 0x1e, &[0x00, 0x61])],
                &[(OID_COMMON_NAME, DER_UTF8_STRING, b"later")],
            ],
        );
        assert_eq!(end_common_name(&bmp), Ok(None));
        let invalid = certificate(
            true,
            &[&[(OID_COMMON_NAME, DER_UTF8_STRING, &[0xff, 0xfe])]],
        );
        assert_eq!(end_common_name(&invalid), Ok(None));
    }

    /// A certificate is read whole, each field of RFC 5280's layout in its place: one cut short,
    /// one whose name has a relative name of no attribute, whose dates are not times, whose
    /// `tbsCertificate` holds an element past its extensions, whose extension has no value, or
    /// whose signature is no bit string, is unread, and so are no bytes and an indefinite length;
    /// the same certificate with its unique identifiers and its extensions in their places reads.
    /// Turned red by a reader that stops at the subject, which is what names a link and not what
    /// upstream's parse refuses a link over.
    #[test]
    fn a_certificate_that_is_no_rfc_5280_certificate_is_unread() {
        let named: &[Rdn<'_>] = &[&[(OID_COMMON_NAME, DER_UTF8_STRING, b"peer")]];
        let mut extended = Parts::of(named);
        extended.after_key = tlv(DER_ISSUER_UID, &[0x00, 0x01]);
        extended
            .after_key
            .extend(tlv(DER_SUBJECT_UID, &[0x00, 0x02]));
        let mut extension = tlv(DER_OID, &[0x55, 0x1d, 0x13]);
        extension.extend(tlv(DER_BOOLEAN, &[0xff]));
        extension.extend(tlv(DER_OCTET_STRING, &[0x30, 0x00]));
        let extensions = tlv(DER_SEQUENCE, &tlv(DER_SEQUENCE, &extension));
        extended.after_key.extend(tlv(DER_EXTENSIONS, &extensions));
        assert_eq!(
            end_common_name(&extended.der()),
            Ok(Some("peer")),
            "CONTROL: every optional field in its place"
        );

        let whole = Parts::of(named).der();
        assert_eq!(end_common_name(&whole), Ok(Some("peer")), "CONTROL: whole");
        let cut = whole.get(..whole.len() - 40).expect("a shorter prefix");
        assert_eq!(end_common_name(cut), Err(UnreadCertificate), "cut short");
        assert_eq!(end_common_name(&[]), Err(UnreadCertificate));
        assert_eq!(
            end_common_name(&[0x30, 0x80, 0x00, 0x00]),
            Err(UnreadCertificate),
            "indefinite length"
        );
        let unread = [
            (
                "a relative name of no attribute",
                Parts {
                    issuer: tlv(DER_SEQUENCE, &tlv(DER_SET, &[])),
                    ..Parts::of(named)
                },
            ),
            (
                "dates that are not times",
                Parts {
                    validity: tlv(DER_SEQUENCE, &[0x04, 0x00, 0x04, 0x00]),
                    ..Parts::of(named)
                },
            ),
            (
                "an element past the extensions",
                Parts {
                    after_key: tlv(DER_INTEGER, &[0x01]),
                    ..Parts::of(named)
                },
            ),
            (
                "an extension with no value",
                Parts {
                    after_key: tlv(
                        DER_EXTENSIONS,
                        &tlv(DER_SEQUENCE, &tlv(DER_SEQUENCE, &tlv(DER_OID, &[0x55]))),
                    ),
                    ..Parts::of(named)
                },
            ),
            (
                "a signature that is no bit string",
                Parts {
                    signature: tlv(DER_OCTET_STRING, &[0u8; 8]),
                    ..Parts::of(named)
                },
            ),
        ];
        for (what, parts) in unread {
            assert_eq!(
                end_common_name(&parts.der()),
                Err(UnreadCertificate),
                "{what}"
            );
        }
    }

    #[test]
    fn a_wire_zid_is_read_back_to_sixteen_bytes_and_one_that_spells_none_is_refused() {
        let mut sixteen = [0u8; CREDENTIAL_ZID_BYTES];
        sixteen[..2].copy_from_slice(&[0x0a, 0x0b]);
        assert_eq!(zid_from_wire(&[0x0a, 0x0b]), Some(sixteen));
        assert_eq!(zid_from_wire(&sixteen), Some(sixteen));
        assert_eq!(zid_from_wire(&[]), None);
        assert_eq!(zid_from_wire(&[0x00, 0x00]), None, "zero is no node's zid");
        assert_eq!(zid_from_wire(&[0x01; CREDENTIAL_ZID_BYTES + 1]), None);
    }

    // The oracle is FIPS 180-2's own SHA-256 vectors, not this module: the
    // digests of "" and "abc" are published, and the derivation must be their
    // first sixteen bytes.
    #[test]
    fn the_derivation_is_the_first_sixteen_bytes_of_sha256() {
        assert_eq!(
            zid_from_spki_der(b""),
            [
                0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
                0xb9, 0x24
            ]
        );
        assert_eq!(
            zid_from_spki_der(b"abc"),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23
            ]
        );
    }

    #[test]
    fn a_full_width_claim_is_bound_only_to_its_own_derivation() {
        let zid = zid_from_spki_der(b"abc");
        assert!(zid_is_bound(&zid, &zid));
        let mut other = zid;
        other[0] ^= 1;
        assert!(!zid_is_bound(&other, &zid));
    }

    // The wire trims high zero bytes, so a derived zid ending in zeros arrives
    // short and must still be bound; a claim that differs only by a missing
    // NON-zero byte must not be.
    #[test]
    fn a_trimmed_claim_is_read_back_to_sixteen_bytes() {
        let mut zid = [0x11u8; CREDENTIAL_ZID_BYTES];
        zid[14] = 0;
        zid[15] = 0;
        assert!(zid_is_bound(&zid[..14], &zid));
        let full = [0x11u8; CREDENTIAL_ZID_BYTES];
        assert!(!zid_is_bound(&full[..14], &full));
    }

    /// The reader of a zid's digits takes `0-9` and `a-f` alone, as many zeros before the first
    /// nonzero digit as are written and no digit past the 128 bits, and refuses no digit at all.
    /// Turned red by a reader that takes an uppercase digit or a sign, wraps past the 128 bits,
    /// or reads an empty text as zero.
    #[test]
    fn the_hex_reader_takes_lowercase_digits_within_128_bits() {
        assert_eq!(lowercase_hex(""), None);
        assert_eq!(lowercase_hex("0"), Some(0));
        assert_eq!(lowercase_hex("09af"), Some(0x09af));
        assert_eq!(lowercase_hex(&"f".repeat(32)), Some(u128::MAX));
        let zeros_first = alloc::format!("{}1", "0".repeat(40));
        assert_eq!(lowercase_hex(&zeros_first), Some(1));
        let past = alloc::format!("1{}", "0".repeat(32));
        assert_eq!(lowercase_hex(&past), None);
        for refused in ["A", "0F", "+1", "-1", " 1", "g", "1 "] {
            assert_eq!(lowercase_hex(refused), None, "{refused:?}");
        }
    }

    /// The key text's reader answers as `from_str_radix` answers behind zenoh's refusals of an
    /// empty text, a leading `0` and an uppercase letter, on every edge of its grammar: a `+`,
    /// zeros after it, the widest id and one digit past it. Turned red by a reader that takes an
    /// uppercase digit, a second `+`, or a digit past the 128 bits, or refuses zeros after a `+`.
    #[test]
    fn the_key_texts_reader_answers_as_from_str_radix_behind_zenohs_refusals() {
        let oracle = |hex: &str| -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
            if hex.is_empty()
                || hex.starts_with('0')
                || hex.contains(|c: char| c.is_ascii_uppercase())
            {
                return None;
            }
            u128::from_str_radix(hex, 16).ok().map(u128::to_le_bytes)
        };
        let widest = "f".repeat(32);
        let past = alloc::format!("1{}", "0".repeat(32));
        let zeros_after_plus = alloc::format!("+{}1", "0".repeat(40));
        let past_after_plus = alloc::format!("+{widest}0");
        let texts = [
            "", "0", "01", "1", "1f", "abc", "c3d4", "ABC", "aBc", "+", "++1", "+1", "+0", "+0abc",
            "-1", " 1", "1 ", "g", "\u{e9}", "+F", "1+", "0x1f",
        ];
        for hex in texts
            .iter()
            .copied()
            .chain([widest.as_str(), past.as_str(), zeros_after_plus.as_str()])
            .chain([past_after_plus.as_str()])
        {
            assert_eq!(zid_from_key_text(hex), oracle(hex), "{hex:?}");
        }
        assert_eq!(
            zid_from_key_text(&widest),
            Some([0xff; CREDENTIAL_ZID_BYTES])
        );
        assert_eq!(zid_from_key_text(&past), None);
        assert_eq!(zid_from_key_text("+0"), Some([0; CREDENTIAL_ZID_BYTES]));
    }

    #[test]
    fn an_empty_or_oversized_claim_is_never_bound() {
        let zid = zid_from_spki_der(b"abc");
        assert!(!zid_is_bound(&[], &zid));
        let mut long = [0u8; CREDENTIAL_ZID_BYTES + 1];
        long[..CREDENTIAL_ZID_BYTES].copy_from_slice(&zid);
        assert!(!zid_is_bound(&long, &zid));
    }
}
