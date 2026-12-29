// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why the library refused a certificate or a peer, in the words of a log. A dial tells its caller
//! one refusal whatever the cause ([`LinkOpenError::Refused`]), and the library's own code names
//! no algorithm: a certificate of an algorithm the build is made without is told apart here from
//! one whose signature is wrong, and the algorithm named.
//!
//! [`LinkOpenError::Refused`]: wz_session_core::transport_refusal::LinkOpenError::Refused

use core::ffi::CStr;
use core::fmt;

use crate::channel::TlsError;
use crate::ffi;

/// A certificate of an algorithm this build does not read: which of those presented, and the
/// algorithm. It reads as what follows the name of whoever's certificates they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unread(ffi::Unread);

impl Unread {
    /// The first certificate of `pem` that is one, for a chain or roots the library refused.
    pub fn of_pem(pem: &CStr) -> Option<Self> {
        let pem = pem.to_bytes_with_nul();
        let mut unread = ffi::Unread::default();
        // SAFETY: a NUL-terminated buffer read for its length, and a place for the answer.
        unsafe { ffi::wz_tls_pem_unread(pem.as_ptr(), pem.len(), &mut unread) };
        Self::found(unread)
    }

    fn found(unread: ffi::Unread) -> Option<Self> {
        (unread.certificate != 0).then_some(Self(unread))
    }
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(unread) = self;
        let verb = match unread.of_key {
            0 => "is signed with",
            _ => "holds a key of",
        };
        let oid = unread.oid.get(..unread.oid_len).unwrap_or(&[]);
        write!(f, "certificate {} {verb} ", unread.certificate)?;
        write!(f, "{}, which this build does not read", Oid(oid))
    }
}

/// An object identifier's DER, read as its numbers, beside the name of an algorithm an
/// authority still issues certificates of and the host's library is made without.
struct Oid<'a>(&'a [u8]);

impl Oid<'_> {
    fn name(&self) -> Option<&'static str> {
        Some(match self.0 {
            [0x2b, 0x65, 0x70] => "Ed25519",
            [0x2b, 0x81, 0x04, 0x00, 0x23] => "P-521",
            [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x01] => "ECDSA with SHA-1",
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x05] => "RSA with SHA-1",
            _ => return None,
        })
    }
}

impl fmt::Display for Oid<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("an unnamed algorithm");
        }
        if let Some(name) = self.name() {
            write!(f, "{name} (")?;
        }
        let mut arc = 0u32;
        let mut first = true;
        for byte in self.0 {
            arc = arc << 7 | u32::from(byte & 0x7f);
            if byte & 0x80 != 0 {
                continue;
            }
            // The first number holds the first two arcs (X.690 section 8.19.4).
            if first {
                let root = (arc / 40).min(2);
                write!(f, "{root}.{}", arc - 40 * root)?;
            } else {
                write!(f, ".{arc}")?;
            }
            first = false;
            arc = 0;
        }
        if self.name().is_some() {
            f.write_str(")")?;
        }
        Ok(())
    }
}

/// Why a handshake ended with one end refusing the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A certificate of the peer's is of an algorithm this build does not read.
    Unread(Unread),
    /// The peer's chain did not verify, for these reasons (`MBEDTLS_X509_BADCERT_*`).
    Chain(u32),
    /// The peer's signature over the handshake is not its certificate's key's.
    Proof,
    /// The peer refused this end, by this alert (RFC 8446 section 6.2).
    Alert(u8),
}

impl Refusal {
    /// The refusal the handshake of the session `raw` ended with where it failed with `error`;
    /// `None` for a failure of another kind: the stream's end, or memory.
    ///
    /// # Safety
    /// `raw` is a live session.
    pub(crate) unsafe fn of(raw: *const ffi::Session, error: TlsError) -> Option<Self> {
        let TlsError::Code(code) = error else {
            return None;
        };
        let mut seen = ffi::Refused::default();
        // SAFETY: a live session, and a place for the answer.
        unsafe { ffi::wz_tls_session_refused(raw, &mut seen) };
        let unread = Unread::found(seen.unread).map(Self::Unread);
        match code {
            ffi::SSL_FATAL_ALERT_MESSAGE => u8::try_from(seen.alert).ok().map(Self::Alert),
            ffi::X509_CERT_VERIFY_FAILED if seen.verdict & UNREAD_TELLS != 0 => {
                unread.or(Some(Self::Chain(seen.verdict)))
            }
            ffi::X509_CERT_VERIFY_FAILED | ffi::SSL_BAD_CERTIFICATE => {
                Some(Self::Chain(seen.verdict))
            }
            ffi::SSL_HANDSHAKE_FAILURE if seen.message == ffi::HS_CERTIFICATE_VERIFY => {
                Some(Self::Proof)
            }
            _ => unread,
        }
    }
}

/// `MBEDTLS_X509_BADCERT_NOT_TRUSTED`.
const NOT_TRUSTED: u32 = 0x08;
/// `MBEDTLS_X509_BADCERT_BAD_PK`.
const BAD_PK: u32 = 0x8000;
/// The verdicts a certificate the library dropped unread leaves the chain with.
const UNREAD_TELLS: u32 = NOT_TRUSTED | BAD_PK;

/// What each verdict is told as (`mbedtls/x509.h` @ `#define MBEDTLS_X509_BADCERT_EXPIRED`).
const VERDICTS: [(u32, &str); 7] = [
    (
        NOT_TRUSTED,
        "no root this end trusts signed it, or a signature of its chain is wrong",
    ),
    (0x01, "it has expired"),
    (0x0200, "it is not valid yet"),
    (0x04, "it is not the name's that was dialled"),
    (0x0800 | 0x1000 | 0x2000, "it is not for this use"),
    (0x01_0000, "its key is too weak"),
    (0x4000 | BAD_PK, "its algorithm is not taken"),
];

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unread(unread) => write!(f, "the peer's {unread}"),
            Self::Chain(verdict) => {
                f.write_str("the peer's certificate is refused")?;
                let mut before = ": ";
                for (_, why) in VERDICTS.iter().filter(|(flags, _)| verdict & flags != 0) {
                    write!(f, "{before}{why}")?;
                    before = "; ";
                }
                Ok(())
            }
            Self::Proof => f.write_str("the peer's signature is not its certificate's key's"),
            Self::Alert(alert) => write!(f, "the peer refused this end with alert {alert}"),
        }
    }
}
