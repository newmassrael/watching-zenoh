// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! QUIC's packet protection over the PSA Crypto of the library this crate links: [`PsaQuic`]
//! fills [`wz_quic::crypto::Crypto`], so a QUIC connection of fixed memory
//! (`docs/design/slot-quic.md`) links no cipher beside its TLS library's.
//!
//! HKDF with SHA-256 is PSA's key derivation over the secret's bytes, as the library's own TLS 1.3
//! key schedule runs it; a packet key (AES-128-GCM) and a header key (AES-128, one block in ECB
//! mode for a mask) are imported into the PSA key store once and held there until dropped, one
//! slot each. The C side is `csrc/wz_tls.c` under `WZ_TLS_QUIC`, which the `quic` feature
//! defines for the build `vendored` makes; an image that builds Mbed TLS itself defines it and
//! states `PSA_WANT_ALG_ECB_NO_PADDING` in its own configuration.
//!
//! Every call needs the library started ([`crate::channel::start`]); before it every call is
//! [`Refused`].

use core::ffi::c_int;

use wz_quic::crypto::{
    Crypto, Refused, Secret, Tag, IV_LEN, KEY_LEN, MASK_LEN, SAMPLE_LEN, SECRET_LEN,
};

mod raw {
    use core::ffi::c_int;

    extern "C" {
        pub fn wz_tls_quic_extract(
            salt: *const u8,
            salt_len: usize,
            input: *const u8,
            input_len: usize,
            secret: *mut u8,
        ) -> c_int;
        pub fn wz_tls_quic_expand(
            secret: *const u8,
            info: *const u8,
            info_len: usize,
            out: *mut u8,
            out_len: usize,
        ) -> c_int;
        pub fn wz_tls_quic_packet_key(key: *const u8, id: *mut u32) -> c_int;
        pub fn wz_tls_quic_header_key(key: *const u8, id: *mut u32) -> c_int;
        pub fn wz_tls_quic_key_destroy(id: u32);
        pub fn wz_tls_quic_seal(
            id: u32,
            nonce: *const u8,
            header: *const u8,
            header_len: usize,
            payload: *mut u8,
            payload_len: usize,
        ) -> c_int;
        pub fn wz_tls_quic_open(
            id: u32,
            nonce: *const u8,
            header: *const u8,
            header_len: usize,
            payload: *mut u8,
            payload_len: usize,
        ) -> c_int;
        pub fn wz_tls_quic_header_mask(id: u32, sample: *const u8, mask: *mut u8) -> c_int;
    }
}

/// QUIC's packet protection by the library's PSA Crypto: [`Crypto`] for `wz_quic`.
#[derive(Debug, Clone, Copy, Default)]
pub struct PsaQuic;

/// A key of the PSA key store, given back to it when dropped.
#[derive(Debug)]
struct Key {
    id: u32,
}

impl Drop for Key {
    fn drop(&mut self) {
        let id = self.id;
        // SAFETY: `id` names a key this value alone holds, and nothing names it after this call.
        crate::lock::locked(|| unsafe { raw::wz_tls_quic_key_destroy(id) });
    }
}

/// An AES-128-GCM key in the PSA key store, which seals and opens.
#[derive(Debug)]
pub struct PacketKey(Key);

/// An AES-128 key in the PSA key store, which makes header masks.
#[derive(Debug)]
pub struct HeaderKey(Key);

/// The C side's 0 as `Ok`, and every other answer as the library's refusal.
fn answered(rc: c_int) -> Result<(), Refused> {
    if rc == 0 {
        Ok(())
    } else {
        Err(Refused)
    }
}

/// Imports `key` by `import` and holds the id it was imported under.
fn imported(
    key: &[u8; KEY_LEN],
    import: unsafe extern "C" fn(*const u8, *mut u32) -> c_int,
) -> Result<Key, Refused> {
    let mut id = 0u32;
    let out: *mut u32 = &mut id;
    // SAFETY: `key` is the `KEY_LEN` bytes the C side reads and `out` one writable id; nothing
    // is kept past the call.
    answered(crate::lock::locked(|| unsafe { import(key.as_ptr(), out) }))?;
    Ok(Key { id })
}

impl Crypto for PsaQuic {
    type PacketKey = PacketKey;
    type HeaderKey = HeaderKey;

    fn extract(&self, salt: &[u8], input: &[u8]) -> Result<Secret, Refused> {
        let mut secret = [0u8; SECRET_LEN];
        let out = secret.as_mut_ptr();
        // SAFETY: each input is read for its length and `out` is the `SECRET_LEN` bytes the C side
        // writes; nothing is kept past the call.
        answered(crate::lock::locked(|| unsafe {
            raw::wz_tls_quic_extract(salt.as_ptr(), salt.len(), input.as_ptr(), input.len(), out)
        }))?;
        Ok(secret)
    }

    fn expand(&self, secret: &Secret, info: &[u8], out: &mut [u8]) -> Result<(), Refused> {
        let (into, len) = (out.as_mut_ptr(), out.len());
        // SAFETY: `secret` is the `SECRET_LEN` bytes the C side reads, `info` is read for its
        // length and `into` written for `len`; nothing is kept past the call.
        answered(crate::lock::locked(|| unsafe {
            raw::wz_tls_quic_expand(secret.as_ptr(), info.as_ptr(), info.len(), into, len)
        }))
    }

    fn packet_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::PacketKey, Refused> {
        imported(key, raw::wz_tls_quic_packet_key).map(PacketKey)
    }

    fn header_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::HeaderKey, Refused> {
        imported(key, raw::wz_tls_quic_header_key).map(HeaderKey)
    }

    fn seal(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<(), Refused> {
        let (into, len) = (payload.as_mut_ptr(), payload.len());
        // SAFETY: a key the borrow holds, the nonce `IV_LEN` bytes, the header read for its length
        // and the payload read and written for its own; the C side refuses a payload shorter than
        // its tag. Nothing is kept past the call.
        answered(crate::lock::locked(|| unsafe {
            raw::wz_tls_quic_seal(
                key.0.id,
                nonce.as_ptr(),
                header.as_ptr(),
                header.len(),
                into,
                len,
            )
        }))
    }

    fn open(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<Tag, Refused> {
        let (into, len) = (payload.as_mut_ptr(), payload.len());
        // SAFETY: as for `seal`.
        let rc = crate::lock::locked(|| unsafe {
            raw::wz_tls_quic_open(
                key.0.id,
                nonce.as_ptr(),
                header.as_ptr(),
                header.len(),
                into,
                len,
            )
        });
        match rc {
            1 => Ok(Tag::Verified),
            0 => Ok(Tag::Forged),
            _ => Err(Refused),
        }
    }

    fn header_mask(
        &self,
        key: &Self::HeaderKey,
        sample: &[u8; SAMPLE_LEN],
    ) -> Result<[u8; MASK_LEN], Refused> {
        let mut mask = [0u8; MASK_LEN];
        let out = mask.as_mut_ptr();
        // SAFETY: a key the borrow holds, the sample `SAMPLE_LEN` bytes and `out` the `MASK_LEN`
        // bytes the C side writes; nothing is kept past the call.
        answered(crate::lock::locked(|| unsafe {
            raw::wz_tls_quic_header_mask(key.0.id, sample.as_ptr(), out)
        }))?;
        Ok(mask)
    }
}
