// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The hasher of a session's tables whose keys a remote chooses (the address a group's member
//! sends from, the ids a peer numbers its declarations by): foldhash under seeds the session draws
//! once from its entropy source ([`TableHasher::draw`]).
//!
//! A table made with `hashbrown`'s default hasher is seeded by the process: foldhash's
//! `RandomState` reads the wall clock and addresses of the process the first time one is made.
//! That is a second source of the session's randomness beside the one its program hands it, read
//! where no simulation of the program's can give it. Seeded by the session, its tables hash alike
//! in every run of one seed, and a remote that does not know the seeds cannot choose keys that
//! share a hash, as it cannot with the process's.

use core::fmt;
use core::hash::BuildHasher;

use foldhash::fast::FoldHasher;
use foldhash::SharedSeed;

use crate::entropy::{EntropySource, EntropyUnavailable};

/// The hasher of a session's tables whose keys a remote chooses: foldhash under a seed of each
/// hasher and a seed its hashers share, both the session's.
#[derive(Clone)]
pub struct TableHasher {
    per_hasher: u64,
    shared: SharedSeed,
}

impl TableHasher {
    /// The hasher under `per_hasher` and the shared seed `shared` makes: what [`Self::draw`]
    /// makes of its two draws, and what a node that drew its own keys makes of them.
    pub const fn from_seeds(per_hasher: u64, shared: u64) -> Self {
        Self {
            per_hasher,
            shared: SharedSeed::from_u64(shared),
        }
    }

    /// The hasher under two words drawn from `entropy`, the session's one source; a source that
    /// gives none makes none.
    pub fn draw<E: EntropySource + ?Sized>(entropy: &mut E) -> Result<Self, EntropyUnavailable> {
        let per_hasher = entropy.try_next_u64()?;
        let shared = entropy.try_next_u64()?;
        Ok(Self::from_seeds(per_hasher, shared))
    }
}

impl BuildHasher for TableHasher {
    type Hasher = FoldHasher;

    #[inline]
    fn build_hasher(&self) -> FoldHasher {
        FoldHasher::with_seed(self.per_hasher, &self.shared)
    }
}

/// The seeds are what a remote must not learn, so a log line or a panic message never prints them.
impl fmt::Debug for TableHasher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TableHasher(..)")
    }
}

/// A hash map of a session whose keys a remote chooses.
pub type TableMap<K, V> = hashbrown::HashMap<K, V, TableHasher>;

/// A hash set of a session whose members a remote chooses.
pub type TableSet<T> = hashbrown::HashSet<T, TableHasher>;

#[cfg(test)]
mod tests {
    use super::*;

    /// A source that gives the words it was made with, in order, and counts the bytes asked.
    struct Words {
        words: [u64; 2],
        next: usize,
        asked: usize,
    }

    impl EntropySource for Words {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            self.asked += buf.len();
            let word = *self.words.get(self.next).ok_or(EntropyUnavailable)?;
            self.next += 1;
            let bytes = word.to_le_bytes();
            buf.copy_from_slice(bytes.get(..buf.len()).ok_or(EntropyUnavailable)?);
            Ok(())
        }
    }

    /// A source that gives nothing.
    struct Dry;

    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    /// A hasher is two words of the session's source, and hashes as the hasher made of those
    /// words: two drawn from sources that give alike hash a key alike, and one whose shared seed
    /// differs hashes it apart. Turned red by a draw that reads anything but the source (the
    /// hashes of two draws then differ), or that leaves a seed unread.
    #[test]
    fn a_hasher_is_two_words_of_the_sessions_source() {
        let mut first = Words {
            words: [0x0123_4567_89ab_cdef, 0x0fed_cba9_8765_4321],
            next: 0,
            asked: 0,
        };
        let mut second = Words {
            next: 0,
            asked: 0,
            ..first
        };
        let one = TableHasher::draw(&mut first).expect("the source gives");
        let other = TableHasher::draw(&mut second).expect("the source gives");
        assert_eq!(first.asked, 16, "two words, and nothing more");
        assert_eq!(one.hash_one("demo/a"), other.hash_one("demo/a"));
        assert_eq!(
            one.hash_one(7u64),
            TableHasher::from_seeds(0x0123_4567_89ab_cdef, 0x0fed_cba9_8765_4321).hash_one(7u64)
        );
        let apart = TableHasher::from_seeds(0x0123_4567_89ab_cdef, 0x0fed_cba9_8765_4322);
        assert_ne!(one.hash_one("demo/a"), apart.hash_one("demo/a"));
        let per_apart = TableHasher::from_seeds(0x0123_4567_89ab_cdee, 0x0fed_cba9_8765_4321);
        assert_ne!(one.hash_one("demo/a"), per_apart.hash_one("demo/a"));
    }

    /// A source that gives nothing makes no hasher: no table of the session is seeded by
    /// anything else. Turned red by a draw that falls back to a seed of its own.
    #[test]
    fn a_source_that_gives_nothing_makes_no_hasher() {
        assert!(TableHasher::draw(&mut Dry).is_err());
    }

    /// The seeds are never printed.
    #[test]
    fn the_seeds_are_not_in_the_debug_form() {
        let printed = alloc::format!("{:?}", TableHasher::from_seeds(0xdead_beef, 0xfeed_face));
        assert_eq!(printed, "TableHasher(..)");
    }
}
