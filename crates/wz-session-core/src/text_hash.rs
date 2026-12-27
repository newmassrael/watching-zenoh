// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The hash a text is placed by: 64-bit FNV-1a finished by MurmurHash3's 64-bit mix, for the table of
//! key ids of a build ([`crate::static_key_ids`]) and for a key arena's far blocks.

/// The offset basis of 64-bit FNV-1a.
pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// The prime of 64-bit FNV-1a.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One step of 64-bit FNV-1a.
pub(crate) const fn fnv_byte(fnv: u64, byte: u8) -> u64 {
    (fnv ^ byte as u64).wrapping_mul(FNV_PRIME)
}

/// The hash of `bytes`: FNV-1a from an offset `seed` moves, finished by [`mix`].
pub(crate) fn hash(seed: u64, bytes: &[u8]) -> u64 {
    mix(bytes
        .iter()
        .fold(FNV_OFFSET ^ seed, |fnv, byte| fnv_byte(fnv, *byte)))
}

/// MurmurHash3's 64-bit finaliser (`fmix64`).
pub(crate) const fn mix(mut word: u64) -> u64 {
    word ^= word.wrapping_shr(33);
    word = word.wrapping_mul(0xff51_afd7_ed55_8ccd);
    word ^= word.wrapping_shr(33);
    word = word.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    word ^ word.wrapping_shr(33)
}
