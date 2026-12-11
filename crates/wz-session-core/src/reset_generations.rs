// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lifecycle reset's table of generations (decision D6 of
//! `docs/session-lifecycle-intent.md`; the duplicate suppression of at-most-once calls, Birrell
//! and Nelson, 1984): the latest reset generation taken for each peer, so that a retransmission of
//! a reset closes no session once more.
//!
//! The rule is the SCE `algorithm` document `sources/algorithms/take_generation.scxml`, written
//! once for every profile: a generation newer than the one held, or the first of a peer, is taken
//! and held; one the table holds already, or an older one, is a duplicate of the last; a new peer
//! the full table has no room for is refused, and the table never evicts, since evicting a peer's
//! entry would let a retransmission of its reset close the session once more. The table is the
//! map that algorithm writes in place (SCE ADR 0108), keyed by the peer's zid read as the
//! unsigned 128-bit number zenoh compares, so two spellings of one zid on the wire are one key.
//!
//! Each profile states the table's bound and where the map keeps its entries (SCE ADR 0108, D4
//! "Storage"): a fixed-memory node the room it was built with, held in the table with no index
//! ([`Linear`]), so that it never allocates whatever else the build links and hashes no key, a scan
//! of the few peers it holds reading them for less than an index would; and a heap node none, its
//! table (`HeapResetGenerations`) a run of such tables held on the heap. The storage is a parameter
//! of the table's type rather than a consequence of the build's features, because Cargo unifies an
//! `alloc` feature across every crate of one build, and a fixed-memory table must stay inline
//! beside a heap one.

use sce_portable_bytes::BoundedMap;
/// The storage of a table held in the table with an index of its keys, which never allocates
/// (SCE ADR 0108, D4), named here so that a node names it without depending on the map's crate.
pub use sce_portable_bytes::Inline;
/// The storage of a fixed-memory node's table: held in the table with no index, so that it never
/// allocates, hashes no key and reads no seed (SCE ADR 0108, D4), named here as [`Inline`] is.
pub use sce_portable_bytes::Linear;
/// The key a table's index hashes peers under (SCE ADR 0108, D8), which its host hands it.
pub use sce_portable_bytes::MapSeed;
use sce_portable_bytes::MapStorage;

use crate::lifecycle_node::{Generation, Zid};

mod generated {
    // Emitted by the xtask (`regen_statecharts_and_pools`) into one directory, so each unit names
    // the others it uses as `super::<unit>`.
    macro_rules! generated {
        ($($name:ident),* $(,)?) => {
            $(
                #[allow(dead_code, clippy::all)]
                pub(super) mod $name {
                    include!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../out/wz-session-core/",
                        stringify!($name),
                        ".rs"
                    ));
                }
            )*
        };
    }
    generated!(
        reset_peer_schema,
        take_generation_kind,
        take_generation_duplicate,
        take_generation_result,
        put_outcome,
        take_generation,
    );
}

use generated::reset_peer_schema::ResetPeerSchemaPayload as Peer;
use generated::take_generation_result::TakeGenerationResult;

/// The seed a table is keyed by before its host has drawn one: zero, so that an inline table built
/// under it is all zero bytes, and a `static` holding one is placed in `.bss`
/// (SCE ADR 0108, D8). It is a key anyone knows: the host gives the table a drawn one with
/// [`ResetGenerations::reseed`] once it has one.
pub const UNDRAWN_SEED: MapSeed = MapSeed::from_halves(0, 0);

/// The bound of each table of a [`HeapResetGenerations`]. A map in heap storage allots the index of
/// its whole bound at its first peer, eight bytes a peer of the bound (SCE ADR 0108, D8), so this
/// is what a node's first reset costs it and not how many peers it can hold.
#[cfg(feature = "alloc")]
pub const HEAP_TABLE_PEERS: usize = 256;

/// The latest reset generation taken for each peer, for at most `N` peers, kept in the storage
/// `S`: [`Inline`] for a node that must never allocate, `Heap` for one table of a heap node's
/// `HeapResetGenerations`. No default, so every holder states which, as it states the bound.
pub struct ResetGenerations<const N: usize, S: MapStorage> {
    taken: BoundedMap<Peer, u64, N, S>,
}

