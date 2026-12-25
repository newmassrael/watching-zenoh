// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Key ids compiled into the build: a list of key expressions and their ids every node of a
//! deployment is built with, placed in a table at build time so that a key is found from its id,
//! and an id from its key, by one probe of read-only data.
//!
//! # What the table is on the wire
//!
//! An id of the table names its key on every node built with the same table, as a declaration
//! every peer already holds: a node names a key of the table by its id with `M=1`, as it names a
//! key it declared, and declares nothing for it; a receiver that holds no declaration of the id in
//! the space the `M` bit names reads it in the table. It is the dictionary of
//! `crate::shared_key_ids` fixed when the image is built, so a peer built without the same table
//! cannot read it, which is why the build carries it only when a deployment asks for it
//! (`static-key-ids`, off by default).
//!
//! # How a key is found
//!
//! The table is a minimal perfect hash of each list, built by "hash, displace, and compress"
//! (Belazzougui, Botelho and Dietzfelbinger, ESA 2009), the scheme the `phf` crates build at
//! compile time: a key's hash names a bucket, the bucket's pair of displacements places the key
//! in one of the table's places, and no two keys of the list share a place. Finding a key costs
//! its hash and one comparison whatever the list's length, and allocates nothing: the table is
//! constants in the image's read-only data. A key outside the list lands on a place another key
//! holds and is told apart by that one comparison. The ids are placed the same way in a table of
//! their own, which names each id's place in the first.
//!
//! The generator is `scripts/lib/wz_config.py` (`--static-key-ids LIST`), which reads a list in
//! the shape of a configuration document's `zext/key-ids` member, refuses what the dictionary's
//! rules refuse, and writes the table; `hash` here and `static_key_hash` there are one
//! function, which a test of each holds to the same values. The build reads the table the
//! environment's `WZ_STATIC_KEY_IDS` names, a relative path read from this crate's directory,
//! and the empty table
//! (`static_key_ids/none_generated.rs`) where it names none (`build.rs`).

use crate::wire_id::ExprId;

/// The place of a key in a table ([`StaticKeyTable`]): `0..LEN` for the build's, every place
/// held by one key, so a table of one row per key, indexed by the place, holds a row for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeySlot(u16);

impl KeySlot {
    /// The place `at`, which a reader kept: past the end of a table it names no entry.
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    #[inline(always)]
    pub(crate) const fn at(at: u16) -> Self {
        Self(at)
    }

    /// The place, below the table's length.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A list of key expressions and their ids, placed by their hash: what the generator writes.
#[derive(Debug)]
pub struct StaticKeyTable {
    /// The seed every hash of the table is made with: the first the generator found that places
    /// every key and every id apart.
    seed: u64,
    /// The displacements of each bucket of the keys' hashes.
    key_buckets: &'static [[u16; 2]],
    /// The entries, each at the place its key's hash and its bucket's displacements name.
    entries: &'static [(ExprId, &'static str)],
    /// The displacements of each bucket of the ids' hashes.
    id_buckets: &'static [[u16; 2]],
    /// For each place of the ids' hashes, the place of that id's entry in `entries`.
    by_id: &'static [u16],
}

impl StaticKeyTable {
    /// How many keys the table holds.
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table holds no key.
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The place of `key`, or `None` when the table does not hold it. The key is compared as it
    /// is written: a key is in the table when its text is.
    pub fn slot_of_key(&self, key: &str) -> Option<KeySlot> {
        let at = place(
            self.seed,
            self.key_buckets,
            key.as_bytes(),
            self.entries.len(),
        )?;
        let (_, held) = self.entries.get(at)?;
        #[cfg(test)]
        COMPARES.with(|compares| compares.set(compares.get().saturating_add(1)));
        if *held != key {
            return None;
        }
        Some(KeySlot(u16::try_from(at).ok()?))
    }

    /// The place of the key `id` names, or `None` when the table does not hold it.
    pub fn slot_of_id(&self, id: ExprId) -> Option<KeySlot> {
        let at = place(
            self.seed,
            self.id_buckets,
            &id.to_le_bytes(),
            self.by_id.len(),
        )?;
        let slot = *self.by_id.get(at)?;
        let (held, _) = self.entries.get(usize::from(slot))?;
        #[cfg(test)]
        COMPARES.with(|compares| compares.set(compares.get().saturating_add(1)));
        (*held == id).then_some(KeySlot(slot))
    }

    /// The id and the key at `slot`, `None` for a place past the table's end: a place another
    /// table gave.
    pub fn entry(&self, slot: KeySlot) -> Option<(ExprId, &'static str)> {
        self.entries.get(slot.index()).copied()
    }

