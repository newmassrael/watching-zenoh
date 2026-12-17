// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! SHA-256 by the compression the channel's library already links: an image whose secure channel
//! is Mbed TLS builds the core's MACs on it (`wz_session_core::signing_key::Sha256Two`), so it
//! carries one SHA-256.

use core::ffi::c_int;

// The one call of the C side made outside the lock of `crate::ffi`: it reads and writes only its
// arguments and the stack, and allocates nothing, so no other call can overlap with anything of
// it, and a cookie the core's handshake hashes is not held behind another link's handshake.
extern "C" {
    /// SHA-256 over `head` then `tail` into the 32 bytes at `out`: 0, or the library's
    /// negative error (`csrc/wz_tls.h`).
    fn wz_tls_sha256_two(
        head: *const u8,
        head_len: usize,
        tail: *const u8,
        tail_len: usize,
        out: *mut u8,
    ) -> c_int;
}

/// SHA-256 over `head` then `tail` by Mbed TLS's built-in compression.
///
/// The compression refuses only a SHA-224 its build leaves out, which this never asks for; were
/// it to refuse, the digest is all zeros, which no MAC a peer made matches.
pub fn sha256_two(head: &[u8], tail: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    // SAFETY: `head` and `tail` are read for their own lengths, and `out` is the 32 bytes the
    // call writes; the call keeps none of them.
    let rc = unsafe {
        wz_tls_sha256_two(
            head.as_ptr(),
            head.len(),
            tail.as_ptr(),
            tail.len(),
            out.as_mut_ptr(),
        )
    };
    if rc != 0 {
        out = [0u8; 32];
    }
    out
}