impl<const N: usize, S: MapStorage> ResetGenerations<N, S> {
    /// The empty table, its keys hashed under `seed` (SCE ADR 0108, D8). A host with an entropy
    /// source hands a seed drawn from it, so a peer cannot choose zids that crowd one chain of the
    /// table's index; a host with none hands a fixed one, which leaves a peer that knows it able
    /// to make each look-up walk at most the `N` entries the table holds. `const`, so a `static`
    /// can hold a table, all zero bytes when it is inline and built under [`UNDRAWN_SEED`].
    pub const fn with_seed(seed: MapSeed) -> Self {
        Self {
            taken: BoundedMap::with_seed(seed),
        }
    }

    /// Key the table by `seed` from now on, the generations it holds as they were: what a table
    /// built in a const context under [`UNDRAWN_SEED`] is given a drawn seed by.
    pub fn reseed(&mut self, seed: MapSeed) {
        self.taken.reseed(seed);
    }

    /// Take `generation` as the latest of the peer `zid`, unless one as late was taken.
    pub fn take(&mut self, zid: &Zid, generation: u64) -> Generation {
        match generated::take_generation::take_generation(&mut self.taken, peer(zid), generation) {
            TakeGenerationResult::Taken => Generation::Taken,
            TakeGenerationResult::Duplicate(duplicate) => Generation::Duplicate {
                last: duplicate.last,
            },
            TakeGenerationResult::NoRoom => Generation::NoRoom,
        }
    }

    /// Whether the table holds a generation of the peer `zid`.
    pub fn holds(&self, zid: &Zid) -> bool {
        self.taken.contains_key(&peer(zid))
    }

    /// How many peers the table holds a generation for.
    pub fn len(&self) -> usize {
        self.taken.len()
    }

    /// Whether the table holds no peer's generation.
    pub fn is_empty(&self) -> bool {
        self.taken.is_empty()
    }
}

impl<const N: usize> ResetGenerations<N, Linear> {
    /// The empty table in [`Linear`] storage, which needs no seed, since none of its look-ups
    /// hashes a key: `const`, all zero bytes, so a `static` holding it is placed in `.bss`.
    pub const fn new() -> Self {
        Self {
            taken: BoundedMap::new(),
        }
    }
}

/// The empty table in [`Linear`] storage ([`ResetGenerations::new`]).
impl<const N: usize> Default for ResetGenerations<N, Linear> {
    fn default() -> Self {
        Self::new()
    }
}

/// A heap node's table: a [`ResetGenerations`] of [`HEAP_TABLE_PEERS`] peers for every so many
/// peers it remembers, a new one made where the last is full, so that it remembers every peer and
/// never answers [`Generation::NoRoom`], as that answer's contract says, and takes memory as it
/// fills. Each peer is in one of the tables, the one that was last when its first reset came.
#[cfg(feature = "alloc")]
pub struct HeapResetGenerations {
    seed: MapSeed,
    tables: alloc::vec::Vec<ResetGenerations<HEAP_TABLE_PEERS, sce_portable_bytes::Heap>>,
}

#[cfg(feature = "alloc")]
impl HeapResetGenerations {
    /// The empty table, its keys hashed under `seed` ([`ResetGenerations::with_seed`] says what a
    /// host hands). It allocates nothing until the first reset.
    pub const fn with_seed(seed: MapSeed) -> Self {
        Self {
            seed,
            tables: alloc::vec::Vec::new(),
        }
    }

    /// Take `generation` as the latest of the peer `zid`, unless one as late was taken.
    pub fn take(&mut self, zid: &Zid, generation: u64) -> Generation {
        if let Some(table) = self.tables.iter_mut().find(|table| table.holds(zid)) {
            return table.take(zid, generation);
        }
        if let Some(last) = self
            .tables
            .last_mut()
            .filter(|last| last.len() < HEAP_TABLE_PEERS)
        {
            return last.take(zid, generation);
        }
        let mut table = ResetGenerations::with_seed(self.seed);
        let taken = table.take(zid, generation);
        self.tables.push(table);
        taken
    }

    /// How many peers the table holds a generation for.
    pub fn len(&self) -> usize {
        self.tables.iter().map(ResetGenerations::len).sum()
    }

    /// Whether the table holds no peer's generation.
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }
}