    /// The key `id` names, or `None` when the table does not hold it.
    pub fn key_of(&self, id: ExprId) -> Option<&'static str> {
        self.entry(self.slot_of_id(id)?).map(|(_, key)| key)
    }

    /// The id of `key`, or `None` when the table does not hold it.
    pub fn id_of(&self, key: &str) -> Option<ExprId> {
        self.entry(self.slot_of_key(key)?).map(|(id, _)| id)
    }

    /// Each entry, its id and its key, in the order of their places.
    pub fn iter(&self) -> impl Iterator<Item = (ExprId, &'static str)> + '_ {
        self.entries.iter().copied()
    }

    /// What a node announces of the table in its handshake (`crate::extkeytable`), `None` for
    /// the table of no entry, which a node does not announce. Each entry is hashed apart, its id
    /// with its key, and the words are summed: a hash of the set of entries and not of the places
    /// the generator gave them, so two tables of one list agree whatever seed placed them. The
    /// count is mixed in last. It tells apart tables built from different lists; it is no defence
    /// against a list made to collide with another, which the deployment's own lists are not.
    pub const fn digest(&self) -> Option<u64> {
        if self.entries.is_empty() {
            return None;
        }
        let mut sum: u64 = 0;
        let mut rest = self.entries;
        while let [(id, key), tail @ ..] = rest {
            sum = sum.wrapping_add(entry_word(*id, key));
            rest = tail;
        }
        Some(mix(sum ^ self.entries.len() as u64))
    }
}

/// The word one entry adds to [`StaticKeyTable::digest`]: 64-bit FNV-1a of its id, little-endian,
/// then of its key's bytes, finished by [`mix`]. The id is two bytes always, so no two entries
/// hash the same bytes.
const fn entry_word(id: ExprId, key: &str) -> u64 {
    let [low, high] = id.to_le_bytes();
    let mut fnv = fnv_byte(fnv_byte(FNV_OFFSET, low), high);
    let mut rest = key.as_bytes();
    while let [byte, tail @ ..] = rest {
        fnv = fnv_byte(fnv, *byte);
        rest = tail;
    }
    mix(fnv)
}

/// One step of 64-bit FNV-1a.
const fn fnv_byte(fnv: u64, byte: u8) -> u64 {
    (fnv ^ byte as u64).wrapping_mul(FNV_PRIME)
}

/// The place `bytes` hash to in a table of `len` places whose buckets are displaced by
/// `buckets`, `None` for a table of no place.
fn place(seed: u64, buckets: &[[u16; 2]], bytes: &[u8], len: usize) -> Option<usize> {
    let (bucket, first, step) = hash(seed, bytes);
    let at = usize::try_from(bucket).ok()?.checked_rem(buckets.len())?;
    let [d1, d2] = *buckets.get(at)?;
    let spread = u64::from(d1)
        .wrapping_mul(u64::from(step))
        .wrapping_add(u64::from(first))
        .wrapping_add(u64::from(d2));
    usize::try_from(spread.checked_rem(u64::try_from(len).ok()?)?).ok()
}

/// The offset basis of 64-bit FNV-1a.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// The prime of 64-bit FNV-1a.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// What the second word is mixed from apart from the first: the 64-bit golden ratio.
const SECOND: u64 = 0x9e37_79b9_7f4a_7c15;

/// The three words a key is placed by, its bucket, its first place and the step its bucket's
/// first displacement multiplies: 64-bit FNV-1a of `bytes` from an offset the seed moves,
/// finished by MurmurHash3's 64-bit mix (`fmix64`), and a second word mixed from the first.
/// What `static_key_hash` in `scripts/lib/wz_config.py` computes.
pub(crate) fn hash(seed: u64, bytes: &[u8]) -> (u32, u32, u32) {
    let mut fnv = FNV_OFFSET ^ seed;
    for byte in bytes {
        fnv ^= u64::from(*byte);
        fnv = fnv.wrapping_mul(FNV_PRIME);
    }
    let first = mix(fnv);
    let second = mix(first ^ SECOND);
    (first.wrapping_shr(32) as u32, first as u32, second as u32)
}

/// MurmurHash3's 64-bit finaliser (`fmix64`).
const fn mix(mut word: u64) -> u64 {
    word ^= word.wrapping_shr(33);
    word = word.wrapping_mul(0xff51_afd7_ed55_8ccd);
    word ^= word.wrapping_shr(33);
    word = word.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    word ^ word.wrapping_shr(33)
}

