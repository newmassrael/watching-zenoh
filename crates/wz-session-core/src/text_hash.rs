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

/// [`hash`] in a body of its own, for a caller off the way of a value: the unrolled loop is in the image
/// once for all of them.
#[cold]
#[inline(never)]
pub(crate) fn hash_apart(seed: u64, bytes: &[u8]) -> u64 {
    hash(seed, bytes)
}

/// What a list of numbered keys adds up to in the digest a node announces of it.
///
/// Each entry is hashed apart, its id with its key, and the words are summed: a hash of the set of
/// entries and not of the order they are held in. The count is mixed in last. It tells apart lists
/// that differ; it is no defence against a list made to collide with another, which a deployment's
/// own lists are not.
#[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
#[derive(Clone, Copy)]
pub(crate) struct KeyListDigest {
    sum: u64,
    count: u64,
}

#[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
impl KeyListDigest {
    /// The list of no entry.
    pub(crate) const EMPTY: Self = Self { sum: 0, count: 0 };

    /// The list with `key` numbered `id` too: 64-bit FNV-1a of the id, little-endian, then of the
    /// key's bytes, finished by [`mix`]. The id is two bytes always, so no two entries hash the
    /// same bytes.
    pub(crate) const fn and(self, id: crate::wire_id::ExprId, key: &str) -> Self {
        let [low, high] = id.to_le_bytes();
        let mut fnv = fnv_byte(fnv_byte(FNV_OFFSET, low), high);
        let mut rest = key.as_bytes();
        while let [byte, tail @ ..] = rest {
            fnv = fnv_byte(fnv, *byte);
            rest = tail;
        }
        Self {
            sum: self.sum.wrapping_add(mix(fnv)),
            count: self.count.wrapping_add(1),
        }
    }

    /// What a node announces of the list, `None` for the list of no entry, which none announces.
    pub(crate) const fn announced(self) -> Option<u64> {
        if self.count == 0 {
            return None;
        }
        Some(mix(self.sum ^ self.count))
    }
}

/// MurmurHash3's 64-bit finaliser (`fmix64`).
pub(crate) const fn mix(mut word: u64) -> u64 {
    word ^= word.wrapping_shr(33);
    word = word.wrapping_mul(0xff51_afd7_ed55_8ccd);
    word ^= word.wrapping_shr(33);
    word = word.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    word ^ word.wrapping_shr(33)
}