/// The key of `zid`: its sixteen little-endian bytes read as the 128-bit number, low half first.
/// A zid's high zero bytes are part of no spelling of it (`credential_identity::canonical_zid`),
/// so every spelling of one zid reads to the same number.
fn peer(zid: &Zid) -> Peer {
    let key = u128::from_le_bytes(*zid);
    // Each half is a 64-bit truncation of the number by design.
    Peer {
        low: key as u64,
        high: (key >> 64) as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: MapSeed = MapSeed::from_halves(0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210);

    fn zid(last: u8) -> Zid {
        let mut zid = [0u8; 16];
        zid[0] = 0x5a;
        zid[15] = last;
        zid
    }

    #[test]
    fn the_first_generation_of_a_peer_and_every_later_one_is_taken() {
        let mut table = ResetGenerations::<2, Inline>::with_seed(SEED);
        assert_eq!(table.take(&zid(1), 7), Generation::Taken);
        assert_eq!(table.take(&zid(1), 8), Generation::Taken);
        assert_eq!(table.take(&zid(1), u64::MAX), Generation::Taken);
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn the_same_generation_or_an_older_one_is_a_duplicate_of_the_last() {
        let mut table = ResetGenerations::<2, Inline>::with_seed(SEED);
        assert_eq!(table.take(&zid(1), 7), Generation::Taken);
        assert_eq!(table.take(&zid(1), 7), Generation::Duplicate { last: 7 });
        assert_eq!(table.take(&zid(1), 3), Generation::Duplicate { last: 7 });
        // A duplicate leaves the last as it was.
        assert_eq!(table.take(&zid(1), 8), Generation::Taken);
        assert_eq!(table.take(&zid(1), 7), Generation::Duplicate { last: 8 });
    }

    #[test]
    fn a_generation_of_zero_is_taken_once() {
        let mut table = ResetGenerations::<1, Inline>::with_seed(SEED);
        assert_eq!(table.take(&zid(1), 0), Generation::Taken);
        assert_eq!(table.take(&zid(1), 0), Generation::Duplicate { last: 0 });
    }

    #[test]
    fn a_new_peer_the_full_table_has_no_room_for_is_refused_and_nothing_is_evicted() {
        let mut table = ResetGenerations::<2, Inline>::with_seed(SEED);
        assert_eq!(table.take(&zid(1), 1), Generation::Taken);
        assert_eq!(table.take(&zid(2), 1), Generation::Taken);
        assert_eq!(table.take(&zid(3), 1), Generation::NoRoom);
        // The peers held keep their generations, and still take later ones.
        assert_eq!(table.take(&zid(1), 1), Generation::Duplicate { last: 1 });
        assert_eq!(table.take(&zid(2), 2), Generation::Taken);
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn a_table_built_for_no_peer_refuses_every_one() {
        let mut table = ResetGenerations::<0, Inline>::with_seed(SEED);
        assert_eq!(table.take(&zid(1), 1), Generation::NoRoom);
        assert!(table.is_empty());
    }

    #[test]
    fn a_table_given_another_seed_keeps_what_it_holds() {
        let mut table = ResetGenerations::<2, Inline>::with_seed(UNDRAWN_SEED);
        assert_eq!(table.take(&zid(1), 4), Generation::Taken);
        assert_eq!(table.take(&zid(2), 9), Generation::Taken);
        table.reseed(SEED);
        assert_eq!(table.take(&zid(1), 4), Generation::Duplicate { last: 4 });
        assert_eq!(table.take(&zid(2), 10), Generation::Taken);
        assert_eq!(table.take(&zid(3), 1), Generation::NoRoom);
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn peers_whose_zids_differ_in_either_half_are_apart() {
        let mut table = ResetGenerations::<4, Inline>::with_seed(SEED);
        let mut low_only = [0u8; 16];
        low_only[0] = 1;
        let mut high_only = [0u8; 16];
        high_only[8] = 1;
        assert_eq!(table.take(&low_only, 5), Generation::Taken);
        assert_eq!(table.take(&high_only, 5), Generation::Taken);
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn an_inline_table_can_be_a_static_built_empty() {
        static TABLE: ResetGenerations<4, Inline> = ResetGenerations::with_seed(UNDRAWN_SEED);
        assert!(TABLE.is_empty());
        assert_eq!(TABLE.len(), 0);
    }

    /// A table with no index answers as one with an index of the same bound, the full table
    /// refusing a new peer and evicting none. Turned red by a scan that misses a held peer or lets
    /// one past the bound.
    #[test]
    fn a_linear_table_answers_as_an_inline_one_of_the_same_bound() {
        let mut inline = ResetGenerations::<2, Inline>::with_seed(SEED);
        let mut linear = ResetGenerations::<2, Linear>::new();
        let steps = [
            (1, 7),
            (1, 7),
            (1, 3),
            (2, 1),
            (3, 1),
            (1, 8),
            (2, 0),
            (3, 2),
        ];
        for (last, generation) in steps {
            let expected = inline.take(&zid(last), generation);
            assert_eq!(
                linear.take(&zid(last), generation),
                expected,
                "{last} {generation}"
            );
        }
        assert_eq!(linear.take(&zid(3), 4), Generation::NoRoom);
        assert_eq!(linear.len(), 2);
    }

    #[test]
    fn a_linear_table_can_be_a_static_built_empty() {
        static TABLE: ResetGenerations<4, Linear> = ResetGenerations::new();
        assert!(TABLE.is_empty());
        let mut table = ResetGenerations::<1, Linear>::default();
        assert!(table.is_empty());
        assert_eq!(table.take(&zid(1), 1), Generation::Taken);
    }

    /// The storage changes where the entries are kept, never what the table answers: a heap table
    /// of the same bound refuses a new peer when full, as an inline one does.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_heap_table_answers_as_an_inline_one_of_the_same_bound() {
        let mut inline = ResetGenerations::<2, Inline>::with_seed(SEED);
        let mut heap = ResetGenerations::<2, sce_portable_bytes::Heap>::with_seed(SEED);
        let steps = [(1, 7), (1, 7), (1, 3), (2, 1), (3, 1), (1, 8), (2, 0)];
        for (last, generation) in steps {
            let expected = inline.take(&zid(last), generation);
            assert_eq!(heap.take(&zid(last), generation), expected);
        }
        assert_eq!(heap.take(&zid(3), 2), Generation::NoRoom);
        assert_eq!(heap.len(), inline.len());
        assert_eq!(heap.len(), 2);
    }

    /// The zid of the peer numbered `number`.
    #[cfg(feature = "alloc")]
    fn numbered(number: u32) -> Zid {
        let mut zid = [0u8; 16];
        zid[..4].copy_from_slice(&number.to_le_bytes());
        zid
    }

    /// A heap node remembers every peer, past the bound of one of its tables. Turned red by a full
    /// table that is asked again in place of a new one, which answers `NoRoom`, and by a peer of
    /// an earlier table that is entered anew in the last, which answers `Taken` to a retransmission.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_heap_node_takes_every_peer_past_the_bound_of_one_table() {
        let peers = 2 * HEAP_TABLE_PEERS as u32 + 1;
        let mut heap = HeapResetGenerations::with_seed(SEED);
        assert!(heap.is_empty());
        for number in 0..peers {
            assert_eq!(
                heap.take(&numbered(number), 7),
                Generation::Taken,
                "{number}"
            );
        }
        assert_eq!(heap.len(), peers as usize);
        assert_eq!(heap.tables.len(), 3);
        for number in 0..peers {
            assert_eq!(
                heap.take(&numbered(number), 7),
                Generation::Duplicate { last: 7 },
                "{number}"
            );
            assert_eq!(
                heap.take(&numbered(number), 8),
                Generation::Taken,
                "{number}"
            );
        }
        assert_eq!(heap.len(), peers as usize);
        assert!(!heap.is_empty());
    }

    /// The first reset of a heap node makes one table, of the bound that sizes its index, so a
    /// node that takes a reset is not asked for the index of every peer there could be.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_heap_nodes_first_reset_makes_one_small_table() {
        let mut heap = HeapResetGenerations::with_seed(SEED);
        assert_eq!(heap.tables.len(), 0);
        assert_eq!(heap.take(&zid(1), 1), Generation::Taken);
        assert_eq!(heap.take(&zid(1), 1), Generation::Duplicate { last: 1 });
        assert_eq!(heap.tables.len(), 1);
        const { assert!(HEAP_TABLE_PEERS <= 1024) };
    }
}
