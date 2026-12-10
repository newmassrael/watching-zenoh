// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cryptography a connection asks of the image's crypto library.
//!
//! One suite is carried, TLS_AES_128_GCM_SHA256: every TLS 1.3 end has it (RFC 8446, 9.1), and
//! an Initial packet uses it whatever is agreed later (RFC 9001, 5.2). The sizes below are that
//! suite's.
//!
//! A key is held by the library, not by this crate: [`Crypto::packet_key`] and
//! [`Crypto::header_key`] hand the key's bytes over once and return what the library names the
//! key by, and the key is the library's again when that value is dropped. On a library with a key
//! store that is one slot of the store for each key held.

/// The bytes of a secret and of a hash: SHA-256's.
pub const SECRET_LEN: usize = 32;
/// The bytes of a packet key and of a header key: AES-128's.
pub const KEY_LEN: usize = 16;
/// The bytes of a packet key's IV, and of the nonce made of it.
pub const IV_LEN: usize = 12;
/// The bytes of the tag behind a sealed payload.
pub const TAG_LEN: usize = 16;
/// The bytes of ciphertext a header mask is made of.
pub const SAMPLE_LEN: usize = 16;
/// The bytes of a header mask: one for the first byte and one for each byte of the longest packet
/// number.
pub const MASK_LEN: usize = 5;

/// A secret of the key schedule.
pub type Secret = [u8; SECRET_LEN];

/// The library did not do what it was asked: no room for a key, no memory in its arena, a call it
/// does not carry. It says nothing of the bytes it was handed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// What the tag behind a payload said of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Tag {
    /// The payload and its header are what the key's holder sealed; the payload is plaintext now.
    Verified,
    /// They are not; the payload's bytes are not to be read.
    Forged,
}

/// The primitives of one crypto library.
pub trait Crypto {
    /// An AES-128-GCM key the library holds, given back when dropped.
    type PacketKey;
    /// An AES-128 key the library holds for header masks, given back when dropped.
    type HeaderKey;

    /// HKDF-Extract with SHA-256 (RFC 5869, 2.2).
    fn extract(&self, salt: &[u8], input: &[u8]) -> Result<Secret, Refused>;

    /// HKDF-Expand with SHA-256 (RFC 5869, 2.3): fills `out`, which is no longer than 255 hashes.
    fn expand(&self, secret: &Secret, info: &[u8], out: &mut [u8]) -> Result<(), Refused>;

    /// Hands the library a packet key.
    fn packet_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::PacketKey, Refused>;

    /// Hands the library a header key.
    fn header_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::HeaderKey, Refused>;

    /// Seals in place. `payload` is the plaintext with [`TAG_LEN`] bytes behind it, and holds the
    /// ciphertext and its tag afterwards; `header` is authenticated with it.
    fn seal(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<(), Refused>;

    /// Opens in place. `payload` is the ciphertext with its tag, [`TAG_LEN`] bytes or more, and
    /// holds the plaintext in all but its last [`TAG_LEN`] bytes when the tag is
    /// [`Tag::Verified`].
    fn open(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<Tag, Refused>;

    /// The mask of a header whose packet holds `sample`: the first bytes of the sample encrypted
    /// as one AES block (RFC 9001, 5.4.3).
    fn header_mask(
        &self,
        key: &Self::HeaderKey,
        sample: &[u8; SAMPLE_LEN],
    ) -> Result<[u8; MASK_LEN], Refused>;
}
