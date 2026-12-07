// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What of TLS 1.3 (RFC 8446) a QUIC connection carries, written over the library's primitives.
//!
//! The record layer is not here: QUIC carries the handshake's messages in its own frames and
//! takes each level's secrets from the key schedule (RFC 9001, 4).

use crate::crypto::{Crypto, Refused, Secret};

/// What every label is written behind (RFC 8446, 7.1).
const PREFIX: &[u8] = b"tls13 ";
/// The longest label written here.
const LABEL_MAX: usize = 12;
/// The `HkdfLabel` of the longest label with no context: a length of two bytes, the label behind
/// its length, and the length of the empty context.
const INFO_MAX: usize = 2 + 1 + PREFIX.len() + LABEL_MAX + 1;

/// A label of HKDF-Expand-Label, no longer than this module's info holds: a longer one does not
/// build.
pub(crate) struct Label(&'static [u8]);

impl Label {
    pub(crate) const fn new(text: &'static [u8]) -> Self {
        assert!(text.len() <= LABEL_MAX);
        Self(text)
    }
}

/// The `HkdfLabel` structure for `out_len` bytes under `label` and an empty context.
struct Info {
    bytes: [u8; INFO_MAX],
    len: usize,
}

impl Info {
    fn new(out_len: u16, label: &Label) -> Self {
        let mut bytes = [0u8; INFO_MAX];
        let text = PREFIX.len() + label.0.len();
        bytes[..2].copy_from_slice(&out_len.to_be_bytes());
        // `text` is at most 18: `Label::new` bounds it.
        bytes[2] = text as u8;
        bytes[3..3 + PREFIX.len()].copy_from_slice(PREFIX);
        bytes[3 + PREFIX.len()..3 + text].copy_from_slice(label.0);
        // The context's length, zero, is the byte after the label.
        Self {
            bytes,
            len: 3 + text + 1,
        }
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// HKDF-Expand-Label with an empty context (RFC 8446, 7.1): `N` bytes of `secret` under `label`.
pub(crate) fn expand_label<C: Crypto, const N: usize>(
    crypto: &C,
    secret: &Secret,
    label: &Label,
) -> Result<[u8; N], Refused> {
    const { assert!(N <= u16::MAX as usize) };
    let mut out = [0u8; N];
    crypto.expand(secret, Info::new(N as u16, label).bytes(), &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{Info, Label};

    /// The infos RFC 9001 appendix A.1 lists for its five labels, and the one of the key update,
    /// which it does not list, by the same rule.
    #[test]
    fn an_info_is_the_bytes_the_rfc_lists_for_its_label() {
        let cases: [(u16, &'static [u8], &[u8]); 6] = [
            (32, b"client in", b"\x00\x20\x0ftls13 client in\x00"),
            (32, b"server in", b"\x00\x20\x0ftls13 server in\x00"),
            (16, b"quic key", b"\x00\x10\x0etls13 quic key\x00"),
            (12, b"quic iv", b"\x00\x0c\x0dtls13 quic iv\x00"),
            (16, b"quic hp", b"\x00\x10\x0dtls13 quic hp\x00"),
            (32, b"quic ku", b"\x00\x20\x0dtls13 quic ku\x00"),
        ];
        for (out_len, label, info) in cases {
            assert_eq!(Info::new(out_len, &Label::new(label)).bytes(), info);
        }
    }

    /// The longest label there is room for fills the info to its last byte.
    #[test]
    fn the_longest_label_fills_the_info() {
        let info = Info::new(32, &Label::new(b"c hs traffic"));
        assert_eq!(info.bytes(), b"\x00\x20\x12tls13 c hs traffic\x00");
        assert_eq!(info.bytes().len(), super::INFO_MAX);
    }
}
