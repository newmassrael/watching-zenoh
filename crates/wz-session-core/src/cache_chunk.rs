// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The chunk an advanced publisher's cache keeps a sample in, laid out once: what a session's plan
//! sizes the table of its caches by at the open and what a cache writes into each chunk, so the
//! table and the cache read one layout. The class is derived from the bytes the caches are given,
//! never set apart from them.
//!
//! A sample's first chunk holds the table's link to the chunk after it, the link to the next sample
//! of its cache, the sample's fixed header and, where a sample may be a buffer of shared memory,
//! that buffer's handle; its encoding schema, payload and attachment follow as one stream across
//! its chain. A cache's queue lies in a chunk of the same class.

use crate::chunks::{ChunkClass, ChunkPlan, ChunkPool, LINK_BYTES};

/// A table of cached samples, one pool of one class: the session's, laid by its open, or one over
/// bytes a program lent a cache of its own. Every chunk lies one after another, so where a chunk
/// lies is its index times the chunk's bytes.
pub type CacheTable = ChunkPool;

/// What every chunk of a cache, and the span of a table of them, is laid on.
pub const ALIGN: usize = 8;

/// The bytes of a sample's fixed header: its kind, the lengths of its byte strings, its encoding's
/// id, its stamps and its QoS, which a subscriber's held-back record keeps too.
pub const KEPT_HEAD_BYTES: usize = 72;

/// Where a sample's first chunk keeps the link to the next sample of its cache, after the table's
/// own link.
pub const SAMPLE_NEXT: usize = LINK_BYTES;

/// Where a sample's first chunk keeps its fixed header.
pub const SAMPLE_HEAD: usize = SAMPLE_NEXT + LINK_BYTES;

/// Where a sample's first chunk keeps the handle of a buffer of shared memory, when its payload is
/// one.
#[cfg(feature = "transport-shm")]
pub const SAMPLE_SHARED: usize = SAMPLE_HEAD + KEPT_HEAD_BYTES;

/// The bytes a sample keeps the handle of a buffer of shared memory in.
#[cfg(feature = "transport-shm")]
pub const SHARED_BYTES: usize =
    core::mem::size_of::<crate::extshm::ShmSendHandle>().next_multiple_of(ALIGN);
/// The bytes a sample keeps the handle of a buffer of shared memory in: none in a build with no
/// shared memory.
#[cfg(not(feature = "transport-shm"))]
pub const SHARED_BYTES: usize = 0;

// What a sample holding a handle relies on: the handle is laid on a chunk's alignment.
#[cfg(feature = "transport-shm")]
const _: () = assert!(core::mem::align_of::<crate::extshm::ShmSendHandle>() <= ALIGN);

/// The bytes of a sample's first chunk before its stream, the table's link included.
pub const SAMPLE_HEAD_BYTES: usize = SAMPLE_HEAD + KEPT_HEAD_BYTES + SHARED_BYTES;

/// The bytes of a sample's stream its first chunk holds past its header: a short sample, as the
/// payloads zenoh-pico's tests cache are (at most 15 bytes,
/// `vendor/zenoh-pico/tests/z_api_advanced_pubsub_test.c` @ `char buf[16];`), lies in one chunk,
/// where a chunk of the header and one byte would chain every sample past eight bytes into two.
const FIRST_STREAM_BYTES: usize = 16;

/// The bytes of each chunk: a sample's header and [`FIRST_STREAM_BYTES`] of its stream, on a
/// chunk's alignment, so a short sample lies in one chunk and every longer one in a chain, wasting
/// less than a chunk.
pub const CHUNK_BYTES: usize = (SAMPLE_HEAD_BYTES + FIRST_STREAM_BYTES).next_multiple_of(ALIGN);

/// How many chunks of its session's table an advanced subscriber holds samples back in, reserved
/// whole at its declaration: as many as `ADVANCED_SUBSCRIBER_PENDING_BYTES` holds whole.
pub const HOLD_BACK_CHUNKS: usize = crate::caps::ADVANCED_SUBSCRIBER_PENDING_BYTES / CHUNK_BYTES;

/// The bytes of one advanced subscriber's share of its session's table ([`HOLD_BACK_CHUNKS`]).
pub const HOLD_BACK_BYTES: usize = HOLD_BACK_CHUNKS * CHUNK_BYTES;

/// The most bytes a session's table lies in: its caches' (`ADVANCED_CACHE_BYTES`) and a share for
/// each advanced subscriber the build lets a session hold at once (`MAX_ADVANCED_SUBSCRIBERS`).
pub const SESSION_TABLE_BYTES: usize =
    crate::caps::ADVANCED_CACHE_BYTES + crate::caps::MAX_ADVANCED_SUBSCRIBERS * HOLD_BACK_BYTES;

/// The class of the chunks `bytes` holds whole: as many as fit, the rest of the bytes left out.
pub const fn class_of(bytes: usize) -> ChunkClass {
    ChunkClass {
        size: CHUNK_BYTES,
        count: match bytes.checked_div(CHUNK_BYTES) {
            Some(count) => count,
            None => 0,
        },
    }
}

/// The plan of the table `bytes` holds ([`class_of`]); `None` for bytes that hold no chunk.
pub const fn plan_of(bytes: usize) -> Option<ChunkPlan<1>> {
    let class = class_of(bytes);
    if class.count == 0 {
        return None;
    }
    ChunkPlan::of(&[class])
}

/// The bytes of the span of the table `bytes` holds: its chunks and nothing beside them, none for
/// bytes that hold no chunk.
pub const fn table_bytes(bytes: usize) -> usize {
    match plan_of(bytes) {
        Some(plan) => plan.bytes(),
        None => 0,
    }
}

/// The bytes of the span of a table of `chunks` chunks; `None` past the address space.
pub const fn span_of(chunks: usize) -> Option<usize> {
    chunks.checked_mul(CHUNK_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chunk holds a sample's header and sixteen bytes of its stream on a chunk's alignment, and
    /// the class of a span is as many whole chunks as it holds: the default of the caches' memory,
    /// 1712 bytes, is seventeen chunks of 96 bytes (104 where a sample may be a buffer of shared
    /// memory), and bytes short of one chunk lay no table. Turned red by a chunk that loses its
    /// stream bytes or its alignment, a class that counts a partial chunk, or a plan of no chunk.
    #[test]
    fn a_span_holds_as_many_whole_chunks_as_fit_and_none_lays_no_table() {
        assert_eq!(CHUNK_BYTES % ALIGN, 0);
        const {
            assert!(CHUNK_BYTES >= SAMPLE_HEAD_BYTES + 16);
            assert!(CHUNK_BYTES < SAMPLE_HEAD_BYTES + 16 + ALIGN);
        }
        #[cfg(not(feature = "transport-shm"))]
        assert_eq!((CHUNK_BYTES, class_of(1712).count), (96, 17));
        #[cfg(feature = "transport-shm")]
        assert_eq!(SAMPLE_SHARED + SHARED_BYTES, SAMPLE_HEAD_BYTES);
        let one = class_of(CHUNK_BYTES * 2 + CHUNK_BYTES - 1);
        assert_eq!((one.size, one.count), (CHUNK_BYTES, 2));
        assert_eq!(table_bytes(CHUNK_BYTES * 2 + 1), CHUNK_BYTES * 2);
        assert!(plan_of(CHUNK_BYTES - 1).is_none());
        assert_eq!(table_bytes(CHUNK_BYTES - 1), 0);
        assert_eq!(span_of(3), Some(3 * CHUNK_BYTES));
        assert_eq!(span_of(usize::MAX), None);
    }
}
