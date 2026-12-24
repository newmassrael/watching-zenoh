// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The hashers of the router's tables, named by who chooses the keys they hash.
//!
//! A key a remote chooses (a key expression, a declaration or interest id a remote numbered, a
//! peer's zid) is hashed by SipHash-1-3 under keys the engine draws when it builds the router
//! ([`RemoteKeyHasher`]). Hashed by anything a remote can compute, it could choose keys that share
//! a whole hash and turn every lookup of a table into a scan of one bucket. The keys are a value of
//! the router, handed to each table it builds and copied into each map a table makes, so two
//! routers in one process, and two tests, never hash alike, and nothing global is set in an order.
//!
//! A key this node assigns itself (a face's number, a query or interest id it minted, an address)
//! is hashed by a fixed hasher ([`LocalKeyHasher`]), which needs no keys and walks a table the same
//! way every run.

use core::fmt;
use core::hash::BuildHasher;

use siphasher::sip::SipHasher13;

/// The keys of the SipHash-1-3 a router hashes the keys a remote chooses with: std's hash of a
/// `HashMap`, without `std`, keyed by the router and not by the process.
#[derive(Clone, Copy)]
pub struct SipKeys {
    k0: u64,
    k1: u64,
}

impl SipKeys {
    /// The hasher under `k0` and `k1`, which the engine draws from its source of randomness when it
    /// builds the router.
    pub const fn new(k0: u64, k1: u64) -> Self {
        Self { k0, k1 }
    }

    /// The hasher under two words of `entropy`, the session's one source, which an engine that
    /// hands its router its keys draws them of: a source that gives nothing makes no keys.
    pub fn draw<E: wz_session_core::entropy::EntropySource + ?Sized>(
        entropy: &mut E,
    ) -> Result<Self, wz_session_core::entropy::EntropyUnavailable> {
        Ok(Self::new(entropy.try_next_u64()?, entropy.try_next_u64()?))
    }

    /// The hash of a whole text: what a hasher built here answers once the text was written to it,
    /// in however many parts, with no state kept for a part to come.
    #[inline]
    pub fn hash_text(&self, text: &str) -> u64 {
        self.build_hasher().hash(text.as_bytes())
    }
}

impl BuildHasher for SipKeys {
    type Hasher = SipHasher13;

    fn build_hasher(&self) -> SipHasher13 {
        SipHasher13::new_with_keys(self.k0, self.k1)
    }
}

/// The keys are what a remote must not learn, so a log line or a panic message never prints them.
impl fmt::Debug for SipKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SipKeys(..)")
    }
}

/// The hasher of a table whose keys a remote chooses: keyed by the router.
pub type RemoteKeyHasher = SipKeys;

/// The hasher of a table whose keys this node assigns: fixed, with no keys to hand it.
pub type LocalKeyHasher = foldhash::fast::FixedState;

/// A hash map whose keys a remote chooses.
pub type RemoteKeyMap<K, V> = hashbrown::HashMap<K, V, RemoteKeyHasher>;

/// A hash set whose members a remote chooses.
pub type RemoteKeySet<T> = hashbrown::HashSet<T, RemoteKeyHasher>;

/// A hash map whose keys this node assigns.
pub type LocalKeyMap<K, V> = hashbrown::HashMap<K, V, LocalKeyHasher>;

/// A hash set whose members this node assigns.
pub type LocalKeySet<T> = hashbrown::HashSet<T, LocalKeyHasher>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::Hasher;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

    /// The keys an engine hands its router are two words of its source, the first `k0` and the
    /// second `k1`, and a source that gives nothing makes none. Turned red by keys drawn of
    /// anything but the source handed (the OS), or a draw that swaps or repeats a word.
    #[test]
    fn the_keys_are_two_words_of_the_source_handed() {
        struct Words(u64);
        impl EntropySource for Words {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                for chunk in buf.chunks_mut(8) {
                    self.0 += 1;
                    chunk.copy_from_slice(&self.0.to_le_bytes()[..chunk.len()]);
                }
                Ok(())
            }
        }
        let mut source = Words(0);
        let drawn = SipKeys::draw(&mut source).expect("the source gives");
        assert_eq!(source.0, 2, "two words");
        let mut ours = drawn.build_hasher();
        ours.write(b"demo/key");
        let mut theirs = SipKeys::new(1, 2).build_hasher();
        theirs.write(b"demo/key");
        assert_eq!(ours.finish(), theirs.finish());

        struct Dry;
        impl EntropySource for Dry {
            fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                Err(EntropyUnavailable)
            }
        }
        assert!(SipKeys::draw(&mut Dry).is_err());
    }

    /// The hash is std's: under zero keys it is std's `DefaultHasher`, the SipHash-1-3 every
    /// `HashMap` of the router hashed with before the tables left `std`.
    #[test]
    fn the_remote_key_hasher_is_sip_hash_1_3() {
        let mut std_hasher = std::collections::hash_map::DefaultHasher::new();
        std_hasher.write(b"demo/**");
        let mut ours = SipKeys::new(0, 0).build_hasher();
        ours.write(b"demo/**");
        assert_eq!(ours.finish(), std_hasher.finish());
    }

    /// A text hashes alike whole and in parts, wherever it is cut and however its length lies
    /// against the hash's words: a node is entered under the hash of its chunks and looked for
    /// under that of its key. Turned red by a whole hash of other rounds, keys or length.
    #[test]
    fn a_text_hashes_whole_as_it_does_in_parts() {
        let keys = SipKeys::new(0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210);
        let text = "demo/a-chunk/of/more/than/two/words";
        for end in 0..=text.len() {
            let whole = keys.hash_text(&text[..end]);
            for cut in 0..=end {
                let mut parts = keys.build_hasher();
                parts.write(&text.as_bytes()[..cut]);
                parts.write(&text.as_bytes()[cut..end]);
                assert_eq!(whole, parts.finish(), "{end} bytes cut at {cut}");
            }
        }
    }

    /// Two routers' keys hash one key apart, and one router's keys hash it alike every time: a
    /// remote that learns how one router hashes learns nothing of another.
    #[test]
    fn a_key_hashes_by_the_router_that_holds_it() {
        let one = SipKeys::new(0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210);
        let other = SipKeys::new(0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3211);
        assert_eq!(one.hash_one("demo/a"), one.hash_one("demo/a"));
        assert_ne!(one.hash_one("demo/a"), other.hash_one("demo/a"));
    }

    /// The keys are never printed.
    #[test]
    fn the_keys_are_not_in_the_debug_form() {
        let printed = format!("{:?}", SipKeys::new(0xdead_beef, 0xfeed_face));
        assert_eq!(printed, "SipKeys(..)");
    }

    /// A local table hashes alike in every run: the fixed hasher takes no keys.
    #[test]
    fn the_local_key_hasher_is_fixed() {
        assert_eq!(
            LocalKeyHasher::default().hash_one(7u64),
            LocalKeyHasher::default().hash_one(7u64)
        );
    }
}
