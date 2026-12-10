// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory an engine lends an ABI from what a session reserved at its open: the table of
//! chunks its advanced publishers' caches keep their samples in ([`CacheChunks`]). The ABI's own
//! places are its callbacks' type's ([`crate::AbiPlaces`]), which the engine lends and keeps.

use wz_session_core::cache_chunk::CacheTable;

/// An engine that keeps, in memory its session reserved at its open, the table of chunks its advanced
/// publishers' caches keep their samples in (`ADVANCED_CACHE_BYTES`): laid by the open over as many
/// chunks as those bytes hold, each cache a queue in it (`wz_session_core::cache_chunk`), lent to
/// one caller at a time under a lock of its own, so a cache's put copies its sample into the
/// session's memory and takes none of its own ([`crate::SessionApi::cache_chunks`]). The engine
/// reads none of what the caches write there.
pub trait CacheChunks {
    /// Call `with` with the table, closed or not: its chunks are the session's memory and not its
    /// state, and stand until the engine is let go. A session whose memory holds no chunk hands a
    /// table of none. `with` runs under a lock no other operation of the session takes, and calls
    /// into nothing that takes the table again.
    fn with_cache_table(&self, with: &mut dyn FnMut(&mut CacheTable));
}