/// The table the build was given (`WZ_STATIC_KEY_IDS`, read by `build.rs`).
///
/// The crate's own tests are built with the fixture's table (`static_key_ids/fixture.json`), so
/// every plane that reads the build's table is tested over keys it holds. Its ids and keys are
/// apart from every other test's (`built/...`, and ids from 60995 to 62999), so a test that declares or
/// hands a dictionary of its own meets none of them. One module holds both, so the name is
/// declared once whatever the cfg.
mod built {
    #[cfg(not(test))]
    include!(env!("WZ_STATIC_KEY_TABLE"));
    #[cfg(test)]
    include!("static_key_ids/fixture_generated.rs");
}

/// The key ids this build was made with.
pub static BUILT: StaticKeyTable = built::TABLE;

/// How many keys the build's table holds: its places are `0..LEN`.
pub const LEN: usize = built::TABLE.len();

/// The build's table as its handshake announces it ([`StaticKeyTable::digest`]), worked out when
/// the image is built.
pub const DIGEST: Option<u64> = built::TABLE.digest();

#[cfg(test)]
std::thread_local! {
    /// How many keys or ids a lookup of this thread compared with the one it was asked for.
    static COMPARES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// The table of `static_key_ids/fixture.json`, which `wz_config.py --write` places: the
    /// build's table in the crate's tests.
    const FIXTURE: &StaticKeyTable = &BUILT;

    /// The table of no key, what a build that names no list is given.
    mod none {
        include!("static_key_ids/none_generated.rs");
    }

    /// How many comparisons `run` made.
    fn compares<R>(run: impl FnOnce() -> R) -> (R, usize) {
        COMPARES.with(|compares| compares.set(0));
        let answer = run();
        (answer, COMPARES.with(core::cell::Cell::get))
    }

    /// The fixture's list as it was written: every id and key, in the order of the list.
    fn listed() -> Vec<(ExprId, std::string::String)> {
        let text = include_str!("static_key_ids/fixture.json");
        let mut out = Vec::new();
        for line in text.lines() {
            let Some(rest) = line.trim().strip_prefix("{\"id\": ") else {
                continue;
            };
            let (id, rest) = rest.split_once(", \"key\": \"").expect("an entry's key");
            let key = rest.split_once('"').expect("a key's end").0;
            out.push((id.parse().expect("an id"), key.into()));
        }
        out
    }

    /// Every key of the list is found from its id and its id from its key, each by one
    /// comparison whatever the table's length: turned red by a place the generator and the
    /// lookup compute apart (a hash, a displacement or a modulus of their own), or a lookup that
    /// walks the entries.
    #[test]
    fn every_listed_key_is_found_by_its_id_and_its_text_with_one_comparison() {
        let listed = listed();
        assert!(
            listed.len() >= 200,
            "the fixture is long enough to tell one probe from a search"
        );
        assert_eq!(FIXTURE.len(), listed.len());
        for (id, key) in &listed {
            let (by_id, compared) = compares(|| FIXTURE.key_of(*id));
            assert_eq!(by_id, Some(key.as_str()), "id {id}");
            assert_eq!(compared, 1, "id {id}");
            let (by_key, compared) = compares(|| FIXTURE.id_of(key));
            assert_eq!(by_key, Some(*id), "key {key}");
            assert_eq!(compared, 1, "key {key}");
            let slot = FIXTURE.slot_of_id(*id).expect("a place");
            assert_eq!(FIXTURE.slot_of_key(key), Some(slot));
            assert!(slot.index() < FIXTURE.len());
            assert_eq!(FIXTURE.entry(slot), Some((*id, &**key)));
        }
    }

    /// Every place of the table holds one key: the places are `0..len`, so a table indexed by
    /// them holds a row for each key and no row for none. Turned red by a generator that leaves
    /// a place empty or places two keys at one.
    #[test]
    fn the_places_of_a_table_are_each_one_key() {
        let mut seen: Vec<KeySlot> = FIXTURE
            .iter()
            .map(|(id, _)| FIXTURE.slot_of_id(id).expect("a place"))
            .collect();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), FIXTURE.len());
        assert_eq!(
            seen.last().map(|slot| slot.index()),
            FIXTURE.len().checked_sub(1)
        );
    }

    /// A table of the given entries, unplaced: what the digest reads of a table is its entries.
    fn entries_only(entries: &'static [(ExprId, &'static str)]) -> StaticKeyTable {
        StaticKeyTable {
            seed: 0,
            key_buckets: &[],
            entries,
            id_buckets: &[],
            by_id: &[],
        }
    }

    /// The digest is the entries' and not their places': the fixture's list in the order it was
    /// written digests as the placed table does, and two lists that differ by a key, an id or an
    /// entry digest apart. The table of no key announces none, and the build's digest is worked out
    /// when the image is built. Turned red by a digest of the places, or one that leaves the id,
    /// the key or the count out.
    #[test]
    fn a_tables_digest_is_its_entries_whatever_their_places() {
        let written: Vec<(ExprId, &'static str)> = listed()
            .into_iter()
            .map(|(id, key)| (id, &*key.leak()))
            .collect();
        let written = entries_only(written.leak());
        assert!(FIXTURE.digest().is_some());
        assert_eq!(written.digest(), FIXTURE.digest(), "the list as written");
        assert_eq!(
            DIGEST,
            FIXTURE.digest(),
            "the build's, as the image holds it"
        );
        assert_eq!(none::TABLE.digest(), None, "no key, no digest");

        let two = entries_only(&[(1, "lab/a"), (2, "lab/b")]);
        assert_eq!(
            entries_only(&[(2, "lab/b"), (1, "lab/a")]).digest(),
            two.digest(),
            "the order of the entries is not read"
        );
        for other in [
            entries_only(&[(1, "lab/a"), (2, "lab/c")]),
            entries_only(&[(1, "lab/a"), (3, "lab/b")]),
            entries_only(&[(1, "lab/a")]),
            entries_only(&[(2, "lab/a"), (1, "lab/b")]),
        ] {
            assert_ne!(other.digest(), two.digest(), "{:?}", other.entries);
        }
    }

    /// A key or an id outside the list is not found, by one comparison or none: a near key (a
    /// prefix, a longer key, another case), an id of 0 and the ids past the list's. Turned red by
    /// a lookup that answers the entry at the place without comparing it.
    #[test]
    fn a_key_or_an_id_outside_the_list_is_refused_by_one_comparison_at_most() {
        let listed = listed();
        let ids: Vec<ExprId> = listed.iter().map(|(id, _)| *id).collect();
        for (_, key) in &listed {
            for near in [
                std::format!("{key}/x"),
                std::format!("x/{key}"),
                key.to_uppercase(),
            ] {
                if listed.iter().any(|(_, listed)| *listed == near) {
                    continue;
                }
                let (found, compared) = compares(|| FIXTURE.id_of(&near));
                assert_eq!(found, None, "key {near}");
                assert!(compared <= 1, "key {near}");
            }
        }
        for id in (0..=ExprId::MAX).filter(|id| !ids.contains(id)) {
            let (found, compared) = compares(|| FIXTURE.key_of(id));
            assert_eq!(found, None, "id {id}");
            assert!(compared <= 1, "id {id}");
        }
    }

    /// The empty table finds nothing and compares nothing: a build that names no list carries no
    /// key, and a lookup in it reads no entry.
    #[test]
    fn the_empty_table_finds_nothing() {
        let empty = &none::TABLE;
        assert!(empty.is_empty());
        let ((by_key, by_id), compared) = compares(|| (empty.id_of("a/b"), empty.key_of(1)));
        assert_eq!((by_key, by_id), (None, None));
        assert_eq!(compared, 0);
    }

    /// A lookup takes nothing from the heap: every allocation the thread asks for while the
    /// table is read is refused, and every key is found even so. Turned red by a lookup that
    /// builds a key, a hash state or a list to find it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_lookup_in_the_table_allocates_nothing() {
        let listed = listed();
        let found = crate::test_heap::refused(|| {
            listed.iter().all(|(id, key)| {
                FIXTURE.key_of(*id) == Some(key.as_str()) && FIXTURE.id_of(key) == Some(*id)
            })
        });
        assert!(found);
    }

    /// The words a key is placed by are the generator's: the values `static_key_hash` of
    /// `scripts/lib/wz_config.py` computes for the same input, which its selftest holds too.
    /// Turned red by a change to either function alone.
    #[test]
    fn the_hash_is_the_generators() {
        assert_eq!(hash(0, b""), HASH_OF_EMPTY);
        assert_eq!(hash(7, b"lab/rig/alpha"), HASH_OF_KEY);
    }

    /// `static_key_hash(0, b"")` and `static_key_hash(7, b"lab/rig/alpha")`, as the generator
    /// prints them.
    const HASH_OF_EMPTY: (u32, u32, u32) = (4_023_394_144, 3_130_599_718, 2_423_860_035);
    const HASH_OF_KEY: (u32, u32, u32) = (3_499_249_851, 2_714_204_131, 3_612_330_526);
}
