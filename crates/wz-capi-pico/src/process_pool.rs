// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process pools: the places of the objects a program holds through this ABI that no session
//! holds for it, reserved once for the whole process, so that a program which made its first
//! object makes no allocation for them while it runs.
//!
//! # What they hold
//!
//! Each kind of object has a pool of its own (`crate::object_slot::Kind`): the objects behind the
//! owned handles (on the tokio engine its sessions, and the samples,
//! replies, queries and encodings a program holds), and what a program makes before any session:
//! its configs and the hellos it keeps. After them lies the payload memory, one arena of the bytes
//! `HELD_PAYLOAD_BYTES` states, run by one good-fit allocator ([`PayloadArena`]): the bytes the owned payloads, strings and slices carry, each in a block of
//! its own bytes, refused only when no free block holds them (`docs/size/steps/payload-arena.md`);
//! an owned payload itself takes no place here, as its value holds it (`crate::bytes::ByteBuf`).
//! Every pool is one of fixed blocks, taken from its list of free blocks and given back to the
//! pool its address lies in, and a payload's block goes back to the arena its address lies in. A session of the cooperative engine
//! lies in its own arena, not here, and so do its entities, each in a place its open laid out
//! under the session's own limit (`crate::object_slot::held_places`): a count of the pools' for
//! an entity does not apply there, and no pool holds the session. Where the doors are, the count of
//! sessions a program states holds the cooperative engine's table of engines to that many rows
//! (`wz_capi_coop::RowClaim::hold_to`), one row for each session open at once, so the open of one
//! more is refused by its engine's claim of a row.
//!
//! The pools are in every library, the C library's form with no heap; the doors let a program
//! reserve them itself (`object-pool`, `crate::object_pool`).
//!
//! # Reserving
//!
//! The pools are one region, laid out by one plan and reserved once, in one block
//! ([`Reserved::region`]): by a program's first object (`z_config_default`), from the build's
//! counts, unless the program reserved its own before it through the doors. The block's head is
//! the library's context ([`Context`]), what the library holds for the process that no session
//! owns, the pools after it: the process keeps of it a pointer and the lock it is reserved under
//! ([`RESERVED`]), and a program that hands the block over (`object-pool-region`) holds the
//! context too. On the cooperative
//! engine the block is the memory a session's arena is reserved from (`crate::session`'s
//! `PRESET_MEMORY`): a host's fresh pages, so a host library takes none of it from the program's
//! `malloc` and a page no object reaches is never resident, and an image's heap. Nothing is reserved
//! after it, so a program that made its first object makes no allocation for the pools while it
//! runs, as its sessions make none after their open. An open reserves nothing and is judged
//! against the region ([`admit_open`]): one whose config states more of a held value than the
//! region holds is refused, by name ([`OpenRefusal::PastCounts`]), and counted in the class of
//! that value's pool where the pools are reported, as a take from a full pool is. A statement of
//! a held value is bounded by the build's value of it (`crate::config_limits`), so an open past
//! the region is one past the counts a program reserved through the doors. The build's counts
//! are `HELD_SESSIONS` sessions, each holding as many entities as the session limits the library
//! opens under admit within the build's values (for the gets it holds
//! pending `MAX_PENDING_QUERIES`),
//! `HELD_SAMPLES`,
//! `HELD_REPLIES`, `HELD_QUERIES` and `HELD_ENCODINGS` of the values it holds, `HELD_CONFIGS`
//! configs, `HELD_HELLOS` kept hellos, and an arena of `HELD_PAYLOAD_BYTES` bytes. An open's
//! refusal is judged by the held values alone: a session's own objects that still lie here (its
//! declared keys) are held to the region's count at each take, as a pool holds any object.
//!
//! # Slots that wait for their pages
//!
//! On Windows, which charges a page to the system's commit limit as it is committed and not as it is
//! written, and with `commit-rows` on every host (`build.rs`, `wz_pools_late`), the region's
//! addresses are reserved and its head, its tail, the guaranteed slots of each pool ([`KEPT_SLOTS`])
//! and the first bytes of the payload arena ([`KEPT_PAYLOAD`]) are committed
//! ([`Reserved::lay_late`]); a take that finds no slot free among the
//! ones committed commits the next chunk of its pool's (`wz_heap::chunks`), one of the arena the
//! pages its block needs, and one the
//! system has no page for is refused as a full pool's take is. The slots and the bytes are the
//! pools' from the start: their counts, the opens judged by them and the reports state them all, and
//! the reports state apart how many of their bytes are committed. The counts a program reserves
//! itself, and memory it provides, are committed whole.
//!
//! # What a program holds where memory is taken as it is written
//!
//! zenoh-pico keeps each value a program holds on its heap, bounded by no count, so on a host the
//! pools of the samples, the replies and the queries and the payload arena are as large as a program
//! may fill ([`PAGES_ON_USE`]): what no value reaches is addresses alone. They lie past every other
//! pool ([`LAID`]). Where a reservation is memory from the start, an image's block and one a program
//! provides, they are of the counts such a place holds ([`where_memory_is_taken_whole`]), unless the
//! build states its own; and an open whose config states no count of one asks for no more than those,
//! so a program that reserved its own pools opens under them as it did.
//!
//! # The counts and the limits of a session
//!
//! A session's entities are bounded by the limits it opens under: its declared keys by
//! `MAX_DECLARED_KEYEXPRS`, its pending gets by `MAX_PENDING_QUERIES`, and so on for each kind a
//! pool holds. A publisher, a querier, a subscriber, a queryable, a liveliness token and a
//! liveliness subscriber take no slot here in any engine: the handle of one is its row in its
//! session's table, its write filter's for a publisher and a querier (`crate::entity_handle`),
//! which the limit of its kind bounds. A count of one of those a pool holds left at zero takes the bound of its
//! limit, and a count stated above the bound is held to it: the session refuses the one more
//! anyway, so a slot past it would never be used. A
//! count left at zero whose limit holds no bound is refused, as a pool of no bound cannot be
//! reserved. The count of an entity is per session, times `sessions`. The objects no limit bounds
//! are as stated, zero being none. A count of an object the build has none of is not read.
//!
//! # Running
//!
//! Each kind of object has a pool of its own, of as many slots as its count: the pool of one kind
//! never lends a slot to another, so each holds what was stated for it and no more, whatever
//! another kind of the same size has free. A slot is its object's own size, rounded up to the
//! alignment of a slot: the size classes group the pools for the reports and size no slot. A pool
//! with no free slot refuses the object: the
//! call answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` having made, declared or opened nothing, and where
//! the doors that report the pools are (`object-pool`) the refusal is counted. Nothing falls back
//! to the heap: when the build's pools cannot be reserved either, the object is refused the same
//! way. An object let go frees its slot for the next one, from any thread: every pool is reached
//! under the port's lock.

use core::alloc::Layout;
use core::ptr::NonNull;
#[cfg(feature = "multi-thread")]
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_coop::arena::AnyMemory;
use wz_heap::chunks::{ChunkClass, ChunkPlan, ChunkTable};
#[cfg(wz_pools_late)]
use wz_heap::late_commit::{commit_span, CommitDoor, LateBlock, LateRef, LateRows, OpenCommit};
#[cfg(feature = "multi-thread")]
use wz_platform::os::{StaticCondvar, StaticMutex};
use wz_platform::sync::Lock;
use wz_session_core::caps;
#[cfg(any(test, feature = "object-pool"))]
use wz_session_core::limit_binding::Quota;
#[cfg(any(test, feature = "object-pool"))]
use wz_session_core::limits::SessionLimits;
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
use wz_session_core::shared_key_ids::{BlockDoor, DoorAsk, BLOCK_ALIGN, PLACE_BYTES};

use crate::object_slot::Kind;
use crate::result::{ZResult, Z_ERR_SYSTEM_OUT_OF_MEMORY};
#[cfg(any(feature = "event-ring", feature = "clock-source"))]
use wz_node_time::instruments::{Instruments, Opened, Released};

/// How many slot sizes the pools are reported by, the smallest 16 bytes and each one twice the one
/// before, up to 16 KiB. The classes size no slot, so they are kept, as the counts are
/// (`ClassCount`), only where the doors that report the pools read them (`object-pool`).
#[cfg(any(test, feature = "object-pool"))]
pub(crate) const CLASSES: usize = 11;

/// The slots of the smallest size, in bytes.
#[cfg(any(test, feature = "object-pool"))]
const SMALLEST_SLOT: usize = 16;

/// The alignment of every slot: the most any object of this ABI asks for, which the build checks
/// for each one it pools.
pub(crate) const SLOT_ALIGN: usize = 16;

/// The payload memory's allocator: TLSF of a second level of 2^2 lists and linear classes below
/// 128 bytes, the shape the replay of zenoh-pico's test programs chose for its 240 bytes of
/// control (`docs/size/steps/payload-arena.md` 5.1).
pub(crate) type PayloadArena = wz_heap::tlsf::Tlsf<2, 1>;

/// The largest message a session of the build hands a program: one rejoined from fragments, or
/// one that arrives whole in a batch of either kind, which no rejoining ceiling measures.
const LARGEST_MESSAGE: usize = larger(
    larger(caps::PICO_FRAG_MAX_BYTES, caps::PICO_UNICAST_BATCH_BYTES),
    caps::PICO_MULTICAST_BATCH_BYTES,
);

/// The bytes of the largest block a payload a session hands a program takes: the largest message,
/// the longest key a session holds and the head of the block they lie in, as a sample kept past
/// its callback copies its key and the message's bytes it reads into one block
/// (`crate::pubsub::SampleParts`). A channel's default element is its room.
pub(crate) const LARGEST_BLOCK: usize = block_of(
    LARGEST_MESSAGE
        .saturating_add(caps::MAX_KEYEXPR_BYTES)
        .saturating_add(wz_capi_port::payload::HEAD),
);

/// The larger of `a` and `b`, in a constant.
const fn larger(a: usize, b: usize) -> usize {
    if a < b {
        b
    } else {
        a
    }
}

/// A block of at least `bytes` bytes: rounded up to the alignment of a slot, and at least one
/// alignment, as a free block holds the link to the next. A size the address space cannot round is
/// held at its largest multiple, which no plan's bytes then hold.
const fn block_of(bytes: usize) -> usize {
    match bytes.checked_next_multiple_of(SLOT_ALIGN) {
        Some(block) if block >= SLOT_ALIGN => block,
        Some(_) => SLOT_ALIGN,
        None => usize::MAX ^ SLOT_ALIGN.wrapping_sub(1),
    }
}

/// How many of each object the pools hold. Before `resolve` they are what a program or the build
/// states, the entity counts per session; after it, for all sessions together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) sessions: usize,
    pub(crate) samples: usize,
    pub(crate) replies: usize,
    pub(crate) queries: usize,
    pub(crate) configs: usize,
    /// Hellos a program keeps (`z_hello_clone`).
    pub(crate) hellos: usize,
    /// The bytes of the payload arena, its allocator's control among them.
    pub(crate) payload_bytes: usize,
    /// Owned encodings, each with room for a schema of `MAX_ENCODING_SCHEMA_BYTES`.
    pub(crate) encodings: usize,
    /// Gets each session holds pending, its queriers', its advanced subscribers' and its liveliness
    /// gets among them.
    pub(crate) gets: usize,
    /// Advanced publishers of each session.
    pub(crate) advanced_publishers: usize,
    /// Advanced subscribers of each session, owned and background.
    pub(crate) advanced_subscribers: usize,
    /// Cancellation tokens the program holds (`z_cancellation_token_new`), for all sessions
    /// together, zero for none; `None` before [`resolve`] for a program whose counts end before
    /// them, which holds one for each get its sessions hold pending, as it did before its tokens
    /// had a pool.
    #[cfg(feature = "object-pool")]
    pub(crate) cancellation_tokens: Option<usize>,
}

impl Counts {
    /// No object of any kind: what a reckoning of some counts leaves the others at.
    const NONE: Self = Self {
        sessions: 0,
        samples: 0,
        replies: 0,
        queries: 0,
        configs: 0,
        hellos: 0,
        payload_bytes: 0,
        encodings: 0,
        gets: 0,
        advanced_publishers: 0,
        advanced_subscribers: 0,
        #[cfg(feature = "object-pool")]
        cancellation_tokens: Some(0),
    };
}

/// A value a program holds apart from any session: the `HELD_*` limit the first open's config
/// states its count by, as its declaration spells it (`crate::config_limits`), and the build's
/// value of it, the most a statement may ask, the build reserving memory for no more.
#[derive(Clone, Copy, Debug)]
struct HeldRow {
    /// Read by name only where the limits key states a count (`config-limits`), where a plan names
    /// one past the pools (`config-plan`) and by the tests.
    #[cfg(any(test, feature = "config-limits", feature = "config-plan"))]
    id: &'static str,
    /// The most the pools hold of it: the build's value, where its memory is taken as it is written.
    build: usize,
    /// What the pools hold of it where their memory is taken whole, and what an open asks that states
    /// none ([`where_memory_is_taken_whole`]).
    least: usize,
    /// The pool that holds the value among a plan's, or [`POOLS`] where the build has none.
    pool: usize,
}

/// Whether the pools' own memory is a host's fresh pages ([`REGION_MEMORY`]), of which one nothing
/// is written in takes no memory.
const PAGES_ON_USE: bool = cfg!(all(feature = "os-host", any(unix, windows)));

/// The build's default of the samples, the replies and the queries a program holds at once, and of the
/// bytes of the payload arena: a host's, more than a place whose memory is taken whole has room for.
const HOST_COUNT: usize = 16_384;
const HOST_PAYLOAD_BYTES: usize = 64 << 20;

/// What the pools hold of a value whose build's count is `build` where their memory is taken whole,
/// `place` where the build is at its host's default, `host`, and else the count it states.
const fn where_memory_is_taken_whole(build: usize, host: usize, place: usize) -> usize {
    if build == host {
        place
    } else {
        build
    }
}

/// The most of a value the build's own pools hold.
const fn most(build: usize, least: usize) -> usize {
    if PAGES_ON_USE {
        build
    } else {
        least
    }
}

/// A channel of sixteen elements full, the one handed to it while it is and the one the program took
/// (`vendor/zenoh-pico/examples/unix/c11/z_querier.c` @
/// `z_fifo_channel_reply_new(&closure, &handler, 16);`).
const FULL_CHANNEL: usize = 18;
const LEAST_SAMPLES: usize =
    where_memory_is_taken_whole(caps::HELD_SAMPLES, HOST_COUNT, FULL_CHANNEL);
const LEAST_REPLIES: usize =
    where_memory_is_taken_whole(caps::HELD_REPLIES, HOST_COUNT, FULL_CHANNEL);
const LEAST_QUERIES: usize =
    where_memory_is_taken_whole(caps::HELD_QUERIES, HOST_COUNT, FULL_CHANNEL);
/// 256 blocks of 64 bytes, 32 of 1,040 and 20 of the largest a session hands a program.
const LEAST_PAYLOAD_BYTES: usize = where_memory_is_taken_whole(
    caps::HELD_PAYLOAD_BYTES,
    HOST_PAYLOAD_BYTES,
    LARGEST_BLOCK
        .saturating_mul(20)
        .saturating_add(256 * 64 + 32 * 1_040),
);

/// How many values a program holds apart from any session.
pub(crate) const HELD: usize = 6;

/// Every value a program holds apart from any session, in the order of [`Held`]'s counts: one
/// table a statement's name is found in and its count bounded by, so the doors that read one
/// walk it once rather than branch on each name. The configs' count is not among them: the
/// first config is made before any open states anything.
const HELD_ROWS: [HeldRow; HELD] = [
    HeldRow {
        #[cfg(any(test, feature = "config-limits", feature = "config-plan"))]
        id: "HELD_SAMPLES",
        build: most(caps::HELD_SAMPLES, LEAST_SAMPLES),
        least: LEAST_SAMPLES,
        pool: Kind::Sample as usize,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits", feature = "config-plan"))]
        id: "HELD_REPLIES",
        build: most(caps::HELD_REPLIES, LEAST_REPLIES),
        least: LEAST_REPLIES,
        pool: REPLY_POOL,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits", feature = "config-plan"))]
        id: "HELD_QUERIES",
        build: most(caps::HELD_QUERIES, LEAST_QUERIES),
        least: LEAST_QUERIES,
        pool: QUERY_POOL,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits", feature = "config-plan"))]
        id: "HELD_ENCODINGS",
        build: caps::HELD_ENCODINGS,
        least: caps::HELD_ENCODINGS,
        pool: Kind::Encoding as usize,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits", feature = "config-plan"))]
        id: "HELD_HELLOS",
        build: caps::HELD_HELLOS,
        least: caps::HELD_HELLOS,
        pool: HELLO_POOL,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits", feature = "config-plan"))]
        id: "HELD_PAYLOAD_BYTES",
        build: most(caps::HELD_PAYLOAD_BYTES, LEAST_PAYLOAD_BYTES),
        least: LEAST_PAYLOAD_BYTES,
        pool: PAYLOAD_POOL,
    },
];

/// The pool of the replies a program holds ([`Plan::laid`]), or none in a build without them.
const REPLY_POOL: usize = {
    #[cfg(feature = "query")]
    let pool = Kind::Reply as usize;
    #[cfg(not(feature = "query"))]
    let pool = POOLS;
    pool
};

/// The pool of the queries a program holds ([`Plan::laid`]), or none in a build without them.
const QUERY_POOL: usize = {
    #[cfg(feature = "queryable")]
    let pool = Kind::Query as usize;
    #[cfg(not(feature = "queryable"))]
    let pool = POOLS;
    pool
};

/// The pool of the hellos a program keeps ([`Plan::laid`]), or none in a build without them.
const HELLO_POOL: usize = {
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    let pool = Kind::Hello as usize;
    #[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
    let pool = POOLS;
    pool
};

/// The counts of the values a program holds apart from any session, one for each row of
/// [`HELD_ROWS`] and in its order: samples, replies, queries, encodings, hellos, and the bytes of
/// the payload arena, as [`Counts::payload_bytes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Held([usize; HELD]);

impl Held {
    /// The build's values: what its own pools hold, and the most a config may state.
    pub(crate) const BUILD: Self = Self::of_rows(true);

    /// What an open asks of each value its config states no count of, and what the pools hold where
    /// their memory is taken whole.
    pub(crate) const LEAST: Self = Self::of_rows(false);

    /// Each row's `build`, or its `least`.
    const fn of_rows(build: bool) -> Self {
        let mut counts = [0; HELD];
        let mut rows: &[HeldRow] = &HELD_ROWS;
        let mut at: usize = 0;
        while let [row, rest @ ..] = rows {
            put(&mut counts, at, if build { row.build } else { row.least });
            at = at.saturating_add(1);
            rows = rest;
        }
        Self(counts)
    }

    /// Set the count of the held value at `at` among [`HELD_ROWS`] to `count`: `false`, with
    /// nothing set, for a count past the build's value of it or a place past the last row. The
    /// limits key finds the place by the value's id among every statement's (`held_id`).
    #[cfg(any(test, feature = "config-limits"))]
    pub(crate) fn select_at(&mut self, at: usize, count: usize) -> bool {
        let Some((row, held)) = HELD_ROWS.get(at).zip(self.0.get_mut(at)) else {
            return false;
        };
        if count > row.build {
            return false;
        }
        *held = count;
        true
    }

    /// [`Self::select_at`] the held value `name` spells: `None` when it spells none of these.
    #[cfg(test)]
    pub(crate) fn select(&mut self, name: &[u8], count: usize) -> Option<bool> {
        let at = crate::config_limits::position_named(held_id, name)?;
        Some(self.select_at(at, count))
    }
}

/// The id of the held value at `at` among [`HELD_ROWS`], or `None` past the last.
#[cfg(any(test, feature = "config-limits"))]
pub(crate) fn held_id(at: usize) -> Option<&'static str> {
    HELD_ROWS.get(at).map(|row| row.id)
}

/// The bytes of each slot of size class `class`.
#[cfg(any(test, feature = "object-pool"))]
pub(crate) const fn slot_bytes(class: usize) -> usize {
    SMALLEST_SLOT << class
}

/// The size class of an object of `size` bytes aligned to `align`: the smallest slot that holds
/// it, or none.
#[cfg(any(test, feature = "object-pool"))]
pub(crate) const fn class_of(size: usize, align: usize) -> Option<usize> {
    if align > SLOT_ALIGN || size > slot_bytes(CLASSES - 1) {
        return None;
    }
    // The slots double from the smallest, so the class is how many times the smallest power of two
    // that holds the object doubles the smallest slot.
    let slot = if size < SMALLEST_SLOT {
        SMALLEST_SLOT
    } else {
        size.next_power_of_two()
    };
    Some((slot / SMALLEST_SLOT).trailing_zeros() as usize)
}

/// The bytes of each slot of the pool of a `T`: its own size rounded up to the alignment of a
/// slot, and one alignment for an object of no bytes, as a free slot holds the link to the next. A
/// kind's pool lends its slots to no other kind, so a slot larger than its object would hold
/// nothing more. An object aligned past a slot fails the build rather than a reservation.
const fn slot_size<T>() -> usize {
    const {
        assert!(
            core::mem::align_of::<T>() <= SLOT_ALIGN,
            "an object of the ABI is aligned past a slot of the process pools"
        )
    };
    let size = core::mem::size_of::<T>();
    if size == 0 {
        SLOT_ALIGN
    } else {
        size.next_multiple_of(SLOT_ALIGN)
    }
}

/// Where the pools of slots of `size` bytes are counted: their size class, or `CLASSES` for slots
/// past the largest, which no class reports.
#[cfg(any(test, feature = "object-pool"))]
const fn count_of(size: usize) -> usize {
    match class_of(size, 1) {
        Some(class) => class,
        None => CLASSES,
    }
}

/// Why counts make no pools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unplanned {
    /// A count left at zero whose limit holds no bound.
    #[cfg(any(test, feature = "object-pool"))]
    Unbounded,
    /// More slots, or more bytes, than the address space or a table of chunks holds.
    TooLarge,
    /// No slot at all.
    Empty,
}

/// The bounds the limits of a session put on its entities, `None` where a limit holds none.
#[cfg(any(test, feature = "object-pool"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    gets: Option<usize>,
    advanced_publishers: Option<usize>,
    advanced_subscribers: Option<usize>,
}

#[cfg(any(test, feature = "object-pool"))]
impl Bounds {
    /// The bounds `limits` holds, each within the build's value of its limit ([`each`]), as the
    /// build's own plan reads them (`counts_of`, `open_plan`): a limit the build's heap leaves
    /// open is bounded by that value, which a count the door has no field for (the advanced
    /// entities') takes, so a session that opens at the build's values sizes its pools as the
    /// build's Kconfig states.
    pub(crate) fn of(limits: &SessionLimits) -> Self {
        Self {
            gets: each::<{ caps::MAX_PENDING_QUERIES }>(limits.max_pending_queries()),
            advanced_publishers: each::<{ caps::MAX_ADVANCED_PUBLISHERS }>(
                limits.max_advanced_publishers(),
            ),
            advanced_subscribers: each::<{ caps::MAX_ADVANCED_SUBSCRIBERS }>(
                limits.max_advanced_subscribers(),
            ),
        }
    }
}

/// `?` for the planning functions, which are `const` so that the build's plan is worked out
/// when the library is compiled ([`BUILT_PLAN`]) and `?` is not.
macro_rules! planned {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(unplanned) => return Err(unplanned),
        }
    };
}

/// `each` of an entity for every one of `sessions` sessions.
#[cfg(any(test, feature = "object-pool"))]
const fn per_session(each: usize, sessions: usize) -> Result<usize, Unplanned> {
    match each.checked_mul(sessions) {
        Some(all) => Ok(all),
        None => Err(Unplanned::TooLarge),
    }
}

/// How many of an entity the pools hold for `sessions` sessions: `stated` held to `bound`, the
/// bound itself for a count left at zero. A build without the plane (`has` false) holds none,
/// whatever its limit says.
#[cfg(any(test, feature = "object-pool"))]
const fn bounded(
    has: bool,
    sessions: usize,
    stated: usize,
    bound: Option<usize>,
) -> Result<usize, Unplanned> {
    if !has || sessions == 0 {
        return Ok(0);
    }
    let each = match (stated, bound) {
        (0, Some(bound)) => bound,
        (0, None) => return Err(Unplanned::Unbounded),
        (stated, Some(bound)) => {
            if stated < bound {
                stated
            } else {
                bound
            }
        }
        (stated, None) => stated,
    };
    per_session(each, sessions)
}

/// The objects the pools hold, for all sessions together: each count read against the bounds of
/// the limits of a session, the entity counts times the sessions.
#[cfg(any(test, feature = "object-pool"))]
pub(crate) const fn resolve(stated: &Counts, bounds: &Bounds) -> Result<Counts, Unplanned> {
    let sessions = stated.sessions;
    let gets = planned!(bounded(
        cfg!(feature = "query"),
        sessions,
        stated.gets,
        bounds.gets,
    ));
    Ok(Counts {
        sessions,
        samples: stated.samples,
        replies: stated.replies,
        queries: stated.queries,
        configs: stated.configs,
        hellos: if cfg!(any(feature = "scout", feature = "scout-mcu")) {
            stated.hellos
        } else {
            0
        },
        payload_bytes: stated.payload_bytes,
        encodings: stated.encodings,
        gets,
        advanced_publishers: planned!(bounded(
            cfg!(feature = "advanced"),
            sessions,
            stated.advanced_publishers,
            bounds.advanced_publishers,
        )),
        advanced_subscribers: planned!(bounded(
            cfg!(feature = "advanced"),
            sessions,
            stated.advanced_subscribers,
            bounds.advanced_subscribers,
        )),
        #[cfg(feature = "object-pool")]
        cancellation_tokens: Some(match stated.cancellation_tokens {
            Some(tokens) => tokens,
            None => gets,
        }),
    })
}

/// How many kinds of object have a pool: the variants of `Kind`, those a build has none of
/// included, so each keeps its index in every build.
const KINDS: usize = 24;

/// The pool of the payload arena, after the kinds': no slot of its own, by whose number the doors
/// report the arena in bytes and admit an open's statement of it.
const PAYLOAD_POOL: usize = KINDS;

/// Where the pool of the payload arena ends among the pools.
const PAYLOADS_END: usize = PAYLOAD_POOL + 1;

/// How many pools hold cancellation tokens: one, after the pool of the payload arena, in a build
/// with `object-pool` and the token doors (`query`), and none in another, whose tokens, if it
/// has any, are its port's (`wz_capi_port::cancellation::CancellationToken::new`) and whose pools
/// stay as they were.
const TOKEN_POOLS: usize = cfg!(all(feature = "object-pool", feature = "query")) as usize;

/// How many pools there are: one for each kind, then the pool of the payload arena, then the pool
/// of cancellation tokens where the build has one.
const POOLS: usize = PAYLOADS_END + TOKEN_POOLS + DICTIONARY_POOLS;

/// The pool of the dictionaries of key ids, after every other: a build that reads none from a
/// document, and one whose region is its image's own memory, has none.
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
pub(crate) const DICTIONARY_POOL: usize = PAYLOADS_END + TOKEN_POOLS;

/// How many pools hold dictionaries of key ids.
const DICTIONARY_POOLS: usize = cfg!(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
)) as usize;

/// The dictionaries the build's pools hold: the one the sessions a program opens from one document
/// share. Another's block is the heap's ([`DICTIONARY_DOOR`]).
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
const BUILT_DICTIONARIES: usize = 1;

/// The place of a dictionary's block.
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
#[repr(C, align(16))]
struct DictionaryPlace([core::mem::MaybeUninit<u8>; PLACE_BYTES]);

/// Where the block of a dictionary a document states is taken: its place in the pools, so an open
/// that reads one takes nothing of the program's heap but where the place is held or the dictionary
/// is wider.
// SAFETY: a slot of the pools lies on `SLOT_ALIGN`, is its holder's alone and is given back by its
// address once; any other place is handed back.
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
pub(crate) const DICTIONARY_DOOR: BlockDoor = unsafe { BlockDoor::new(dictionary_door) };

#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
const _: () = assert!(BLOCK_ALIGN <= SLOT_ALIGN);

/// [`DICTIONARY_DOOR`]'s one body.
///
/// # Safety
/// As [`BlockDoor::new`] states of a block handed back.
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
unsafe fn dictionary_door(ask: DoorAsk) -> Option<(NonNull<u8>, usize)> {
    match ask {
        DoorAsk::Take(bytes) => dictionary_place(&RESERVED, bytes),
        DoorAsk::Give(at, bytes) => (!give_back(at)).then_some((at, bytes)),
    }
}

/// The dictionary's place of the context `reserved` holds, where it is free and holds `bytes`
/// bytes, and the bytes it has: the process's, or a test's own.
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
fn dictionary_place(reserved: &impl Holder, bytes: usize) -> Option<(NonNull<u8>, usize)> {
    const PLACE: usize = slot_size::<DictionaryPlace>();
    if bytes > PLACE {
        return None;
    }
    let place = reserved.hold(|reserved| reserved.region()?.take_unrefused(Kind::Dictionary))?;
    Some((place, PLACE))
}

#[cfg(all(feature = "object-pool", feature = "query"))]
const _: () = assert!(
    Kind::CancellationToken as usize == PAYLOADS_END,
    "the pool of cancellation tokens follows the pool of the payload arena"
);

/// The cancellation tokens the build's pools hold: one for each get the build's sessions hold
/// pending at the build's limits, as a kernel's static table of tokens is reckoned
/// (`wz_capi_port::cancellation::TOKEN_PLACES`); none in a build without the token doors.
#[cfg(feature = "object-pool")]
const BUILT_TOKENS: usize = if cfg!(feature = "query") {
    caps::HELD_SESSIONS.saturating_mul(caps::MAX_PENDING_QUERIES)
} else {
    0
};

/// Write `value` into the element of `row` at `at`, reached by walking the row from its first
/// element, so no write names an index. A row has no element past its end to write; a plan's rows
/// hold one per pool, which `POOLS` counts, so a kind's index is always in them.
const fn put(row: &mut [usize], at: usize, value: usize) {
    let mut rest = row;
    let mut left = at;
    while let [first, more @ ..] = rest {
        match left.checked_sub(1) {
            None => {
                *first = value;
                return;
            }
            Some(next) => {
                left = next;
                rest = more;
            }
        }
    }
}

/// Write `count` into the class of `row` at `at`, and `size` where one is given, reaching it by
/// walking the row from its first class, so no write names an index. A row has no class past its
/// end to write; a plan's row holds one per pool, which `POOLS` counts, so a kind's index is always
/// in it.
const fn put_class(row: &mut [ChunkClass], at: usize, count: usize, size: Option<usize>) {
    let mut rest = row;
    let mut left = at;
    while let [first, more @ ..] = rest {
        match left.checked_sub(1) {
            None => {
                first.count = count;
                if let Some(size) = size {
                    first.size = size;
                }
                return;
            }
            Some(next) => {
                left = next;
                rest = more;
            }
        }
    }
}

/// Each pool, its slots and the bytes of each, as the class of the pools' table it is laid as: one
/// for each kind, then the pool of the payload arena, which lays no slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    classes: [ChunkClass; POOLS],
    /// The bytes of the payload arena, its blocks the last of the pools ([`Self::arena_bytes`]).
    payload_bytes: usize,
    /// The table the classes lay, made when the plan is checked ([`Self::checked`]), which for
    /// the build's plan is when the library is compiled; a table of no chunk before.
    table: ChunkPlan<POOLS>,
}

impl Plan {
    /// The pools `objects` make: one per kind, each slot of the size of that kind's object.
    #[cfg(any(test, feature = "object-pool"))]
    pub(crate) const fn of(objects: &Counts) -> Result<Self, Unplanned> {
        Self::laid(objects).checked()
    }

    /// This plan, where it holds a slot and its pools' bytes fit the address space and a table of
    /// chunks, with the table its classes lay.
    const fn checked(mut self) -> Result<Self, Unplanned> {
        let mut holds = false;
        let mut rest: &[ChunkClass] = &self.classes;
        while let [class, tail @ ..] = rest {
            holds |= class.count != 0;
            rest = tail;
        }
        holds |= self.payload_bytes != 0;
        if !holds {
            return Err(Unplanned::Empty);
        }
        self.table = match table_of(&self.classes, self.payload_bytes) {
            Some(table) => table,
            None => return Err(Unplanned::TooLarge),
        };
        planned!(self.bytes());
        Ok(self)
    }

    /// The pools `objects` make, unchecked: a plan of no slot, or of more bytes than the address
    /// space holds, is laid out all the same, and refused where it is checked
    /// ([`Self::checked`]). Its slots' bytes are copied from [`Self::SIZES`] whole, not written one
    /// pool at a time where an open lays its plan.
    const fn laid(objects: &Counts) -> Self {
        let listed = Self::listed(objects);
        let mut plan = Self {
            classes: Self::SIZES,
            payload_bytes: listed.payload_bytes,
            table: ChunkPlan::NONE,
        };
        let mut rows: (&mut [ChunkClass], &[ChunkClass]) = (&mut plan.classes, &listed.classes);
        while let ([class, rest @ ..], [listed, listed_rest @ ..]) = rows {
            class.count = listed.count;
            rows = (rest, listed_rest);
        }
        plan
    }

    /// The bytes of a slot of each pool in every plan the build lays, whatever its counts: each
    /// kind's object's, and one alignment for the payload arena's pool, which lays none.
    const SIZES: [ChunkClass; POOLS] = Self::listed(&Counts::NONE).classes;

    /// Each kind's pool of its count of `objects` and the payload arena: the one listing of the
    /// pools a build has, which [`Self::laid`] takes the slots of.
    const fn listed(objects: &Counts) -> Self {
        let mut plan = Self {
            classes: [ChunkClass { size: 0, count: 0 }; POOLS],
            payload_bytes: objects.payload_bytes,
            table: ChunkPlan::NONE,
        };
        // The arena's pool keeps a size, so the doors report it as kept, and no slot.
        put_class(&mut plan.classes, PAYLOAD_POOL, 0, Some(SLOT_ALIGN));
        // An entity of the cooperative engine lies in its own session's arena, as many as the
        // limit that session opened under admits (`crate::object_slot::held_places`): a pool of
        // the process's would let one session's entities spend another's.
        // A publisher, a subscriber, a queryable, a liveliness token and a liveliness subscriber
        // keep no place: their handles are their engine and their row
        // (`crate::entity_handle::EntityHandle`, `crate::write_filter::FilterHandle`).
        plan = plan.with::<crate::pubsub::KeptSample>(Kind::Sample, objects.samples);
        #[cfg(feature = "query")]
        {
            plan = plan.with::<crate::get::KeptReply>(Kind::Reply, objects.replies);
        }
        #[cfg(feature = "queryable")]
        {
            plan = plan.with::<crate::query::QueryMarshal>(Kind::Query, objects.queries);
        }
        plan = plan.with::<crate::config::ConfigState>(Kind::Config, objects.configs);
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        {
            plan = plan.with::<crate::scout::KeptHello>(Kind::Hello, objects.hellos);
        }
        plan = plan.with::<crate::encoding::HeldEncoding>(Kind::Encoding, objects.encodings);
        #[cfg(all(feature = "object-pool", feature = "query"))]
        {
            let tokens = match objects.cancellation_tokens {
                Some(tokens) => tokens,
                None => 0,
            };
            plan = plan
                .with::<wz_capi_port::lodge::Lodging<crate::cancellation::CancellationToken>>(
                    Kind::CancellationToken,
                    tokens,
                );
        }
        #[cfg(all(
            feature = "config-document",
            feature = "shared-key-ids",
            feature = "os-host",
            any(unix, windows)
        ))]
        {
            // Counted by the build's plan alone ([`Self::with_the_builds_dictionaries`]).
            plan = plan.with::<DictionaryPlace>(Kind::Dictionary, 0);
        }
        plan
    }

    /// This plan with the places of the dictionaries the build's own pools hold, which no count a
    /// program states sizes; the plan itself in a build whose pools hold none.
    const fn with_the_builds_dictionaries(self) -> Self {
        #[cfg(all(
            feature = "config-document",
            feature = "shared-key-ids",
            feature = "os-host",
            any(unix, windows)
        ))]
        {
            let mut plan = self;
            put_class(&mut plan.classes, DICTIONARY_POOL, BUILT_DICTIONARIES, None);
            plan
        }
        #[cfg(not(all(
            feature = "config-document",
            feature = "shared-key-ids",
            feature = "os-host",
            any(unix, windows)
        )))]
        {
            self
        }
    }

    /// The build's pools at `objects`: those a program's counts make and the library's own.
    #[cfg(test)]
    fn of_the_build(objects: &Counts) -> Result<Self, Unplanned> {
        Self::laid(objects).with_the_builds_dictionaries().checked()
    }

    /// This plan with the pool of `kind`: `count` slots, each of the bytes a slot for a `T` takes.
    const fn with<T>(mut self, kind: Kind, count: usize) -> Self {
        put_class(
            &mut self.classes,
            kind as usize,
            count,
            Some(const { slot_size::<T>() }),
        );
        self
    }

    /// Write `count` of the held value whose pool is `pool`: a kind's slots, or the bytes of the
    /// payload arena, which lays no slot.
    const fn put_held(&mut self, pool: usize, count: usize) {
        if pool == PAYLOAD_POOL {
            self.payload_bytes = count;
        } else {
            put_class(&mut self.classes, pool, count, None);
        }
    }

    /// The bytes of the payload arena, its allocator's control among them.
    pub(crate) const fn arena_bytes(&self) -> usize {
        self.payload_bytes
    }

    /// The bytes the pools of a checked plan ([`Self::checked`]) take together: the span of the
    /// table its classes lay, their slots and the marks laid before each pool's, and the payload
    /// arena, its control laid before the table and its blocks past it ([`arena_control`]). The
    /// table counted its span when it was made, so nothing walks the classes here.
    pub(crate) const fn bytes(&self) -> Result<usize, Unplanned> {
        match self.table.bytes().checked_add(self.arena_bytes()) {
            Some(bytes) => Ok(bytes),
            None => Err(Unplanned::TooLarge),
        }
    }

    /// The bytes of the arena's control and of the table after it: what lies before the region's
    /// tail and the arena's blocks ([`Pools::lay`]).
    const fn front(&self) -> usize {
        arena_control(self.arena_bytes()).saturating_add(self.table.bytes())
    }

    /// The bytes of the arena's blocks, laid past the region's tail.
    #[cfg(test)]
    const fn blocks(&self) -> usize {
        self.arena_bytes()
            .saturating_sub(arena_control(self.arena_bytes()))
    }

    /// Each pool's count of slots, in the order of the pools, the payload arena's its bytes.
    #[cfg(test)]
    fn slots(&self) -> [usize; POOLS] {
        let mut slots = self.classes.map(|class| class.count);
        slots[PAYLOAD_POOL] = self.payload_bytes;
        slots
    }

    /// Each pool's bytes of a slot, in the order of the pools.
    #[cfg(test)]
    fn sizes(&self) -> [usize; POOLS] {
        self.classes.map(|class| class.size)
    }
}

/// The bytes of the marks of a pool of `slots` slots, one bit for each: whether it is out, held by
/// an object of the program's; whole slots' alignments, as the pool's slots lie after them.
const fn mark_bytes(slots: usize) -> usize {
    slots
        .div_ceil(u8::BITS as usize)
        .next_multiple_of(SLOT_ALIGN)
}

/// The pools in the order they lie in the region, each by its kind's number, which the ABI fixes
/// (`ZEXT_OBJECT_POOL_KIND_*`): the configs' first, right past the head and the arena's control,
/// so the one object an open writes in the pools shares their page; the rest in the order of their
/// numbers, but for the wide ones after them ([`WIDE`]), so the pools of few slots lie on the pages
/// of one another, and past every other's slots the dictionaries', whose marks start a page of their
/// own ([`dictionary_room`]).
const LAID: [u8; POOLS] = {
    // The number of the dictionaries' pool, past every pool's in a build of none.
    const DICTIONARIES: usize = PAYLOADS_END + TOKEN_POOLS;
    let mut order = [Kind::Config as u8; POOLS];
    let mut rest: &mut [u8] = &mut order;
    if let [_, tail @ ..] = rest {
        rest = tail;
    }
    let mut number = 0;
    let mut wide: &[u8] = &WIDE;
    while let [slot, tail @ ..] = rest {
        while number == Kind::Config as u8 || is_wide(number) || number as usize == DICTIONARIES {
            number += 1;
        }
        if (number as usize) < POOLS {
            *slot = number;
            number += 1;
        } else if let [first, more @ ..] = wide {
            *slot = *first;
            wide = more;
        } else {
            *slot = DICTIONARIES as u8;
        }
        rest = tail;
    }
    order
};

/// The pools whose counts a host's memory is taken for as it is written ([`PAGES_ON_USE`]): the
/// samples', the replies' and the queries', by the numbers they keep in a build without the kind.
const WIDE: [u8; 3] = [6, 7, 8];

/// Whether `number` is among [`WIDE`].
const fn is_wide(number: u8) -> bool {
    let mut rest: &[u8] = &WIDE;
    while let [wide, tail @ ..] = rest {
        if *wide == number {
            return true;
        }
        rest = tail;
    }
    false
}

const _: () = assert!(is_wide(Kind::Sample as u8));
#[cfg(feature = "query")]
const _: () = assert!(is_wide(Kind::Reply as u8));
#[cfg(feature = "queryable")]
const _: () = assert!(is_wide(Kind::Query as u8));

// The order names every pool once and the configs' first: a plan of it is made for pools of any
// counts, so one of the build's is refused for its counts alone.
const _: () = assert!(
    LAID[0] == Kind::Config as u8
        && ChunkPlan::of(
            &[ChunkClass {
                size: SLOT_ALIGN,
                count: 1,
            }; POOLS],
            &[SLOT_ALIGN; POOLS],
            &LAID
        )
        .is_some()
);

/// The table `classes` lay in the order of [`LAID`], past the control of a payload arena of
/// `payload` bytes, each pool's marks its lead ([`mark_bytes`]); `None` for classes no table is
/// laid by. A dictionary's marks start a page of the region ([`dictionary_room`]).
const fn table_of(classes: &[ChunkClass; POOLS], payload: usize) -> Option<ChunkPlan<POOLS>> {
    let mut leads = [0; POOLS];
    #[cfg(not(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "os-host",
        any(unix, windows)
    )))]
    let _ = payload;
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "os-host",
        any(unix, windows)
    ))]
    let mut at = HEAD.saturating_add(arena_control(payload));
    let mut rows: (&mut [usize], &[ChunkClass]) = (&mut leads, classes);
    while let ([lead, leads @ ..], [class, tail @ ..]) = rows {
        *lead = mark_bytes(class.count);
        #[cfg(all(
            feature = "config-document",
            feature = "shared-key-ids",
            feature = "os-host",
            any(unix, windows)
        ))]
        if tail.is_empty() {
            *lead = lead.saturating_add(dictionary_room(at, class.count));
        } else {
            at = at
                .saturating_add(*lead)
                .saturating_add(class.size.saturating_mul(class.count));
        }
        rows = (leads, tail);
    }
    ChunkPlan::of(classes, &leads, &LAID)
}

/// The bytes left ahead of the marks of the dictionaries' pool, `at` bytes into the region, so that
/// they start a page: what an open writes of a dictionary lies in its first bytes, and of two pages
/// each would take one. None for a pool of no dictionary.
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
const fn dictionary_room(at: usize, dictionaries: usize) -> usize {
    if dictionaries == 0 {
        return 0;
    }
    at.wrapping_neg() & wz_host_sync::pages::ALIGN.wrapping_sub(1)
}

// The dictionaries' pool is the last the order names, past every other's slots, and the build's
// starts where [`dictionary_room`] leaves it.
#[cfg(all(
    feature = "config-document",
    feature = "shared-key-ids",
    feature = "os-host",
    any(unix, windows)
))]
const _: () = {
    assert!(LAID[POOLS - 1] as usize == DICTIONARY_POOL);
    if let Ok(plan) = &BUILT_PLAN {
        let slots = &plan.classes[DICTIONARY_POOL];
        let start = plan.table.bytes() - slots.size * slots.count;
        let at = HEAD + arena_control(plan.payload_bytes) + start;
        let into = at % wz_host_sync::pages::ALIGN;
        assert!(
            into == mark_bytes(BUILT_DICTIONARIES),
            "a dictionary's marks start a page of the region"
        );
    }
};

/// The bytes of the control of a payload arena of `bytes` bytes, laid apart from its blocks, before
/// the pools' table ([`Pools::lay`]); none for bytes that hold no control and least block, of
/// which no arena is laid.
const fn arena_control(bytes: usize) -> usize {
    let control = PayloadArena::control_bytes(bytes);
    match control.checked_add(wz_heap::tlsf::LEAST_BLOCK) {
        Some(least) if least <= bytes => control,
        _ => 0,
    }
}

// The control is whole granules, so the pools after it keep a slot's alignment.
const _: () = assert!(wz_heap::tlsf::GRANULE.is_multiple_of(SLOT_ALIGN));

/// The byte of `marks` slot `at`'s mark lies in, and the mark's bit of it.
///
/// # Safety
/// `marks` is the first byte of the marks of the pool the slot is of ([`Pools::marks_of`]), and
/// `at` the slot's place among the pool's slots.
unsafe fn mark_of(marks: NonNull<u8>, at: usize) -> (NonNull<u8>, u8) {
    // SAFETY: the caller's: every slot of the pool has its bit among the marks.
    (unsafe { marks.add(at / 8) }, 1 << (at % 8))
}

/// Mark slot `at` as out, held by an object of the program's.
///
/// # Safety
/// As [`mark_of`]'s, the marks reached by no one else here.
unsafe fn mark(marks: NonNull<u8>, at: usize) {
    // SAFETY: the caller's; the marks are zero from the laying ([`Pools::lay`]).
    unsafe {
        let (byte, bit) = mark_of(marks, at);
        byte.write(byte.read() | bit);
    }
}

/// Mark slot `id` as no longer out; whether it was. The one thing told of a slot that its holder
/// cannot write, so a slot given back while it is free is known by it, and no byte of the slot is
/// read.
///
/// # Safety
/// As [`mark`]'s.
unsafe fn unmark(marks: NonNull<u8>, at: usize) -> bool {
    // SAFETY: as [`mark`]'s.
    unsafe {
        let (byte, bit) = mark_of(marks, at);
        let was = byte.read();
        byte.write(was & !bit);
        was & bit != 0
    }
}

/// The first byte of the marks of `pool`'s slots in `table` ([`mark_bytes`]), laid just before
/// them, the lead of its class; `None` past the pools or before they are laid.
fn marks_in(table: &ChunkTable<POOLS>, pool: usize) -> Option<NonNull<u8>> {
    let start = table.class_start(pool)?;
    let bytes = mark_bytes(table.capacity(pool));
    // SAFETY: the plan laid the pool's marks as its lead ([`table_of`]), inside the table.
    Some(unsafe { start.sub(bytes) })
}

/// Where the memory of the pools came from, and so what giving them up does with it.
#[derive(Clone, Copy)]
enum Origin {
    /// The heap's, one allocation of this layout, freed when the pools are given up.
    #[cfg(any(test, feature = "object-pool"))]
    Heap(Layout),
    /// A session arena's memory, one block of this layout, given back to it when the pools are
    /// given up.
    Memory(AnyMemory, Layout),
    /// As [`Origin::Memory`], the block's addresses alone: its pages are committed by this door,
    /// the guaranteed slots' as it is laid and the rest as they are first taken (`commit-rows`).
    #[cfg(wz_pools_late)]
    Late(AnyMemory, Layout, CommitDoor),
    /// The program's, handed back untouched when the pools are given up.
    #[cfg(any(test, feature = "object-pool-region"))]
    Program,
}

impl Origin {
    /// Whether the memory came zeroed, so the pools are laid over it without writing a slot.
    fn zeroed(self) -> bool {
        match self {
            #[cfg(any(test, feature = "object-pool"))]
            Origin::Heap(_) => false,
            Origin::Memory(memory, _) => memory.reserves_zeroed(),
            // A memory hands a door out only for pages that read zero once they are committed.
            #[cfg(wz_pools_late)]
            Origin::Late(..) => true,
            #[cfg(any(test, feature = "object-pool-region"))]
            Origin::Program => false,
        }
    }

    /// Let go of the memory at `base` as its origin says.
    ///
    /// # Safety
    /// `base` is the memory this origin describes, and nothing uses it after.
    unsafe fn free(self, base: NonNull<u8>) {
        match self {
            // SAFETY: the caller's: the doors' entry took `base` for `layout` (`heap_memory`).
            #[cfg(any(test, feature = "object-pool"))]
            Origin::Heap(layout) => unsafe { crate::object::give(base, layout) },
            Origin::Memory(memory, layout) => memory.release(base, layout),
            #[cfg(wz_pools_late)]
            Origin::Late(memory, layout, _) => memory.release(base, layout),
            #[cfg(any(test, feature = "object-pool-region"))]
            Origin::Program => {}
        }
    }
}

/// What the pools of one size class have done together; the pools past the largest class are
/// counted after the last class. Kept only where something reads it, the doors that report the
/// pools (`object-pool`): a library without them would write it on every take and give-back and
/// never read it.
#[cfg(any(test, feature = "object-pool"))]
#[derive(Clone, Copy, Debug, Default)]
struct ClassCount {
    in_use: usize,
    high_water: usize,
    refused: usize,
}

/// The pools of one size class together, as the doors report them: the class's largest slot, and
/// the slots of the pools whose slots it holds and their bytes.
#[cfg(any(test, feature = "object-pool"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClassReport {
    pub(crate) slot_bytes: usize,
    pub(crate) slots: usize,
    pub(crate) bytes: usize,
    /// The bytes of them committed: all of them but the slots past the guaranteed ones that none
    /// has reached yet (`commit-rows`).
    pub(crate) committed: usize,
    pub(crate) in_use: usize,
    pub(crate) high_water: usize,
    pub(crate) refused: usize,
    /// The bytes of the largest free block of the payload arena, which a take of no more is
    /// handed; 0 for a pool of slots.
    pub(crate) largest_free: usize,
}

/// A plan as the pools laid by it read it while they live: the table its classes lay, where it
/// lies, and the bytes of the payload arena.
#[derive(Clone, Copy)]
struct PlanAt {
    table: NonNull<ChunkPlan<POOLS>>,
    arena_bytes: usize,
}

impl PlanAt {
    /// `plan` where it lies.
    fn of(plan: &Plan) -> Self {
        Self {
            table: NonNull::from(&plan.table),
            arena_bytes: plan.arena_bytes(),
        }
    }
}

/// Every pool, laid out over one memory: the payload arena's control first, then one table of
/// chunks, a class for each pool in the order of [`LAID`], each pool's marks before its slots, a
/// bit for each slot set while the slot is out ([`mark`]), and the payload arena's blocks last,
/// past the region's tail: the first block a program takes and the first clock it registers, each
/// the first write of a large place, share a page. A
/// free slot links the next free one through its first bytes, written when the pools are laid over
/// memory not said zero; the arena writes its control and none of its blocks. The memory is lent:
/// the context the pools lie in holds it and gives it back ([`Context`]).
pub(crate) struct Pools {
    table: ChunkTable<POOLS>,
    /// The payload memory, after the table's slots; `None` where the plan states no payload bytes
    /// or too few for the arena's control and one block.
    arena: Option<PayloadArena>,
    /// The bytes of the arena's span the plan states, its control among them: what the doors report
    /// the arena against and admit an open's statement of it by.
    arena_bytes: usize,
    /// How far the arena's blocks are committed ([`Reserved::lay_late`]).
    #[cfg(wz_pools_late)]
    arena_late: LateRows,
    #[cfg(any(test, feature = "object-pool"))]
    counts: [ClassCount; CLASSES + 1],
    /// What each pool has done, the same counts as [`Self::counts`] kept pool by pool, so a
    /// report names the kind that holds or was refused a slot and not only its class.
    #[cfg(any(test, feature = "object-pool"))]
    by_pool: [ClassCount; POOLS],
    /// The process's instruments this region opened over its tail, and the token that lets them
    /// go, which the region does before its memory goes (`event-ring`, `clock-source`). `None`
    /// where they were open already, by another ABI of the process, and this region's tail is not
    /// theirs.
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    instruments: Option<(&'static Instruments, Opened)>,
}

impl Pools {
    /// Open `instruments` over the region's tail, `tail` laid past the `pools` bytes from `base`
    /// that end where the table does ([`Plan::front`]): the slots of the process's event log and
    /// the places of its registry of clocks, carved from the region the first object reserved, over
    /// memory said `zeroed` or not. Open already, by another ABI of the process, they are used as
    /// they are and the tail is left alone.
    ///
    /// # Safety
    /// The region's memory from `base` holds the `pools` bytes and the tail after them
    /// ([`Tail::placed`]), the tail used by nothing else while the pools live, and zero where
    /// `zeroed` says so.
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    unsafe fn open_instruments(
        &mut self,
        instruments: &'static Instruments,
        base: NonNull<u8>,
        pools: usize,
        tail: Tail,
        zeroed: bool,
    ) {
        let Ok((at, end)) = tail.placed(pools) else {
            return;
        };
        // SAFETY: the caller's: `at` lies inside the region's memory, before its end.
        let block = unsafe { base.add(at) };
        // SAFETY: the caller's: the tail's bytes are the region's, unused but by the instruments,
        // and zero where `zeroed` says the memory is.
        let opened = unsafe { instruments.open(block, end.saturating_sub(at), zeroed, tail.slots) };
        // Any refusal leaves them as they were: open by another ABI, which this one then uses, or
        // a tail the reservation sized for this very opening, which no refusal can name.
        self.instruments = opened.ok().map(|opened| (instruments, opened));
    }

    /// Let the process's instruments this region opened go: the doors are refused from here on,
    /// and none is in when this returns, so the tail may go with the region once what the release
    /// let go of has.
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    fn let_go_of_instruments(&mut self) -> Option<Released> {
        let (instruments, opened) = self.instruments.take()?;
        // Refused only for a token of another opening, which a region's own is not.
        instruments.release(opened).ok()
    }

    /// Lay the pools at `at` over the memory at `base` by `plan`, the table its classes lay and the
    /// bytes of its payload arena: the arena's control, then the table, every slot free: none of
    /// them written over memory said `zeroed`, one link in each and the marks over any other; and
    /// the arena's blocks `tail` bytes past the table, none of them written. Of the pools themselves only
    /// where the table and the arena lie is written: what they keep of each kind, its free list
    /// and its counts, is zero while nothing was taken of it. A plan not checked
    /// ([`Plan::checked`]) lays pools of no slot.
    ///
    /// # Safety
    /// `at` is a place for the pools, all of its bytes zero, and the table's plan stands, unwritten,
    /// as long as they do. `base` is aligned to `SLOT_ALIGN` and `tail` a multiple of it;
    /// the plan's bytes from `base`, those of the blocks `tail` further on, are writable and used
    /// by nothing else while the pools live, and zero where `zeroed` says so.
    unsafe fn lay(at: *mut Self, base: NonNull<u8>, plan: PlanAt, tail: usize, zeroed: bool) {
        let PlanAt {
            table: plan,
            arena_bytes,
        } = plan;
        let control = arena_control(arena_bytes);
        // SAFETY: the caller's: the control's bytes start the plan's bytes from `base`.
        let table = unsafe { base.add(control) };
        // SAFETY: the caller's: the plan stands; its bytes from `base` are the pools' alone: the
        // control's, the table's span on a slot's alignment and, past the tail, the arena's blocks.
        // The table's links are written below where the bytes are not zero.
        unsafe {
            ChunkTable::lay(core::ptr::addr_of_mut!((*at).table), table, plan);
            let arena = (control != 0)
                .then(|| {
                    PayloadArena::new(
                        base,
                        table.add(plan.as_ref().bytes().saturating_add(tail)),
                        arena_bytes.saturating_sub(control),
                    )
                })
                .flatten();
            core::ptr::addr_of_mut!((*at).arena).write(arena);
            core::ptr::addr_of_mut!((*at).arena_bytes).write(arena_bytes);
            #[cfg(any(feature = "event-ring", feature = "clock-source"))]
            core::ptr::addr_of_mut!((*at).instruments).write(None);
        }
        if !zeroed {
            // SAFETY: laid just now: every field was written above or is of zero bytes, the counts
            // of nothing taken.
            let pools = unsafe { &mut *at };
            pools.table.clear_links();
            for pool in 0..POOLS {
                if let Some(marks) = pools.marks_of(pool) {
                    let bytes = mark_bytes(pools.table.capacity(pool));
                    // SAFETY: the caller's: the pool's marks lie among the plan's bytes from
                    // `base`, the pools' alone, and no slot is out.
                    unsafe { marks.write_bytes(0, bytes) };
                }
            }
        }
    }

    /// Commit the first `kept` bytes of the arena's blocks, `at` bytes into the block `walk` commits,
    /// the rest as a take needs them ([`Self::take_waiting`]): `false` when the system has no page
    /// for them.
    ///
    /// # Safety
    /// The pools were laid over that block, which reads zero once committed and stands with its
    /// account as long as they do, the table's columns were walked before, and the arena handed out no block.
    #[cfg(wz_pools_late)]
    unsafe fn commit_arena(&mut self, at: usize, kept: usize, walk: &mut OpenCommit) -> bool {
        let room = self.arena_area();
        let Some(arena) = self.arena.as_mut() else {
            return true;
        };
        // SAFETY: the caller's: the blocks are one column of bytes past the table's.
        let Some(late) = (unsafe { walk.column(at, 1, room, kept) }) else {
            return false;
        };
        // SAFETY: the column is the arena's blocks, none of them reached.
        unsafe { arena.end_at_committed((arena.area(), room), &late) };
        self.arena_late = late;
        true
    }

    /// The first byte of the marks of `pool`'s slots ([`marks_in`]).
    fn marks_of(&self, pool: usize) -> Option<NonNull<u8>> {
        marks_in(&self.table, pool)
    }

    /// The pools of `plan` made aside over the memory at `base`, every slot free ([`Self::lay`]).
    ///
    /// # Safety
    /// As [`Self::lay`], but for the pools' own place: `plan` outlives them.
    #[cfg(test)]
    unsafe fn over(base: NonNull<u8>, plan: &Plan, zeroed: bool) -> Self {
        let mut pools = core::mem::MaybeUninit::<Self>::zeroed();
        // SAFETY: the caller's; the place is zero, and what the lay leaves so is a value of its
        // type.
        unsafe {
            Self::lay(pools.as_mut_ptr(), base, PlanAt::of(plan), 0, zeroed);
            pools.assume_init()
        }
    }

    /// A free slot of the pool of `kind` for an object whose slot takes `size` bytes, or `None`
    /// when it has none, either counted where the pools are reported ([`Self::counted`]). Only
    /// that pool is asked: a slot of another kind's pool is never taken, so each kind holds what
    /// was stated for it and no more. A slot given back is taken before an untouched one, and the
    /// untouched ones go lowest first.
    fn take(&mut self, kind: Kind, size: usize) -> Option<NonNull<u8>> {
        let pool = kind as usize;
        debug_assert!(
            self.table.capacity(pool) == 0 || size <= self.table.size(pool),
            "an object is taken from the pool of its own kind, whose slots hold it"
        );
        let slot = self.slot_out(pool);
        self.counted(Some(pool), self.table.size(pool), slot)
    }

    /// A free slot of `pool`, marked as out.
    #[inline(always)]
    fn slot_out(&mut self, pool: usize) -> Option<NonNull<u8>> {
        let marks = self.marks_of(pool);
        self.table
            .take_place(pool)
            .zip(marks)
            .map(|((at, slot), marks)| {
                // SAFETY: slot `at` of the pool these marks are of.
                unsafe { mark(marks, at) };
                slot
            })
    }

    /// [`Self::take`] for a taker that has another place to go to: a pool with no free slot
    /// refuses it nothing, so no refusal is counted.
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "os-host",
        any(unix, windows)
    ))]
    fn take_unrefused(&mut self, kind: Kind) -> Option<NonNull<u8>> {
        let pool = kind as usize;
        let slot = self.slot_out(pool)?;
        self.counted(Some(pool), self.table.size(pool), Some(slot))
    }

    /// A block of at least `bytes` bytes from the payload arena, and the bytes it has; `None`
    /// exactly when no free block holds them. Either is counted in the arena's pool
    /// ([`Self::payload_counted`]). Its head's second word carries `holder`'s bits
    /// ([`wz_heap::tlsf::Tlsf::take_holding`]).
    fn take_payload(&mut self, bytes: usize, holder: usize) -> Option<(NonNull<u8>, usize)> {
        let taken = self
            .arena
            .as_mut()
            .and_then(|arena| arena.take_holding(bytes, holder));
        #[cfg(wz_pools_late)]
        let taken = match taken {
            None if self.arena_late.waiting() != 0 => self.take_waiting(bytes, holder),
            taken => taken,
        };
        self.payload_counted(taken.map(|(_, size)| size));
        taken
    }

    /// The bytes of the arena's blocks, committed or not: its span less its control, in whole
    /// granules.
    #[cfg(any(test, feature = "object-pool", wz_pools_late))]
    fn arena_area(&self) -> usize {
        let area = self
            .arena_bytes
            .saturating_sub(arena_control(self.arena_bytes));
        area.saturating_sub(area % wz_heap::tlsf::GRANULE)
    }

    /// [`Self::take_payload`] where no block committed holds the bytes: the pages one past them
    /// needs are committed here; `None` where the arena has no room for it or the system no page.
    #[cfg(wz_pools_late)]
    #[cold]
    #[inline(never)]
    fn take_waiting(&mut self, bytes: usize, holder: usize) -> Option<(NonNull<u8>, usize)> {
        let room = self.arena_area();
        let arena = self.arena.as_mut()?;
        let column = (arena.area(), room);
        // SAFETY: the column is the arena's blocks, which start on a granule, so at its first
        // block; what is kept of it is its own walk's answer ([`Reserved::lay_late`]) and what
        // this left, and the pools are reached by one holder at a time.
        unsafe { arena.take_reaching(bytes, holder, column, &mut self.arena_late) }
    }

    /// Count a payload's take of a block of `taken` bytes, or a refusal for none, in the pool of
    /// the arena alone and in bytes: the size classes report the kinds' slots.
    #[cfg(any(test, feature = "object-pool"))]
    fn payload_counted(&mut self, taken: Option<usize>) {
        let Some(count) = self.by_pool.get_mut(PAYLOAD_POOL) else {
            return;
        };
        match taken {
            Some(bytes) => {
                count.in_use = count.in_use.saturating_add(bytes);
                count.high_water = count.high_water.max(count.in_use);
            }
            None => count.refused = count.refused.saturating_add(1),
        }
    }

    /// Nothing, in a library that keeps no count.
    #[cfg(not(any(test, feature = "object-pool")))]
    #[inline(always)]
    fn payload_counted(&mut self, _taken: Option<usize>) {}

    /// The pools' slots of `pool`: the payload arena's the bytes the plan stated.
    fn slots_of(&self, pool: usize) -> usize {
        if pool == PAYLOAD_POOL {
            self.arena_bytes
        } else {
            self.table.capacity(pool)
        }
    }

    /// Count a take from `pool`, of slots of `size` bytes, in that pool and in its class: one
    /// more in use, or one more refused for a `slot` of none. A refusal no pool's slots would
    /// have held names no pool and is counted in the class of its bytes alone. Out of line: every
    /// object's take ends here.
    #[cfg(any(test, feature = "object-pool"))]
    #[inline(never)]
    fn counted(
        &mut self,
        pool: Option<usize>,
        size: usize,
        slot: Option<NonNull<u8>>,
    ) -> Option<NonNull<u8>> {
        let by_pool = pool.and_then(|pool| self.by_pool.get_mut(pool));
        let by_class = self.counts.get_mut(count_of(size));
        for count in [by_pool, by_class].into_iter().flatten() {
            match slot {
                Some(_) => {
                    count.in_use = count.in_use.saturating_add(1);
                    count.high_water = count.high_water.max(count.in_use);
                }
                None => count.refused = count.refused.saturating_add(1),
            }
        }
        slot
    }

    /// A take as it was made, in a library that keeps no count (`ClassCount`): the take and the
    /// refusal write nothing more than the pool's own list.
    #[cfg(not(any(test, feature = "object-pool")))]
    #[inline(always)]
    fn counted(
        &mut self,
        _pool: Option<usize>,
        _size: usize,
        slot: Option<NonNull<u8>>,
    ) -> Option<NonNull<u8>> {
        slot
    }

    /// Whether `place` lies in the memory of the pools, their slots or their arena.
    #[cfg(any(test, feature = "config-document"))]
    fn lies_in(&self, place: NonNull<u8>) -> bool {
        (place.as_ptr() as usize).wrapping_sub(self.table.base().as_ptr() as usize)
            < self.table.bytes()
            || self.lies_in_payloads(place)
    }

    /// Whether `place` lies in the pool of `kind`.
    #[cfg(all(feature = "query", not(feature = "multi-thread")))]
    fn lies_in_pool_of(&self, kind: Kind, place: NonNull<u8>) -> bool {
        let pool = kind as usize;
        let bytes = self
            .table
            .size(pool)
            .saturating_mul(self.table.capacity(pool));
        self.table.class_start(pool).is_some_and(|start| {
            (place.as_ptr() as usize).wrapping_sub(start.as_ptr() as usize) < bytes
        })
    }

    /// Whether `place` lies in the payload arena.
    #[cfg(any(test, feature = "config-document"))]
    fn lies_in_payloads(&self, place: NonNull<u8>) -> bool {
        self.arena.as_ref().is_some_and(|arena| arena.holds(place))
    }

    /// Give `place` back to the pool or the arena it lies in; `false` when it lies in none of them.
    /// A place in the pools that is no slot's start is theirs all the same, so it is never handed to
    /// the heap, and changes nothing; nor does a slot that is not out, as a handle copied and
    /// dropped twice gives it back ([`unmark`]).
    fn give_back(&mut self, place: NonNull<u8>) -> bool {
        let at = (place.as_ptr() as usize).wrapping_sub(self.table.base().as_ptr() as usize);
        if at >= self.table.bytes() {
            return self.give_back_payload(place);
        }
        // A place of the pools that is no slot's start, or of a slot that is not out, is refused
        // and changes nothing; only a build that counts the slots in use reads the kind.
        let given = self.table.give_place(place, |table, pool, at| {
            // SAFETY: slot `at` of the pool these marks are of.
            marks_in(table, pool).is_some_and(|marks| unsafe { unmark(marks, at) })
        });
        #[cfg(not(any(test, feature = "object-pool")))]
        let _ = given;
        #[cfg(any(test, feature = "object-pool"))]
        if let Some(kind) = given {
            let size = self.table.size(kind);
            let by_pool = self.by_pool.get_mut(kind);
            let by_class = self.counts.get_mut(count_of(size));
            for count in [by_pool, by_class].into_iter().flatten() {
                count.in_use = count.in_use.saturating_sub(1);
            }
        }
        true
    }

    /// Give `place` back to the payload arena; `false` when it lies outside it. A place of the
    /// arena that is no held block's start (a block given back already) is refused by the arena and
    /// changes nothing.
    fn give_back_payload(&mut self, place: NonNull<u8>) -> bool {
        let Some(arena) = self.arena.as_mut().filter(|arena| arena.holds(place)) else {
            return false;
        };
        // SAFETY: a place of the arena is the start of a block it handed out, which its holder
        // gives back once, or of one it gave back already, which it refuses: no holder hands it any
        // other address of the arena.
        let given = unsafe { arena.give(place) };
        #[cfg(not(any(test, feature = "object-pool")))]
        let _ = given;
        #[cfg(any(test, feature = "object-pool"))]
        if let Some((bytes, count)) = given.zip(self.by_pool.get_mut(PAYLOAD_POOL)) {
            count.in_use = count.in_use.saturating_sub(bytes);
        }
        true
    }

    /// Each held value `asked` states more of than these pools hold, with the count stated and the
    /// slots of its pool.
    fn held_past<'p>(
        &'p self,
        asked: &'p Held,
    ) -> impl Iterator<Item = (&'static HeldRow, usize, usize)> + 'p {
        const ROWS: &[HeldRow; HELD] = &HELD_ROWS;
        ROWS.iter().zip(asked.0).filter_map(|(row, count)| {
            let slots = (row.pool < POOLS).then(|| self.slots_of(row.pool))?;
            (count > slots).then_some((row, count, slots))
        })
    }

    /// Admit an open whose config states `asked`: these pools hold at least as many of each held
    /// value, each read in the one pool that holds it, a value the build has no pool of held by
    /// none. One past them is refused ([`OpenRefusal::PastCounts`]) and counted in the class of
    /// the pool that holds too few, as a take that finds it full is ([`Self::counted`]).
    fn admit(&mut self, asked: &Held) -> Result<(), OpenRefusal> {
        let short = self.held_past(asked).next();
        let Some((row, ..)) = short else {
            return Ok(());
        };
        if row.pool == PAYLOAD_POOL {
            self.payload_counted(None);
        } else {
            let (pool, size) = (row.pool, self.table.size(row.pool));
            self.counted(Some(pool), size, None);
        }
        Err(OpenRefusal::PastCounts)
    }

    /// How many objects the pools hold now, and one more while the payload arena holds any block.
    #[cfg(any(test, feature = "object-pool"))]
    fn held(&self) -> usize {
        let payloads = self
            .arena
            .as_ref()
            .is_some_and(|arena| arena.free_bytes() != arena.area_bytes());
        self.counts
            .iter()
            .map(|count| count.in_use)
            .fold(usize::from(payloads), usize::saturating_add)
    }

    /// The bytes of the slots of the pool at `pool`, or of the payload arena's blocks, reserved and
    /// not committed yet.
    #[cfg(any(test, feature = "object-pool"))]
    fn waiting_in(&self, _pool: usize) -> usize {
        #[cfg(wz_pools_late)]
        {
            if _pool == PAYLOAD_POOL {
                self.arena_late.waiting()
            } else {
                self.table.waiting_in(_pool)
            }
        }
        #[cfg(not(wz_pools_late))]
        {
            0
        }
    }

    /// The pool at `pool` among the pools (a kind's number) alone: its slots' size, its slots and
    /// their bytes, and its own counts.
    #[cfg(any(test, feature = "object-pool"))]
    fn pool_report(&self, pool: usize) -> ClassReport {
        let count = self.by_pool.get(pool).copied().unwrap_or_default();
        let (slots, size) = (self.slots_of(pool), self.table.size(pool));
        ClassReport {
            slot_bytes: size,
            slots,
            bytes: slots.saturating_mul(size),
            committed: slots
                .saturating_mul(size)
                .saturating_sub(self.waiting_in(pool)),
            in_use: count.in_use,
            high_water: count.high_water,
            refused: count.refused,
            largest_free: 0,
        }
    }

    /// The payload arena, in bytes: the bytes reserved for it, its control among them, and how many
    /// of them are committed, the bytes its blocks hold now and at most, the takes it refused and
    /// its largest free block, the pages that block waits for among it.
    #[cfg(any(test, feature = "object-pool"))]
    fn payload_report(&mut self) -> ClassReport {
        let count = self.by_pool.get(PAYLOAD_POOL).copied().unwrap_or_default();
        let area = self.arena_area();
        ClassReport {
            slot_bytes: 1,
            slots: self.arena_bytes,
            bytes: self.arena_bytes,
            committed: self
                .arena_bytes
                .saturating_sub(self.waiting_in(PAYLOAD_POOL)),
            in_use: count.in_use,
            high_water: count.high_water,
            refused: count.refused,
            largest_free: self.arena.as_mut().map_or(0, |arena| {
                arena
                    .largest_free()
                    .max(area.saturating_sub(arena.reached_bytes()))
            }),
        }
    }

    /// The pools of size class `class` together.
    #[cfg(any(test, feature = "object-pool"))]
    fn report(&self, class: usize) -> ClassReport {
        let count = self.counts.get(class).copied().unwrap_or_default();
        let pools = || {
            (0..POOLS)
                .filter(|&pool| pool != PAYLOAD_POOL)
                .map(|pool| (self.slots_of(pool), self.table.size(pool), pool))
                .filter(move |&(_, size, _)| count_of(size) == class)
        };
        let bytes: usize = pools()
            .map(|(slots, size, _)| slots.saturating_mul(size))
            .sum();
        let waiting: usize = pools().map(|(_, _, pool)| self.waiting_in(pool)).sum();
        ClassReport {
            slot_bytes: slot_bytes(class),
            slots: pools().map(|(slots, _, _)| slots).sum(),
            bytes,
            committed: bytes.saturating_sub(waiting),
            in_use: count.in_use,
            high_water: count.high_water,
            refused: count.refused,
            largest_free: 0,
        }
    }
}

/// Pools let go of the instruments they opened over their region's tail before the context they
/// lie in gives the region's memory back ([`Context::let_go`]): none of their doors is in when the
/// memory goes. A release let go of them before ([`Reserved::decide_release`]), so what comes here
/// with them open is an image being unloaded, which calls none of the drops the program registered
/// ([`let_go_at_unload`]).
#[cfg(any(feature = "event-ring", feature = "clock-source"))]
impl Drop for Pools {
    fn drop(&mut self) {
        if let Some(released) = self.let_go_of_instruments() {
            released.abandon();
        }
    }
}

/// The library's context: what the library holds for the whole process that no session owns,
/// laid at the head of the one block it lies in with its pools after it ([`HEAD`]), so that the
/// process holds no more of it than a pointer ([`RESERVED`]). The block is the one the first
/// object reserves ([`Reserved::region`]) or one a program hands over (`object-pool-region`),
/// and the context gives it back as its origin says ([`Self::let_go`]).
///
/// The places of the log's records lie at the region's end and not here ([`region_end`]): so the
/// head lies beside the first slots, on one page of a host's, and no page lies between them for
/// records no one wrote.
struct Context {
    /// Where the block came from, and so what letting it go does with it.
    origin: Origin,
    pools: Pools,
    /// The table of a plan a program's counts made ([`Reserved::lay_stated`]), which the pools read
    /// as long as they live; not written where they are the build's, whose plan is the image's.
    #[cfg(any(test, feature = "object-pool"))]
    stated: core::mem::MaybeUninit<ChunkPlan<POOLS>>,
    /// The account of the block's pages, where its memory commits them in parts ([`Origin::Late`]),
    /// which each pool commits its next slots by.
    #[cfg(wz_pools_late)]
    late: Option<LateBlock>,
    /// The library's own log, which a sink the program sets is handed (`log-sink`).
    #[cfg(feature = "log-sink")]
    log: crate::log_sink::Log,
    /// The C locale the advanced publisher's cache reads a time's number in ([`c_reader`]),
    /// made as the context is laid so that no read after the open makes it: `None` where the C
    /// library could not make it, and a number is then read as none.
    #[cfg(all(feature = "advanced", feature = "os-host", any(unix, windows)))]
    c_locale: Option<crate::os::CLocale>,
}

impl Context {
    /// Let the context at `context` go: its pools first, then the block it heads, given back as
    /// its origin says.
    ///
    /// # Safety
    /// `context` heads a block laid by [`Reserved::lay`] that no reservation holds any longer,
    /// and nothing uses the block after.
    unsafe fn let_go(context: NonNull<Self>) {
        // A document kept in a config's slot goes with the slots. Another context reserved meanwhile
        // lies elsewhere, and what it keeps is at most read again.
        #[cfg(feature = "config-document")]
        crate::config::forget_kept_document();
        // SAFETY: the caller's: a laid context, read before it is dropped.
        let origin = unsafe { context.as_ref().origin };
        // SAFETY: the caller's: the context is dropped once, where it lies.
        unsafe { context.as_ptr().drop_in_place() };
        // SAFETY: the caller's: the block the context headed, which nothing uses after.
        unsafe { origin.free(context.cast()) }
    }

    /// The log of the context at `context`.
    #[cfg(feature = "log-sink")]
    fn log(context: NonNull<Self>) -> NonNull<crate::log_sink::Log> {
        // SAFETY: a field of the context, so inside it and not null.
        unsafe { NonNull::new_unchecked(core::ptr::addr_of_mut!((*context.as_ptr()).log)) }
    }
}

/// The bytes the context takes at the head of its block: the pools' slots follow it on a slot's
/// alignment.
const HEAD: usize = size_of::<Context>().next_multiple_of(SLOT_ALIGN);

// The block lies on a slot's alignment, which holds the context's own.
const _: () = assert!(align_of::<Context>() <= SLOT_ALIGN);

/// The memory a test's region is reserved from: a block of the bytes it is asked, aligned to a
/// slot, and the origin that lets it go, or `None` when it has none.
#[cfg(test)]
type RegionMemory = fn(usize) -> Option<(NonNull<u8>, Origin)>;

/// The library's context, reserved once ([`Self::region`]), or none before the first object and
/// after a program's door gave it up (`release`): a pointer to the block it heads, which the
/// reservation holds and lets go of when it is dropped.
struct Reserved {
    context: Option<NonNull<Context>>,
    /// The instruments a test's region opens over its tail, its own rather than the process's.
    #[cfg(all(test, any(feature = "event-ring", feature = "clock-source")))]
    instruments: &'static Instruments,
    /// The memory a test's region is reserved from.
    #[cfg(test)]
    memory: RegionMemory,
    /// What reaches a test's context's log, its own rather than the process's.
    #[cfg(all(test, feature = "log-sink"))]
    attached: &'static crate::log_sink::Attached,
    /// The slots of each pool a test's region commits as it is laid.
    #[cfg(all(test, wz_pools_late))]
    kept: usize,
    /// The bytes of the payload arena's blocks it commits then.
    #[cfg(all(test, wz_pools_late))]
    kept_payload: usize,
}

impl Reserved {
    /// None reserved, its region to be reserved from the build's memory ([`build_memory`]) and
    /// to open the process's instruments.
    const NONE: Self = Self {
        context: None,
        #[cfg(all(test, any(feature = "event-ring", feature = "clock-source")))]
        instruments: &wz_node_time::instruments::PROCESS,
        #[cfg(test)]
        memory: build_memory,
        #[cfg(all(test, feature = "log-sink"))]
        attached: &crate::log_sink::ATTACHED,
        #[cfg(all(test, wz_pools_late))]
        kept: KEPT_SLOTS,
        #[cfg(all(test, wz_pools_late))]
        kept_payload: KEPT_PAYLOAD,
    };

    /// None reserved, its region to open instruments of its own rather than the process's: a
    /// test's, which the process's region and the other tests' never meet.
    #[cfg(test)]
    fn apart() -> Self {
        Self::apart_from(build_memory)
    }

    /// [`Self::apart`], its region to be reserved from `memory`.
    #[cfg(test)]
    fn apart_from(memory: RegionMemory) -> Self {
        Self {
            context: None,
            #[cfg(any(feature = "event-ring", feature = "clock-source"))]
            instruments: alloc::boxed::Box::leak(alloc::boxed::Box::new(Instruments::new())),
            memory,
            #[cfg(feature = "log-sink")]
            attached: alloc::boxed::Box::leak(alloc::boxed::Box::new(
                crate::log_sink::Attached::new(),
            )),
            #[cfg(wz_pools_late)]
            kept: KEPT_SLOTS,
            #[cfg(wz_pools_late)]
            kept_payload: KEPT_PAYLOAD,
        }
    }

    /// What reaches the log of the context held: the process's, or a test's own.
    #[cfg(feature = "log-sink")]
    fn attached(&self) -> &'static crate::log_sink::Attached {
        #[cfg(test)]
        {
            self.attached
        }
        #[cfg(not(test))]
        {
            &crate::log_sink::ATTACHED
        }
    }

    /// Make the log of the context the one the threads that write and deliver records reach
    /// (`crate::log_sink::Attached`), the context reserved here when none is ([`Self::region`]):
    /// `false` when none could be, and the next asking asks again.
    #[cfg(feature = "log-sink")]
    fn attach_log(&mut self) -> bool {
        if self.region().is_none() {
            return false;
        }
        let Some(context) = self.context else {
            return false;
        };
        self.attached().publish(Context::log(context));
        true
    }

    /// Whether the context held is let go of, under its lock: kept while an object is held in its
    /// pools or `rows` keeps the count of sessions, else taken, its log taken away first
    /// (`log-sink`) and reached again when `rows` keeps it. `held` is the log held still
    /// (`crate::log_sink::Attached::still`), which must be the one reached.
    #[cfg(feature = "object-pool")]
    fn decide_release(
        &mut self,
        #[cfg(feature = "log-sink")] held: Option<NonNull<crate::log_sink::Log>>,
        rows: &mut Option<impl FnOnce() -> bool>,
    ) -> Decided {
        #[cfg(feature = "log-sink")]
        if self.attached().reached() != held {
            return Decided::Moved;
        }
        if self.pools().is_some_and(|pools| pools.held() > 0) {
            return Decided::Kept;
        }
        if self.context.is_none() {
            return Decided::Released(Taken::default());
        }
        #[cfg(feature = "log-sink")]
        let taken = self.attached().take();
        if !rows.take().is_some_and(|rows| rows()) {
            #[cfg(feature = "log-sink")]
            if let Some(log) = taken {
                self.attached().publish(log);
            }
            return Decided::Kept;
        }
        Decided::Released(Taken {
            // Under the lock: an object that reserves the next region after it finds the
            // instruments released, and opens them over its own tail.
            #[cfg(any(feature = "event-ring", feature = "clock-source"))]
            instruments: self.pools_mut().and_then(Pools::let_go_of_instruments),
            context: self.context.take(),
            #[cfg(feature = "log-sink")]
            reached: taken.is_some(),
        })
    }

    /// The instruments a region opens over its tail: the process's, or a test's own.
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    fn instruments(&self) -> &'static Instruments {
        #[cfg(test)]
        {
            self.instruments
        }
        #[cfg(not(test))]
        {
            &wz_node_time::instruments::PROCESS
        }
    }

    /// The pools of the context held, or `None`.
    #[cfg(any(
        test,
        feature = "object-pool",
        feature = "config-document",
        all(feature = "query", not(feature = "multi-thread"))
    ))]
    fn pools(&self) -> Option<&Pools> {
        let context = self.context?;
        // SAFETY: a context held is laid and lives until it is taken from here, and is reached
        // only through the reservation, under the lock it is held behind.
        Some(unsafe { &(*context.as_ptr()).pools })
    }

    /// The C locale of the context, the region reserved first when none is ([`Self::region`]):
    /// `None` when no region could be reserved or its locale could not be made.
    #[cfg(all(feature = "advanced", feature = "os-host", any(unix, windows)))]
    fn c_locale(&mut self) -> Option<&crate::os::CLocale> {
        self.region()?;
        let context = self.context?;
        // SAFETY: as `pools`.
        unsafe { (*context.as_ptr()).c_locale.as_ref() }
    }

    /// Where the block of the context held came from, or `None`.
    #[cfg(test)]
    fn origin(&self) -> Option<Origin> {
        let context = self.context?;
        // SAFETY: as `pools`.
        Some(unsafe { context.as_ref().origin })
    }

    /// [`Self::pools`], to take from and give back to.
    fn pools_mut(&mut self) -> Option<&mut Pools> {
        let context = self.context?;
        // SAFETY: as `pools`, and `&mut self` is the one way to the context.
        Some(unsafe { &mut (*context.as_ptr()).pools })
    }

    /// The region, reserved here from [`first_plan`] in one block of the build's memory
    /// ([`build_memory`]) when none is; `None` when that memory has none to give, and the next
    /// asking asks again. One body for every caller: an object's take, a payload block's and an
    /// open's judgement.
    #[inline(never)]
    fn region(&mut self) -> Option<&mut Pools> {
        #[cfg(not(test))]
        let memory = build_memory;
        #[cfg(test)]
        let memory = self.memory;
        self.region_from(memory)
    }

    /// [`Self::region`], reserved when none is from `memory`, which gives a block of the bytes it
    /// is asked, aligned to a slot, and the origin that lets it go, or `None` when it has none.
    fn region_from(
        &mut self,
        memory: impl FnOnce(usize) -> Option<(NonNull<u8>, Origin)>,
    ) -> Option<&mut Pools> {
        if self.context.is_none() {
            let plan = first_plan()?;
            let tail = Tail::taken();
            let (block, origin) = region_bytes(plan, tail).ok().and_then(memory)?;
            #[cfg(wz_pools_late)]
            if let Origin::Late(_, layout, door) = origin {
                // SAFETY: the block is the origin's, of the region's bytes, which `plan` and `tail`
                // sized, its pages the door's to commit and none used yet.
                return unsafe { self.lay_late(block, plan, tail, (origin, layout.size(), door)) }
                    .then(|| self.pools_mut())
                    .flatten();
            }
            // SAFETY: no context is held; the block is the origin's, of the region's bytes, aligned
            // to the slot, and no one else's.
            unsafe { self.lay(block, plan, tail, origin) };
        }
        self.pools_mut()
    }

    /// [`Self::lay`] by a plan a program's counts made, which its caller keeps no longer than the
    /// call: the table the pools read it by is kept in the context.
    ///
    /// # Safety
    /// As [`Self::lay`].
    #[cfg(any(test, feature = "object-pool"))]
    unsafe fn lay_stated(&mut self, block: NonNull<u8>, plan: &Plan, tail: Tail, origin: Origin) {
        if self.context.is_some() {
            return;
        }
        // SAFETY: the caller's: the block's head is a context's place, no one else's; its field is
        // inside it and not null, and nothing but the pools laid here reads it.
        unsafe {
            let kept = core::ptr::addr_of_mut!((*block.cast::<Context>().as_ptr()).stated);
            (*kept).write(plan.table);
            let kept = PlanAt {
                table: NonNull::new_unchecked(kept.cast()),
                ..PlanAt::of(plan)
            };
            self.lay_by(block, (plan, kept), tail, origin);
        }
    }

    /// Lay the context over the block at `block`, `plan`'s pools after its head ([`HEAD`]) with
    /// `tail` before their payload blocks, and hold it: laid where it lies rather than made aside
    /// and copied in, as what it holds is too large to be laid aside. The tail opens the process's
    /// instruments (`event-ring`, `clock-source`).
    ///
    /// # Safety
    /// `block` is aligned to `SLOT_ALIGN` and holds [`region_bytes`] of `plan` and `tail`,
    /// writable and used by nothing else until the context is let go, and zero where `origin`
    /// says so; `origin` says where it came from.
    unsafe fn lay(&mut self, block: NonNull<u8>, plan: &'static Plan, tail: Tail, origin: Origin) {
        // SAFETY: the caller's; the plan stands for good.
        unsafe { self.lay_by(block, (plan, PlanAt::of(plan)), tail, origin) }
    }

    /// [`Self::lay`], the pools reading the plan at `kept` while they live.
    ///
    /// # Safety
    /// As [`Self::lay`]; `kept` is `plan` where it stands as long as the context, and lies in no
    /// field of it but [`Context::stated`].
    unsafe fn lay_by(
        &mut self,
        block: NonNull<u8>,
        (plan, kept): (&Plan, PlanAt),
        tail: Tail,
        origin: Origin,
    ) {
        // A context held is kept and the block left to the caller: one region at a time.
        let None = self.context else {
            return;
        };
        // The caller's bytes are this sum's, so there is one.
        #[cfg(feature = "log-sink")]
        let Ok((places, _)) = region_end(plan, tail) else {
            return;
        };
        let context = block.cast::<Context>();
        let zeroed = origin.zeroed();
        let at = context.as_ptr();
        // SAFETY: the caller's: the block's head is writable, aligned for a context (`HEAD`'s
        // assertion), and no one else's. Laid field by field, as the log is too large to be made
        // aside and copied in, and the pools' zero bytes written only where the block's are not.
        unsafe {
            core::ptr::addr_of_mut!((*at).origin).write(origin);
            if !zeroed {
                core::ptr::addr_of_mut!((*at).pools).write_bytes(0, 1);
            }
            #[cfg(wz_pools_late)]
            core::ptr::addr_of_mut!((*at).late).write(None);
            #[cfg(all(feature = "advanced", feature = "os-host", any(unix, windows)))]
            core::ptr::addr_of_mut!((*at).c_locale).write(crate::os::CLocale::made());
        }
        #[cfg(feature = "log-sink")]
        {
            // SAFETY: the caller's: the log lies in the head and its places at the region's end,
            // aligned as they are placed, zero where `origin` says so.
            unsafe {
                crate::log_sink::Log::lay(Context::log(context), block.add(places).cast(), zeroed)
            };
        }
        // SAFETY: the caller's: the pools' bytes follow the head inside the block.
        let base = unsafe { block.add(HEAD) };
        // The caller's bytes hold the tail, so it has a place.
        let past = tail.bytes(plan).unwrap_or(0);
        // SAFETY: the caller's: `base` is on a slot's alignment, as `HEAD` is a multiple of it,
        // and the plan's bytes from it, its blocks past the tail, are the block's; the pools' own
        // bytes are zero, as given or as written above.
        unsafe {
            Pools::lay(
                core::ptr::addr_of_mut!((*at).pools),
                base,
                kept,
                past,
                zeroed,
            )
        };
        #[cfg(any(feature = "event-ring", feature = "clock-source"))]
        // SAFETY: laid just now, and reached by nothing else; the caller's: the tail's bytes follow
        // the table's inside the block.
        unsafe {
            let pools = &mut (*at).pools;
            pools.open_instruments(self.instruments(), base, plan.front(), tail, zeroed);
        }
        self.context = Some(context);
    }

    /// [`Self::lay`] over a block whose pages `door` commits, `bytes` of them: the head, the tail
    /// and the guaranteed slots of each pool are committed here, the rest as a pool's slots are first
    /// taken. `false`, the block given back whole and no context held, when the system has no page
    /// for one of them.
    ///
    /// # Safety
    /// As [`Self::lay`]'s, the block's bytes readable and writable once the door has answered for
    /// them, and no context is held.
    #[cfg(wz_pools_late)]
    #[cold]
    unsafe fn lay_late(
        &mut self,
        block: NonNull<u8>,
        plan: &'static Plan,
        tail: Tail,
        (origin, bytes, door): (Origin, usize, CommitDoor),
    ) -> bool {
        #[cfg(test)]
        let (kept, kept_payload) = (self.kept, self.kept_payload);
        #[cfg(not(test))]
        let (kept, kept_payload) = (KEPT_SLOTS, KEPT_PAYLOAD);
        // Where the table starts, past the arena's control, the pools' end, where the tail starts,
        // and the arena's blocks past it, before the places of the log's records.
        let control = arena_control(plan.arena_bytes());
        let table_at = HEAD.saturating_add(control);
        let pools_end = table_at.saturating_add(plan.table.bytes());
        let area_at = pools_end.saturating_add(tail.bytes(plan).unwrap_or(0));
        let area_end = area_at.saturating_add(plan.arena_bytes().saturating_sub(control));
        // SAFETY: the caller's: the spans lie in the block.
        let whole = unsafe {
            commit_span(door, block, 0, HEAD)
                && commit_span(door, block, pools_end, area_at)
                && commit_span(door, block, area_end, bytes)
        };
        if !whole {
            // SAFETY: the caller's: the block is the origin's, and nothing was written in it.
            unsafe { origin.free(block) };
            return false;
        }
        // SAFETY: the caller's; the head, the tail and the log's places are committed, and laying the
        // pools writes no slot and no block of one that reads zero.
        unsafe { self.lay(block, plan, tail, origin) };
        let context = block.cast::<Context>().as_ptr();
        // SAFETY: the context was laid at the block's first byte, reached by nothing else here: its
        // account stands where it lies as long as its pools, which were laid by `plan` from `HEAD`
        // and have handed out no slot.
        let whole = unsafe {
            (*context).late = Some(LateBlock::new(door));
            let account = &*core::ptr::addr_of!((*context).late);
            account.as_ref().is_some_and(|account| {
                let mut walk = OpenCommit::new(block, HEAD, LateRef::new(NonNull::from(account)));
                let pools = &mut (*context).pools;
                pools.table.commit(table_at, kept, &mut walk)
                    && pools.commit_arena(area_at, kept_payload, &mut walk)
                    && walk.finish(area_end)
            })
        };
        if !whole {
            if let Some(context) = self.context.take() {
                // SAFETY: the context laid above, held by no one else and reached no more; it gives
                // the block back as its origin says.
                unsafe { Context::let_go(context) };
            }
        }
        whole
    }

    /// Admit an open whose config states `held` against the region, reserved here when none is
    /// ([`Self::region`]): nothing is reserved for the open itself.
    fn admit_open(&mut self, held: &Held) -> Result<(), OpenRefusal> {
        Self::admitted(self.region(), held)
    }

    /// An open whose config states `held` judged against `region`: refused for want of memory
    /// when no region could be reserved.
    fn admitted(region: Option<&mut Pools>, held: &Held) -> Result<(), OpenRefusal> {
        region.ok_or(OpenRefusal::NoMemory)?.admit(held)
    }
}

/// Why the process pools refuse an open, which `z_open` answers with [`Self::code`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenRefusal {
    /// No region is reserved and the build's memory has none to give for one.
    NoMemory,
    /// The config states more of a held value than the region holds ([`Pools::admit`]).
    PastCounts,
}

impl OpenRefusal {
    /// The code `z_open` answers: zenoh-pico's for an allocation it cannot make, which an open
    /// past the region would need, as an open of zenoh-pico whose allocation fails answers.
    pub(crate) fn code(self) -> ZResult {
        match self {
            Self::NoMemory | Self::PastCounts => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        }
    }
}

impl Drop for Reserved {
    /// The context held goes with its reservation: a test's, as the process's is never dropped.
    fn drop(&mut self) {
        if let Some(context) = self.context.take() {
            // SAFETY: held, so laid, and held by nothing after the take.
            unsafe { Context::let_go(context) }
        }
    }
}

// SAFETY: the context and the memory of the pools are reached only through the lock this is held
// behind, by one thread at a time, and no pointer into it is handed out except to the slot's own
// object.
unsafe impl Send for Reserved {}

/// The library's context of the process: with the lock it is held behind, the one word the process
/// writes for it. The lock is its once-word: the context is looked for and laid in one hold of it,
/// so of two threads that make the first object at once one lays it and the other finds it laid. In
/// a build of one thread it is that build's own and keeps none out: a handle several threads may
/// call takes nothing from here, its refusals told by sentences of the image
/// (`crate::refusal_slot::tell_refusal`), but a segment sender's split, which joins each piece in a
/// block of here: the splits keep one another out themselves (`crate::segment_sender`).
static RESERVED: Lock<Reserved> = Lock::new(Reserved::NONE);

/// Give the context and its pools back as the library's image is unloaded (`crate::unload`). What a
/// program still holds of them it left, and none of it is dropped: a drop may call the program. The
/// block stays where a program's functions gave it, which are not called under the loader's lock.
///
/// # Safety
/// The image is being unloaded and no session is open: nothing reaches the context after.
#[cfg(all(windows, feature = "os-host"))]
pub(crate) unsafe fn let_go_at_unload() {
    #[cfg(feature = "memory-provider")]
    if crate::memory_provider::OBJECT_POOLS.is_provided() {
        return;
    }
    if let Some(context) = RESERVED.with(|reserved| reserved.context.take()) {
        // SAFETY: held, so laid, and held by nothing after the take.
        unsafe { Context::let_go(context) }
    }
}

/// A slot for a `T` of `kind`, from that kind's pool, or `None` when it has none free. The
/// first object reserves the region when none is ([`Reserved::region`]); when it cannot be
/// reserved, every object is refused and the next asks again.
pub(crate) fn take<T>(kind: Kind) -> Option<NonNull<u8>> {
    take_slot(kind, const { slot_size::<T>() })
}

/// [`take`] for a slot of `size` bytes. Not generic and never inlined: every door that places an
/// object calls this one body, which holds the lock, the region and the pool's count.
#[inline(never)]
fn take_slot(kind: Kind, size: usize) -> Option<NonNull<u8>> {
    take_in(&RESERVED, kind, size)
}

/// What the library's context is reserved behind: the process's lock ([`RESERVED`]), or in this
/// crate's tests a holder of a test's own that says whether it is held.
trait Holder {
    /// Run `f` on the reservation, which nothing else reaches meanwhile.
    fn hold<R>(&self, f: impl FnOnce(&mut Reserved) -> R) -> R;
}

impl Holder for Lock<Reserved> {
    #[inline(always)]
    fn hold<R>(&self, f: impl FnOnce(&mut Reserved) -> R) -> R {
        self.with(f)
    }
}

/// [`take_slot`] from the context `reserved` holds, looked for and reserved when none is in the
/// same hold: the process's, or a test's own.
#[inline(always)]
fn take_in(reserved: &impl Holder, kind: Kind, size: usize) -> Option<NonNull<u8>> {
    reserved.hold(|reserved| reserved.region()?.take(kind, size))
}

/// Make the log of the library's context the one the threads that write and deliver records
/// reach, the context reserved here when none is: `false` when none could be. What a sink's
/// setting asks (`crate::log_sink`).
#[cfg(feature = "log-sink")]
pub(crate) fn attach_log() -> bool {
    RESERVED.with(Reserved::attach_log)
}

/// Admit an open whose config states `held`: the region, reserved here when none is, holds at
/// least as many of each held value ([`Pools::admit`]). Nothing is reserved for the open, so an
/// open makes no allocation for the pools but the region's own when it reserves the first.
pub(crate) fn admit_open(held: &Held) -> Result<(), OpenRefusal> {
    RESERVED.with(|reserved| reserved.admit_open(held))
}

/// Hand `past` each held value `held` states more of than the pools hold, by its id, with the count
/// stated and the slots of its pool: what [`admit_open`] refuses an open for, every one of them.
/// None where no region can be reserved, which refuses every object.
#[cfg(feature = "config-plan")]
pub(crate) fn each_held_past(held: &Held, mut past: impl FnMut(&'static str, usize, usize)) {
    RESERVED.with(|reserved| {
        if let Some(pools) = reserved.region() {
            for (row, stated, slots) in pools.held_past(held) {
                past(row.id, stated, slots);
            }
        }
    });
}

/// The bytes of the pools, reserved here when none are; 0 when none can be.
#[cfg(feature = "config-plan")]
pub(crate) fn reserved_bytes() -> usize {
    RESERVED.with(|reserved| {
        reserved.region().map_or(0, |pools| {
            pools.table.bytes().saturating_add(pools.arena_bytes)
        })
    })
}

/// The counts of the build's pools: [`counts_of`] the limits the library opens a session under
/// and the build's held values. Refused only by a build whose counts are past the address space.
#[cfg(test)]
const fn built_counts() -> Result<Counts, Unplanned> {
    counts_of(&session_limits(), &Held::BUILD)
}

/// The counts of the pools of an open under `limits` that states `held`: `HELD_SESSIONS`
/// sessions, each holding as many of each entity as `limits` admit within the build's value of
/// the limit, and the held values. Refused only by counts past the address space. Every entity
/// counted, those the build lays no pool of included: the reckoning [`open_plan`] is held to.
#[cfg(test)]
const fn counts_of(limits: &SessionLimits, held: &Held) -> Result<Counts, Unplanned> {
    let Held([samples, replies, queries, encodings, hellos, payload_bytes]) = *held;
    let bounds = Bounds {
        gets: each::<{ caps::MAX_PENDING_QUERIES }>(limits.max_pending_queries()),
        advanced_publishers: each::<{ caps::MAX_ADVANCED_PUBLISHERS }>(
            limits.max_advanced_publishers(),
        ),
        advanced_subscribers: each::<{ caps::MAX_ADVANCED_SUBSCRIBERS }>(
            limits.max_advanced_subscribers(),
        ),
    };
    let built = Counts {
        sessions: caps::HELD_SESSIONS,
        // Each of these at the bound of its limit, which a count left at zero takes.
        samples,
        replies,
        queries,
        configs: caps::HELD_CONFIGS,
        hellos,
        payload_bytes,
        encodings,
        // At the bound of their limits.
        gets: 0,
        advanced_publishers: 0,
        advanced_subscribers: 0,
        // The build's, whatever the limits: no limit a session opens under sizes a pool.
        #[cfg(feature = "object-pool")]
        cancellation_tokens: Some(BUILT_TOKENS),
    };
    resolve(&built, &bounds)
}

/// The pools of an open that states `held`, laid out unchecked ([`Plan::laid`]): the held values
/// and `HELD_CONFIGS` configs. No limit a session opens under sizes a pool: an entity lies in its
/// session's arena, and a declared key in the program's own struct. The build's region is this plan
/// of the build's held values ([`BUILT_PLAN`]), so a count that sizes nothing neither costs it a
/// reading nor refuses it.
const fn open_plan(held: &Held) -> Plan {
    // Copied whole and then given the counts the open states, each in its own pool: a plan written
    // pool by pool spells out the count of every pool, the many an open leaves at none included.
    let mut plan = OPEN_FRAME;
    let mut rows: (&[HeldRow], &[usize]) = (&HELD_ROWS, &held.0);
    while let ([row, rows_rest @ ..], [count, counts_rest @ ..]) = rows {
        plan.put_held(row.pool, *count);
        rows = (rows_rest, counts_rest);
    }
    plan
}

/// The plan of an open before the counts it states: `HELD_SESSIONS` sessions' places,
/// `HELD_CONFIGS` configs and, with `object-pool`, the build's cancellation tokens, every other
/// pool at none ([`open_plan`]).
const OPEN_FRAME: Plan = Plan::laid(&Counts {
    sessions: caps::HELD_SESSIONS,
    configs: caps::HELD_CONFIGS,
    #[cfg(feature = "object-pool")]
    cancellation_tokens: Some(BUILT_TOKENS),
    ..Counts::NONE
})
.with_the_builds_dictionaries();

/// How many of an entity one session holds: `value`, the limit the library opens a session under,
/// within `CEILING`, the build's value of it, which sizes the pool; `None` where the limit holds no
/// bound.
#[cfg(any(test, feature = "object-pool"))]
const fn each<const CEILING: usize>(value: Quota) -> Option<usize> {
    match value.lent_under(Quota::at_most(CEILING)) {
        Ok(each) => Some(each),
        Err(_) => None,
    }
}

/// The block of the process's instruments the region holds after its pools (`event-ring`,
/// `clock-source`): the slots of the process's event log and the places of its registry of
/// clocks, as many as the process's runtime limits lend them.
#[cfg(any(feature = "event-ring", feature = "clock-source"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tail {
    slots: wz_node_time::instruments::Slots,
}

/// The block of the process's instruments a region holds after its pools: none in a build without
/// any of them.
#[cfg(not(any(feature = "event-ring", feature = "clock-source")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tail;

impl Tail {
    /// The tail of the slots the process's runtime limits lend its instruments, read without
    /// taking them: what a program sizes the memory it hands over by.
    #[cfg(feature = "object-pool")]
    pub(crate) fn held() -> Self {
        #[cfg(any(feature = "event-ring", feature = "clock-source"))]
        {
            Self {
                slots: wz_node_time::instruments::slots_held(),
            }
        }
        #[cfg(not(any(feature = "event-ring", feature = "clock-source")))]
        {
            Self
        }
    }

    /// The tail a reservation lays: from it on, the process's runtime limits are taken, and a
    /// statement of them is refused.
    fn taken() -> Self {
        #[cfg(any(feature = "event-ring", feature = "clock-source"))]
        {
            Self {
                slots: wz_node_time::instruments::slots_to_open(),
            }
        }
        #[cfg(not(any(feature = "event-ring", feature = "clock-source")))]
        {
            Self
        }
    }

    /// The bytes between the table of `plan` and the payload arena's blocks, which the tail takes: a
    /// multiple of a slot's alignment, none in a build without instruments.
    fn bytes(self, plan: &Plan) -> Result<usize, Unplanned> {
        let front = plan.front();
        let (_, end) = self.placed(front)?;
        Ok(end.saturating_sub(front))
    }

    /// Where the tail starts after `pools` bytes, aligned as its slots ask, and where it ends, on
    /// a slot's alignment as the blocks after it lie. `TooLarge` past what an address space holds.
    fn placed(self, pools: usize) -> Result<(usize, usize), Unplanned> {
        #[cfg(any(feature = "event-ring", feature = "clock-source"))]
        {
            let layout =
                wz_node_time::instruments::block_layout(self.slots).ok_or(Unplanned::TooLarge)?;
            let at = pools
                .checked_next_multiple_of(layout.align())
                .ok_or(Unplanned::TooLarge)?;
            let end = at
                .checked_add(layout.size())
                .and_then(|end| end.checked_next_multiple_of(SLOT_ALIGN))
                .ok_or(Unplanned::TooLarge)?;
            Ok((at, end))
        }
        #[cfg(not(any(feature = "event-ring", feature = "clock-source")))]
        {
            Ok((pools, pools))
        }
    }
}

/// The bytes of the region of `plan`, the context's head before its pools and `tail` before their
/// payload blocks: what the region's memory holds.
pub(crate) fn region_bytes(plan: &Plan, tail: Tail) -> Result<usize, Unplanned> {
    region_end(plan, tail).map(|(_, end)| end)
}

/// Where the places of the log's records start in the region of `plan` and `tail`, past everything
/// a reservation writes, and where the region ends; the two are one where the build has no log
/// (`log-sink`).
fn region_end(plan: &Plan, tail: Tail) -> Result<(usize, usize), Unplanned> {
    let bytes = plan
        .bytes()?
        .checked_add(tail.bytes(plan)?)
        .ok_or(Unplanned::TooLarge)?;
    end_past(bytes).ok_or(Unplanned::TooLarge)
}

/// Where the places of the log's records start and where the region ends ([`region_end`]), for
/// pools and a tail of `bytes` bytes past the head; `None` past what an address space holds.
const fn end_past(bytes: usize) -> Option<(usize, usize)> {
    #[cfg(feature = "log-sink")]
    let places = Layout::new::<crate::log_sink::Places>();
    #[cfg(not(feature = "log-sink"))]
    let places = Layout::new::<()>();
    let Some(written) = HEAD.checked_add(bytes) else {
        return None;
    };
    let Some(at) = written.checked_next_multiple_of(places.align()) else {
        return None;
    };
    match at.checked_add(places.size()) {
        Some(end) => Some((at, end)),
        None => None,
    }
}

/// The layout of pools of `bytes` bytes, aligned to a slot; `None` when no layout admits the
/// bytes or they are none.
fn region_layout(bytes: usize) -> Option<Layout> {
    Layout::from_size_align(bytes, SLOT_ALIGN)
        .ok()
        .filter(|layout| layout.size() != 0)
}

/// The memory of pools of `bytes` bytes from the heap, in one allocation taken through the doors'
/// one entry (`crate::object::take`), and its layout; `None` when the heap has not the memory, or
/// no layout admits the bytes or they are none.
#[cfg(any(test, feature = "object-pool"))]
fn heap_memory(bytes: usize) -> Option<(NonNull<u8>, Layout)> {
    let layout = region_layout(bytes)?;
    let base = crate::object::take(layout)?;
    Some((base, layout))
}

/// The memory of pools of `bytes` bytes from `memory`, in one block, and the origin that gives it
/// back; `None` when `memory` has none to give, or no layout admits the bytes or they are none.
fn arena_memory(memory: AnyMemory, bytes: usize) -> Option<(NonNull<u8>, Origin)> {
    let layout = region_layout(bytes)?;
    let base = memory.reserve(layout)?;
    Some((base, Origin::Memory(memory, layout)))
}

/// The memory the library reserves the build's region from itself ([`Reserved::region`]): on a
/// host the memory its sessions' arenas are reserved from, the system's fresh pages, never the
/// program's `malloc`, so a program that let go of everything it made has nothing left on its
/// heap; in an image the one block of static storage laid out for the build's region
/// ([`REGION_BLOCK`]), so the image reserves nothing at run time and its pools are its own RAM.
///
/// A host's is reserved by its addresses where the build guarantees fewer slots than one of its
/// pools has, or fewer bytes than its payload arena ([`KEPT_SLOTS`], [`KEPT_PAYLOAD`]).
fn build_memory(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
    #[cfg(wz_pools_late)]
    if first_plan().is_some_and(|plan| {
        plan.arena_bytes() > KEPT_PAYLOAD
            || plan.classes.iter().any(|class| class.count > KEPT_SLOTS)
    }) {
        return late_memory(POOLS_MEMORY, bytes);
    }
    arena_memory(POOLS_MEMORY, bytes)
}

/// [`arena_memory`], the block's pages left to its owner to commit where `memory` commits them in
/// parts ([`AnyMemory::reserve_late`]); whole where it does not.
#[cfg(wz_pools_late)]
fn late_memory(memory: AnyMemory, bytes: usize) -> Option<(NonNull<u8>, Origin)> {
    let layout = region_layout(bytes)?;
    let (base, door) = memory.reserve_late(layout)?;
    let origin = match door {
        Some(door) => Origin::Late(memory, layout, door),
        None => Origin::Memory(memory, layout),
    };
    Some((base, origin))
}

/// The memory of the pools: the region's, unless a program provides another
/// (`zext_memory_provide`).
#[cfg(feature = "memory-provider")]
const POOLS_MEMORY: AnyMemory = AnyMemory::of(&crate::memory_provider::OBJECT_POOLS);

/// The memory of the pools: the region's.
#[cfg(not(feature = "memory-provider"))]
const POOLS_MEMORY: AnyMemory = REGION_MEMORY;

/// The memory of pools of a program's own counts, `bytes` bytes of it: what it provides for the
/// pools (`zext_memory_provide`), or else the heap.
#[cfg(feature = "object-pool")]
fn stated_memory(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
    #[cfg(feature = "memory-provider")]
    if crate::memory_provider::OBJECT_POOLS.is_provided() {
        return arena_memory(POOLS_MEMORY, bytes);
    }
    let (base, layout) = heap_memory(bytes)?;
    Some((base, Origin::Heap(layout)))
}

/// The memory of the build's region on a host: its sessions'.
#[cfg(all(feature = "os-host", any(unix, windows)))]
pub(crate) const REGION_MEMORY: AnyMemory = crate::session::PRESET_MEMORY;

/// The memory of an image's region: one block of static storage of the region's bytes.
#[cfg(not(any(
    all(feature = "os-host", any(unix, windows)),
    feature = "event-ring",
    feature = "clock-source"
)))]
pub(crate) const REGION_MEMORY: AnyMemory = AnyMemory::of(&REGION_BLOCK);

/// The memory of an image's region whose tail opens the process's instruments (`event-ring`,
/// `clock-source`): their slots are counted when the region is reserved, so its bytes are not
/// known when the image is compiled and it is taken from the heap.
#[cfg(all(
    not(all(feature = "os-host", any(unix, windows))),
    any(feature = "event-ring", feature = "clock-source")
))]
pub(crate) const REGION_MEMORY: AnyMemory = AnyMemory::of(&wz_capi_coop::arena::AllocatorMemory);

/// The block of static storage an image's region lies in ([`REGION_MEMORY`]).
#[cfg(not(any(
    all(feature = "os-host", any(unix, windows)),
    feature = "event-ring",
    feature = "clock-source"
)))]
static REGION_BLOCK: wz_capi_coop::arena::StaticBlocks<1, BUILT_REGION_BYTES> =
    wz_capi_coop::arena::StaticBlocks::new();

/// The bytes of the region of `plan` where no instrument follows its pools: the context's head, the
/// pools and the places of the log's records ([`end_past`]); 0 for a plan that cannot be laid.
#[cfg(all(
    not(any(feature = "event-ring", feature = "clock-source")),
    any(test, not(all(feature = "os-host", any(unix, windows))))
))]
const fn static_region_bytes(plan: &Result<Plan, Unplanned>) -> usize {
    let Ok(plan) = plan else {
        return 0;
    };
    let Ok(bytes) = plan.bytes() else {
        return 0;
    };
    match end_past(bytes) {
        Some((_, region)) => region,
        None => 0,
    }
}

/// The bytes of the build's region in an image ([`BUILT_PLAN`]'s), worked out when the library is
/// compiled; a build whose counts make no pools is refused there.
#[cfg(not(any(
    all(feature = "os-host", any(unix, windows)),
    feature = "event-ring",
    feature = "clock-source"
)))]
const BUILT_REGION_BYTES: usize = static_region_bytes(&BUILT_PLAN);

// A plan that cannot be laid makes no bytes.
#[cfg(not(any(
    all(feature = "os-host", any(unix, windows)),
    feature = "event-ring",
    feature = "clock-source"
)))]
const _: () = assert!(
    BUILT_REGION_BYTES != 0,
    "the build's counts make no pools, or pools past the address space"
);

// The block lies on the alignment its slots ask.
const _: () = assert!(SLOT_ALIGN <= wz_capi_coop::arena::STATIC_BLOCK_ALIGN);

/// A test's own context with the pools of `plan`, from the heap in one allocation, or `None` when
/// the heap has not the memory.
#[cfg(test)]
fn reserve_from_heap(plan: &Plan) -> Option<Reserved> {
    let tail = Tail::taken();
    let (block, layout) = heap_memory(region_bytes(plan, tail).ok()?)?;
    let mut reserved = Reserved::apart();
    // SAFETY: the allocation is this layout's, of the region's bytes, aligned to the slot, and no
    // one else's; no context is held.
    unsafe { reserved.lay_stated(block, plan, tail, Origin::Heap(layout)) };
    Some(reserved)
}

/// The plan of the build's pools ([`open_plan`] of the build's held values), worked out when the
/// library is compiled: the counts are the build's constants, so nothing of it is left to the first
/// object a program makes, which reserves the region of it ([`Reserved::region`]).
const BUILT_PLAN: Result<Plan, Unplanned> = open_plan(&Held::BUILD).checked();

/// The plan of the pools where their memory is taken whole ([`Held::LEAST`]).
#[cfg(any(test, feature = "memory-provider", feature = "placed-channels"))]
const LEAST_PLAN: Result<Plan, Unplanned> = open_plan(&Held::LEAST).checked();

/// The slots of each pool whose pages are committed as the region is laid: `HELD_COMMITTED_SLOTS`,
/// and where the build leaves that at every slot, a full channel's, whatever count the build states.
#[cfg(wz_pools_late)]
const KEPT_SLOTS: usize = if caps::HELD_COMMITTED_SLOTS >= u32::MAX as usize {
    FULL_CHANNEL
} else {
    caps::HELD_COMMITTED_SLOTS
};

/// The bytes of the payload arena's blocks whose pages are committed as the region is laid: an
/// image's default, whatever the build states past it.
#[cfg(wz_pools_late)]
const KEPT_PAYLOAD: usize = 137_024;

/// The bytes of the blocks of a payload arena whose memory is taken whole ([`LEAST_PLAN`]'s) while
/// it holds none: what a channel the program did not size is measured by, so it writes no more on a
/// host than an image's does. 0 where it states no payload bytes.
#[cfg(feature = "placed-channels")]
pub(crate) const LEAST_ARENA_AREA: usize = match &LEAST_PLAN {
    Ok(plan) => area_of(plan.arena_bytes()),
    Err(_) => 0,
};

/// The bytes of the blocks of an arena of `bytes` bytes, as the pools lay it ([`Pools::lay`]): the
/// bytes less its control, laid apart from them, in whole granules.
#[cfg(feature = "placed-channels")]
pub(crate) const fn area_of(bytes: usize) -> usize {
    let blocks = bytes.saturating_sub(PayloadArena::control_bytes(bytes));
    match blocks.checked_div(wz_heap::tlsf::GRANULE) {
        Some(granules) => granules.saturating_mul(wz_heap::tlsf::GRANULE),
        None => 0,
    }
}

/// The bytes of the build's pools ([`BUILT_PLAN`]), as the plan it states of itself gives them; 0
/// where its counts make none.
#[cfg(all(feature = "config-plan", any(wz_plan_record, test)))]
pub(crate) const BUILT_BYTES: usize = match &BUILT_PLAN {
    Ok(plan) => match plan.bytes() {
        Ok(bytes) => bytes,
        Err(_) => 0,
    },
    Err(_) => 0,
};

/// The plan the region is reserved from when no program's door reserved one: the build's
/// ([`BUILT_PLAN`]), read where it lies rather than copied out, or in memory a program provides,
/// all of which is taken, the one of what such a place holds ([`LEAST_PLAN`]).
#[cfg(not(test))]
fn first_plan() -> Option<&'static Plan> {
    const BUILT: &Result<Plan, Unplanned> = &BUILT_PLAN;
    #[cfg(feature = "memory-provider")]
    if crate::memory_provider::OBJECT_POOLS.is_provided() {
        const LEAST: &Result<Plan, Unplanned> = &LEAST_PLAN;
        return LEAST.as_ref().ok();
    }
    BUILT.as_ref().ok()
}

/// The plan this crate's unit-test binary reserves its region from ([`test_counts`]).
#[cfg(test)]
fn first_plan() -> Option<&'static Plan> {
    extern crate std;
    static PLAN: std::sync::OnceLock<Option<Plan>> = std::sync::OnceLock::new();
    PLAN.get_or_init(|| Plan::of_the_build(&test_counts()?).ok())
        .as_ref()
}

/// The most queries a test of this crate keeps at once: as many as a session waits for, beside what a
/// program may keep.
#[cfg(test)]
const QUERIES_OF_A_TEST: usize = 32 + FULL_CHANNEL;

/// The counts of this crate's unit-test binary: those of [`Held::LEAST`] once for each test the runner runs
/// at once. Each test is a program of its own, which may hold what the build's counts admit, but
/// the runner runs them on its threads in one process, which has one reservation: held to one
/// program's counts, the tests that each hold a config while their open reads it would, started
/// together, find the pool of configs empty, though none of them holds more than a program may.
/// One keeps more queries than that: as many as a session waits for ([`QUERIES_OF_A_TEST`]).
#[cfg(test)]
fn test_counts() -> Option<Counts> {
    let mut objects = counts_of(&session_limits(), &Held::LEAST).ok()?;
    objects.queries = objects.queries.max(QUERIES_OF_A_TEST);
    let programs = crate::test_heap::uncounted(test_runner::threads);
    Some(objects.times(programs))
}

#[cfg(test)]
impl Counts {
    /// These counts `programs` times over, each held at the largest a count can be.
    fn times(&self, programs: usize) -> Self {
        // Destructured whole, so a count added to the struct is refused here until it is scaled.
        let Self {
            sessions,
            samples,
            replies,
            queries,
            configs,
            hellos,
            payload_bytes,
            encodings,
            gets,
            advanced_publishers,
            advanced_subscribers,
            #[cfg(feature = "object-pool")]
            cancellation_tokens,
        } = *self;
        let each = |count: usize| count.saturating_mul(programs);
        Self {
            sessions: each(sessions),
            samples: each(samples),
            replies: each(replies),
            queries: each(queries),
            configs: each(configs),
            hellos: each(hellos),
            payload_bytes: each(payload_bytes),
            encodings: each(encodings),
            gets: each(gets),
            advanced_publishers: each(advanced_publishers),
            advanced_subscribers: each(advanced_subscribers),
            #[cfg(feature = "object-pool")]
            cancellation_tokens: cancellation_tokens.map(each),
        }
    }
}

/// How the unit-test binary is run.
#[cfg(test)]
mod test_runner {
    extern crate std;

    /// How many tests the runner runs at once, read as libtest reads it: `--test-threads` on its
    /// command line, else `RUST_TEST_THREADS`, else the threads the host runs in parallel; one at
    /// least.
    pub(super) fn threads() -> usize {
        let mut args = std::env::args();
        let mut stated = None;
        while let Some(arg) = args.next() {
            if let Some(count) = arg.strip_prefix("--test-threads=") {
                stated = count.parse::<usize>().ok();
            } else if arg == "--test-threads" {
                stated = args.next().and_then(|count| count.parse::<usize>().ok());
            }
        }
        stated
            .or_else(|| {
                std::env::var("RUST_TEST_THREADS")
                    .ok()?
                    .parse::<usize>()
                    .ok()
            })
            .filter(|count| *count > 0)
            .or_else(|| {
                std::thread::available_parallelism()
                    .ok()
                    .map(core::num::NonZeroUsize::get)
            })
            .unwrap_or(1)
    }
}

/// Whether `place` lies in the pools reserved now.
#[cfg(any(test, feature = "config-document"))]
pub(crate) fn lies_in_pools(place: NonNull<u8>) -> bool {
    RESERVED.with(|reserved| reserved.pools().is_some_and(|pools| pools.lies_in(place)))
}

/// Whether an object of `kind` lies at `place`: whether that is in the pool of the kind reserved now.
#[cfg(all(feature = "query", not(feature = "multi-thread")))]
pub(crate) fn holds_one_of(kind: Kind, place: NonNull<u8>) -> bool {
    RESERVED.with(|reserved| {
        reserved
            .pools()
            .is_some_and(|pools| pools.lies_in_pool_of(kind, place))
    })
}

/// Whether `place` lies in the payload arena reserved now.
#[cfg(test)]
pub(crate) fn lies_in_payloads(place: NonNull<u8>) -> bool {
    RESERVED.with(|reserved| {
        reserved
            .pools()
            .is_some_and(|pools| pools.lies_in_payloads(place))
    })
}

/// Give `place` back to the pool of the region it lies in; `false` when it lies in none, and is
/// the heap's. One body out of line: every release, slot drop and payload block's return reaches
/// it, and in line each of them carried the region's lookup and the pool's free-list write.
#[inline(never)]
pub(crate) fn give_back(place: NonNull<u8>) -> bool {
    let given = RESERVED.with(|reserved| {
        reserved
            .pools_mut()
            .is_some_and(|pools| pools.give_back(place))
    });
    #[cfg(feature = "multi-thread")]
    HELD_ROOM.gave_back();
    given
}

/// The room of the process's pools, as the pushes that wait for it are told of it.
#[cfg(feature = "multi-thread")]
pub(crate) static HELD_ROOM: HeldRoom = HeldRoom::new();

/// What tells the threads that wait for room of the pools that some was given back.
///
/// A take a waiting thread makes again may hold a slot and then find no bytes for it: what it gives
/// back is what it took, so counting that as room would have the thread wake itself and never wait.
/// It is not counted. No other waiting thread misses anything by it, as they ask one at a time
/// ([`HeldRoomWait::ask`]), so none was refused for what another's ask held meanwhile; every other
/// thread's give-back is counted.
#[cfg(feature = "multi-thread")]
pub(crate) struct HeldRoom {
    /// How many threads wait, so a give-back with none reads one word past the pools' lock.
    waiters: AtomicUsize,
    /// The thread whose ask is under way ([`wz_platform::os::current_word`]), or 0.
    asking: AtomicUsize,
    /// Held by the thread that asks.
    turn: StaticMutex<()>,
    /// How often room was told of, which a thread reads before it asks the pools, so room made after
    /// that is never missed.
    told: StaticMutex<usize>,
    came: StaticCondvar,
}

#[cfg(feature = "multi-thread")]
impl HeldRoom {
    pub(crate) const fn new() -> Self {
        Self {
            waiters: AtomicUsize::new(0),
            asking: AtomicUsize::new(0),
            turn: StaticMutex::new(()),
            told: StaticMutex::new(0),
            came: StaticCondvar::new(),
        }
    }

    /// A wait for room of these pools: every give-back from here on tells of its room, and one before
    /// is found by the ask this thread makes next, under the lock the give-back let go of.
    pub(crate) fn wait(&'static self) -> HeldRoomWait {
        self.waiters.fetch_add(1, Ordering::Relaxed);
        HeldRoomWait(self)
    }

    /// Something was given back to the pools.
    #[inline(always)]
    pub(crate) fn gave_back(&'static self) {
        if self.waiters.load(Ordering::Relaxed) != 0 {
            self.tell_others();
        }
    }

    #[cold]
    #[inline(never)]
    fn tell_others(&'static self) {
        // Relaxed: the word is this thread's own only where this thread wrote it.
        if self.asking.load(Ordering::Relaxed) != wz_platform::os::current_word() {
            self.tell();
        }
    }

    /// Have each thread that waits ask again, whoever tells it: a channel one waits for closed.
    pub(crate) fn tell(&'static self) {
        if self.waiters.load(Ordering::Relaxed) == 0 {
            return;
        }
        let mut told = self.told.get().lock();
        *told = told.wrapping_add(1);
        drop(told);
        self.came.get().notify_all();
    }
}

/// A thread's wait for a slot or a block of the pools to be given back.
#[cfg(feature = "multi-thread")]
pub(crate) struct HeldRoomWait(&'static HeldRoom);

#[cfg(feature = "multi-thread")]
impl HeldRoomWait {
    /// What `take` answers of the pools, asked while no other waiting thread asks, and the count
    /// [`Self::past`] is asked past, read before it.
    pub(crate) fn ask<T>(&self, take: impl FnOnce() -> T) -> (usize, T) {
        /// The ask's end, however `take` ends.
        struct Asked(&'static AtomicUsize);
        impl Drop for Asked {
            fn drop(&mut self) {
                self.0.store(0, Ordering::Relaxed);
            }
        }
        let _turn = self.0.turn.get().lock();
        self.0
            .asking
            .store(wz_platform::os::current_word(), Ordering::Relaxed);
        let _asked = Asked(&self.0.asking);
        let seen = *self.0.told.get().lock();
        (seen, take())
    }

    /// Wait until room was told of since `seen`: `false` where `ms` milliseconds pass with none.
    pub(crate) fn past(&self, seen: usize, ms: u64) -> bool {
        let mut told = self.0.told.get().lock();
        while *told == seen {
            let (held, ran_out) = self.0.came.get().wait_timeout_ms(told, ms);
            told = held;
            if ran_out {
                return *told != seen;
            }
        }
        true
    }
}

#[cfg(feature = "multi-thread")]
impl Drop for HeldRoomWait {
    fn drop(&mut self) {
        self.0.waiters.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether the program holds any element or payload whose drop would give room back.
#[cfg(feature = "multi-thread")]
pub(crate) fn room_may_come() -> bool {
    RESERVED.with(|reserved| {
        reserved.pools_mut().is_some_and(|pools| {
            let blocks = pools
                .arena
                .as_ref()
                .is_some_and(|arena| arena.free_bytes() != arena.area_bytes());
            blocks
                || [Kind::Sample as usize, REPLY_POOL, QUERY_POOL]
                    .into_iter()
                    .any(|pool| pools.table.free_in(pool) != pools.table.capacity(pool))
        })
    })
}

/// The most of the held value `id` a config may state.
#[cfg(all(test, feature = "config-limits"))]
pub(crate) fn held_by_the_build(id: &str) -> usize {
    HELD_ROWS
        .iter()
        .find(|row| row.id == id)
        .map_or(0, |row| row.build)
}

/// The bytes of a payload arena whose memory is taken whole ([`LEAST_PLAN`]'s), its control among
/// them; 0 where it states none.
#[cfg(test)]
pub(crate) fn least_arena_bytes() -> usize {
    match &LEAST_PLAN {
        Ok(plan) => plan.arena_bytes(),
        Err(_) => 0,
    }
}

/// The most room a payload block of the region reserved now can have: its arena's whole area,
/// committed or not, less a head, 0 with none. A value past it is refused whatever else is free.
#[cfg(test)]
pub(crate) fn payload_room() -> usize {
    RESERVED
        .with(|reserved| {
            reserved
                .region()
                .and_then(|pools| pools.arena.as_ref().map(|_| pools.arena_area()))
        })
        .map_or(0, |area| area.saturating_sub(crate::bytes::HEAD))
}

/// The slots of the pool of `kind` in the region reserved now, 0 with none.
#[cfg(test)]
pub(crate) fn slots_reserved(kind: Kind) -> usize {
    RESERVED.with(|reserved| {
        reserved
            .region()
            .map_or(0, |pools| pools.slots_of(kind as usize))
    })
}

/// A payload block of at least `bytes` bytes, aligned to 16, and the bytes it has, from the payload
/// arena; `None`, counted, exactly when no free block holds them. Its head's second word is its
/// bytes less the head and `holder`'s bits, the arena's (`wz_heap::tlsf`), written while the
/// region is held. Given back as any slot is ([`give_back`]). The arena lies in the region, which a
/// block taken first reserves, as an object does ([`take`]).
pub(crate) fn take_block(bytes: usize, holder: usize) -> Option<(NonNull<u8>, usize)> {
    RESERVED.with(|reserved| reserved.region()?.take_payload(bytes, holder))
}

/// A reader of numbers in the C locale of the library's context, copied under the lock it is held
/// behind and read after it, so that a read waits for no other holder of the lock and takes it
/// again from no path: `None` when no region could be reserved or its locale could not be made.
/// It reads while the context stands: a time is read by the cache of an open session's advanced
/// publisher, and the context is let go of by no release while a session is open (`release`).
#[cfg(all(feature = "advanced", feature = "os-host", any(unix, windows)))]
pub(crate) fn c_reader() -> Option<crate::os::CReader> {
    RESERVED.with(|reserved| reserved.c_locale().map(crate::os::CLocale::reader))
}

/// The limits every session of this ABI opens under before its config states any: the snapshot
/// `z_open` starts from (`crate::session::opening_limits`).
#[cfg(any(test, feature = "object-pool"))]
const fn session_limits() -> SessionLimits {
    crate::session::opening_limits()
}

// --- what the doors of `object-pool` ask of the pools ------------------------------------------

/// Why a reservation the program asked for was not made.
#[cfg(feature = "object-pool")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Pools are reserved already.
    Reserved,
    /// The heap has not the memory.
    NoMemory,
}

/// The pools `stated` make, its entity counts read against the limits every session opens under.
#[cfg(feature = "object-pool")]
pub(crate) fn plan_of(stated: &Counts) -> Result<Plan, Unplanned> {
    let objects = resolve(stated, &Bounds::of(&session_limits()))?;
    Plan::of(&objects)
}

/// Lay the context over the `bytes` bytes of memory at `base`, `plan`'s pools after its head and
/// `tail` after them, and hold it as the reservation, with `sessions` sessions open at once, unless
/// one is held already: then the memory is not touched, and is let go as `origin` says. The
/// sessions hold the engine's table to that many rows (`wz_capi_coop::RowClaim::hold_to`), which a
/// heap with no room for them refuses, the memory let go the same way, as is memory short of the
/// region ([`region_bytes`]).
///
/// # Safety
/// `base` is aligned to `SLOT_ALIGN`, the `bytes` bytes from it are writable and the
/// reservation's alone, zero where `origin` says so, and `origin` says where they came from.
#[cfg(feature = "object-pool")]
unsafe fn install(
    base: NonNull<u8>,
    bytes: usize,
    plan: &Plan,
    tail: Tail,
    sessions: usize,
    origin: Origin,
) -> Result<(), Refused> {
    let refused = RESERVED.with(|reserved| {
        if reserved.context.is_some() {
            return Some(Refused::Reserved);
        }
        if !region_bytes(plan, tail).is_ok_and(|region| region <= bytes) {
            return Some(Refused::NoMemory);
        }
        if let Err(rows) = wz_capi_coop::RowClaim::hold_to(sessions) {
            return Some(match rows {
                // A session is open or opening though no pools are reserved: the program states its
                // counts before its first object, so these come too late, as counts stated over
                // the build's pools do.
                wz_capi_coop::RowsRefused::Open => Refused::Reserved,
                wz_capi_coop::RowsRefused::NoMemory => Refused::NoMemory,
            });
        }
        // The program stated every count at once: this is the region, and every open is judged
        // against what it holds.
        reserved.lay_stated(base, plan, tail, origin);
        None
    });
    if let Some(refused) = refused {
        origin.free(base);
        return Err(refused);
    }
    Ok(())
}

/// Reserve the pools of `plan` from the heap, in one allocation, for `sessions` sessions open at
/// once ([`install`]); a refusal leaves the heap as it was.
#[cfg(feature = "object-pool")]
pub(crate) fn reserve(plan: &Plan, sessions: usize) -> Result<(), Refused> {
    // Asked before any memory is: a region a program provides is the held pools' alone, and would
    // be refused as too short.
    if RESERVED.with(|reserved| reserved.context.is_some()) {
        return Err(Refused::Reserved);
    }
    let tail = Tail::taken();
    let bytes = region_bytes(plan, tail).map_err(|_| Refused::NoMemory)?;
    let (base, origin) = stated_memory(bytes).ok_or(Refused::NoMemory)?;
    // SAFETY: the memory is the origin's, aligned to the slot, as long as the region and no one
    // else's.
    unsafe { install(base, bytes, plan, tail, sessions, origin) }
}

/// Reserve the pools of `plan` over the `len` bytes of the program's memory at `base`, for
/// `sessions` sessions open at once ([`install`]); memory short of the region the process's
/// runtime limits make with them ([`region_bytes`]) is refused, untouched.
///
/// # Safety
/// `base` is aligned to `SLOT_ALIGN`, and the `len` bytes from it are the program's, handed over
/// for the region alone until it is given up.
#[cfg(feature = "object-pool-region")]
pub(crate) unsafe fn place(
    base: NonNull<u8>,
    len: usize,
    plan: &Plan,
    sessions: usize,
) -> Result<(), Refused> {
    install(base, len, plan, Tail::taken(), sessions, Origin::Program)
}

/// The pools of size class `class` together; with none reserved, the class's slot size alone.
#[cfg(feature = "object-pool")]
pub(crate) fn report(class: usize) -> ClassReport {
    RESERVED.with(|reserved| match reserved.pools() {
        Some(pools) => pools.report(class),
        None => ClassReport {
            slot_bytes: slot_bytes(class),
            ..Default::default()
        },
    })
}

/// Why a number names no pool `zext_object_pool_get_kind` reports.
#[cfg(any(test, feature = "object-pool"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KindNotReported {
    /// No kind has the number: past the last, or a kind whose objects take no slot any longer.
    NoSuchKind,
    /// A kind this build keeps no pool of.
    NotKept,
}

/// How many numbers the kinds and the payload arena take, the kinds' first: the numbers `zext.h`
/// names them by, which [`pool_of_kind`] spells out.
#[cfg(any(test, feature = "object-pool"))]
pub(crate) const KIND_NUMBERS: usize = PAYLOADS_END;

#[cfg(any(test, feature = "object-pool"))]
const _: () = assert!(
    PAYLOAD_POOL == 24 && KIND_NUMBERS == 25,
    "the header numbers the payload arena 24 for good, and a kind added later past it"
);

/// A pool as the index of the pools, where this build lays it out: `None` for [`POOLS`], the
/// index of a kind the build has none of, and for a kind whose objects lie elsewhere, which the
/// build's plans give no slot bytes (an entity of the cooperative engine lies in its session's
/// arena).
#[cfg(any(test, feature = "object-pool"))]
fn kept(pool: usize) -> Option<usize> {
    Plan::SIZES
        .get(pool)
        .is_some_and(|class| class.size > 0)
        .then_some(pool)
}

/// The pool of gets, or none in a build without them.
#[cfg(any(test, feature = "object-pool"))]
const GET_POOL: usize = {
    #[cfg(feature = "query")]
    let pool = Kind::Get as usize;
    #[cfg(not(feature = "query"))]
    let pool = POOLS;
    pool
};

/// The pool of liveliness gets, or none in a build without them.
#[cfg(any(test, feature = "object-pool"))]
const LIVELINESS_GET_POOL: usize = {
    #[cfg(feature = "liveliness-get")]
    let pool = Kind::LivelinessGet as usize;
    #[cfg(not(feature = "liveliness-get"))]
    let pool = POOLS;
    pool
};

/// The pools of advanced publishers and subscribers, or none in a build without them.
#[cfg(any(test, feature = "object-pool"))]
const ADVANCED_POOLS: [usize; 2] = {
    #[cfg(feature = "advanced")]
    let pools = [
        Kind::AdvancedPublisher as usize,
        Kind::AdvancedSubscriber as usize,
    ];
    #[cfg(not(feature = "advanced"))]
    let pools = [POOLS; 2];
    pools
};

/// The pool the door's number of a kind names, the numbers being the kinds' own
/// (`crate::object_slot::Kind`) and after them the payload arena's: `Ok` with its index among the
/// pools; [`KindNotReported::NoSuchKind`] for a number no
/// kind has; [`KindNotReported::NotKept`] for a kind this build keeps no pool of.
#[cfg(any(test, feature = "object-pool"))]
pub(crate) fn pool_of_kind(number: usize) -> Result<usize, KindNotReported> {
    let pool = match number {
        // A session lies in its own arena, in no pool.
        0 => POOLS,
        6 => Kind::Sample as usize,
        7 => REPLY_POOL,
        8 => QUERY_POOL,
        10 => Kind::Config as usize,
        11 => HELLO_POOL,
        // A declared key lies in the program's own struct, in no pool.
        13 => POOLS,
        14 => Kind::Encoding as usize,
        15 => GET_POOL,
        16 => LIVELINESS_GET_POOL,
        20 => ADVANCED_POOLS[0],
        21 => ADVANCED_POOLS[1],
        // A writer lies in the program's own struct, in no pool.
        23 => POOLS,
        // The payload arena follows the kinds, reported in bytes.
        24 => PAYLOAD_POOL,
        _ => return Err(KindNotReported::NoSuchKind),
    };
    kept(pool).ok_or(KindNotReported::NotKept)
}

/// The pool of the kind `number` names ([`pool_of_kind`]) alone; with none reserved, the size of
/// its slots alone.
#[cfg(feature = "object-pool")]
pub(crate) fn kind_report(number: usize) -> Result<ClassReport, KindNotReported> {
    let pool = pool_of_kind(number)?;
    Ok(RESERVED.with(|reserved| match reserved.pools_mut() {
        Some(pools) if pool == PAYLOAD_POOL => pools.payload_report(),
        Some(pools) => pools.pool_report(pool),
        None if pool == PAYLOAD_POOL => ClassReport {
            slot_bytes: 1,
            ..Default::default()
        },
        None => ClassReport {
            slot_bytes: Plan::SIZES.get(pool).map_or(0, |class| class.size),
            ..Default::default()
        },
    }))
}

/// The pool of cancellation tokens alone, as [`kind_report`] reports a kind's; with none reserved,
/// the report of no slot.
#[cfg(all(test, feature = "object-pool", feature = "query"))]
pub(crate) fn token_report() -> ClassReport {
    RESERVED.with(|reserved| {
        reserved.pools().map_or_else(ClassReport::default, |pools| {
            pools.pool_report(Kind::CancellationToken as usize)
        })
    })
}

/// Give the pools up, and the count of sessions they were reserved with, unless they hold an object
/// or a session is open, or a sink is set on the library's log or its `write` or `drop` runs
/// (`log-sink`): `false` then, and all are kept. A session holds a row of its engine's table and
/// no slot of the pools, so its row is asked (`wz_capi_coop::RowClaim::let_go_of_count`). A thread
/// writing a record into the log is waited for, not refused for.
#[cfg(feature = "object-pool")]
pub(crate) fn release() -> bool {
    release_in(&RESERVED, wz_capi_coop::RowClaim::let_go_of_count)
}

/// What a release found under the lock of the context.
#[cfg(feature = "object-pool")]
enum Decided {
    /// An object is held or a session is open: everything is kept.
    Kept,
    /// The log reached is not the one held still when the lock was taken: asked again.
    #[cfg(feature = "log-sink")]
    Moved,
    /// The context taken, to be let go of.
    Released(Taken),
}

/// What a release took under the lock of the context, let go of once nothing is held.
#[cfg(feature = "object-pool")]
#[derive(Default)]
struct Taken {
    /// What the process's instruments let go of, which lies in the context's block.
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    instruments: Option<Released>,
    context: Option<NonNull<Context>>,
    /// Whether the context's log was reached until now.
    #[cfg(feature = "log-sink")]
    reached: bool,
}

/// [`release`] of the context `reserved` holds, the count of sessions let go of by `rows`, which
/// answers whether it was: the process's, or a test's own.
#[cfg(feature = "object-pool")]
fn release_in(reserved: &impl Holder, rows: impl FnOnce() -> bool) -> bool {
    let mut rows = Some(rows);
    #[cfg(feature = "log-sink")]
    let attached = reserved.hold(|reserved| reserved.attached());
    // The log is held still (its turn) before the lock is taken, as a delivery holds the turn
    // and may take the lock inside the program's sink: one order, turn then lock.
    #[cfg(feature = "log-sink")]
    let decided = loop {
        let decided = attached
            .still(|held| reserved.hold(|reserved| reserved.decide_release(held, &mut rows)))
            .unwrap_or(Decided::Kept);
        if !matches!(decided, Decided::Moved) {
            break decided;
        }
    };
    #[cfg(not(feature = "log-sink"))]
    let decided = reserved.hold(|reserved| reserved.decide_release(&mut rows));
    let Decided::Released(taken) = decided else {
        return false;
    };
    // After the lock, holding nothing, as a thread that reached the log may take the lock before
    // it lets go of the log.
    #[cfg(feature = "log-sink")]
    if taken.reached {
        attached.wait_for_pins();
    }
    // The drops of the program's clocks, which may call any door: after the lock, before the block
    // they lie in goes.
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    if let Some(instruments) = taken.instruments {
        instruments.let_go();
    }
    // Freed after the lock, as nothing let go under it may take it again.
    if let Some(context) = taken.context {
        // SAFETY: the context was held, so laid, no reservation holds it after the take, and no
        // thread reaches its log any longer.
        unsafe { Context::let_go(context) }
    }
    true
}

/// A number read under the lock the context is held behind.
#[cfg(all(test, feature = "advanced", feature = "os-host", any(unix, windows)))]
mod lock_tests {
    use super::*;

    /// A number is read while the lock the context is held behind is held: the read takes the
    /// locale's handle under the lock and reads after it, so no holder of the lock keeps a time
    /// from being read and no path of the read takes the lock again. The holder is the reading
    /// thread itself, which a read that takes the lock never gets past. Turned red by such a read.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads numbers with the C library's strtod_l, which the interpreter \
                  cannot call"
    )]
    fn a_number_is_read_while_the_context_is_held() {
        let reader = c_reader().expect("the test binary's region and its C locale");
        // SAFETY: a NUL-terminated literal and no end, and the locale is the test binary's
        // context's, which is never let go while the test runs.
        let read = || unsafe { reader.strtod(c"1.5".as_ptr(), core::ptr::null_mut()) };
        assert_eq!(RESERVED.with(|_| read()), 1.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_capi_coop::arena::ArenaMemory;

    /// A block is its bytes rounded up to a slot's alignment, at least one alignment, and a size the
    /// address space cannot round is held at the largest multiple. Turned red by a block one
    /// alignment too small or too large at an edge.
    #[test]
    fn a_block_is_its_bytes_rounded_up_to_a_slot() {
        assert_eq!(block_of(0), SLOT_ALIGN);
        assert_eq!(block_of(1), SLOT_ALIGN);
        assert_eq!(block_of(SLOT_ALIGN), SLOT_ALIGN);
        assert_eq!(block_of(SLOT_ALIGN + 1), 2 * SLOT_ALIGN);
        assert_eq!(block_of(1040), 1040);
        assert_eq!(block_of(1041), 1056);
        assert_eq!(block_of(usize::MAX), usize::MAX - (SLOT_ALIGN - 1));
        assert_eq!(block_of(usize::MAX) % SLOT_ALIGN, 0);
    }

    /// The test binary reserves what a program holds where its memory is taken whole once for each test its runner runs at once,
    /// every count scaled and none left out, so the tests that each hold what a program may hold,
    /// a config while their open reads it among them, find room beside one another. Turned red by
    /// a first plan of the test binary that is the build's alone (on a runner of more than one
    /// thread), or a scaling that leaves a count as it was.
    #[test]
    fn the_test_binary_reserves_the_builds_counts_for_each_test_at_once() {
        let programs = crate::test_heap::uncounted(test_runner::threads);
        assert!(programs >= 1, "a runner runs one test at least");
        let built = LEAST_PLAN.expect("the least counts make pools");
        for kind in [Kind::Config, Kind::Sample, Kind::Encoding] {
            let first = first_plan().expect("the test binary's counts make pools");
            assert_eq!(
                first.slots()[kind as usize],
                built.slots()[kind as usize].saturating_mul(programs),
                "{kind:?}"
            );
        }
        let one = Counts {
            sessions: 1,
            samples: 7,
            replies: 8,
            queries: 9,
            configs: 10,
            hellos: 11,
            payload_bytes: 14,
            encodings: 17,
            gets: 18,
            advanced_publishers: 23,
            advanced_subscribers: 24,
            #[cfg(feature = "object-pool")]
            cancellation_tokens: Some(25),
        };
        assert_eq!(
            one.times(3),
            Counts {
                sessions: 3,
                samples: 21,
                replies: 24,
                queries: 27,
                configs: 30,
                hellos: 33,
                payload_bytes: 42,
                encodings: 51,
                gets: 54,
                advanced_publishers: 69,
                advanced_subscribers: 72,
                #[cfg(feature = "object-pool")]
                cancellation_tokens: Some(75),
            }
        );
        assert_eq!(
            one.times(usize::MAX).configs,
            usize::MAX,
            "held at the largest"
        );
    }

    /// The largest payload block holds the largest message a session hands a program, whichever
    /// of the rejoining ceiling and the two batches is the largest, the longest key the session
    /// holds beside it, and its head. Turned red by a largest block sized by the message or the
    /// key alone, or without the head.
    #[test]
    fn the_largest_block_holds_the_largest_message_and_its_head() {
        let message = caps::PICO_FRAG_MAX_BYTES
            .max(caps::PICO_UNICAST_BATCH_BYTES)
            .max(caps::PICO_MULTICAST_BATCH_BYTES);
        assert_eq!(LARGEST_MESSAGE, message);
        let largest = message + caps::MAX_KEYEXPR_BYTES;
        assert!(LARGEST_BLOCK >= largest + crate::bytes::HEAD);
        assert!(LARGEST_BLOCK < largest + crate::bytes::HEAD + SLOT_ALIGN);
        assert_eq!(larger(3, 5), 5);
        assert_eq!(larger(5, 3), 5);
    }

    /// The payload arena is one pool after the kinds', of the bytes the counts state and no slot,
    /// whose size marks it kept, and no kind's pool is touched. Turned red by an arena laid as
    /// slots, or bytes that land in a kind's pool.
    #[test]
    fn the_payload_arena_is_one_pool_of_bytes_after_the_kinds() {
        let plan = Plan::laid(&Counts {
            payload_bytes: 4096,
            ..Counts::NONE
        });
        assert_eq!(plan.arena_bytes(), 4096);
        assert_eq!(plan.slots()[PAYLOAD_POOL], 4096);
        assert_eq!(
            plan.classes[PAYLOAD_POOL].count, 0,
            "the arena lays no slot"
        );
        assert_eq!(plan.sizes()[PAYLOAD_POOL], SLOT_ALIGN);
        assert_eq!(kept(PAYLOAD_POOL), Some(PAYLOAD_POOL));
        assert_eq!(
            plan.slots()[..KINDS],
            [0; KINDS],
            "no kind's pool is touched"
        );
        assert_eq!(plan.bytes(), Ok(4096), "the arena's alone");
    }

    /// Memory for pools in a test, aligned as a slot.
    #[repr(C, align(16))]
    struct Memory([u8; 512]);

    fn counts() -> Counts {
        Counts::default()
    }

    /// `put` writes the one element it names and no other, and a place past the row's end writes
    /// nothing. Turned red by a walk that stops one element early or late.
    #[test]
    fn put_writes_the_element_it_names_and_nothing_past_the_row() {
        let mut row = [0usize; 4];
        put(&mut row, 0, 7);
        put(&mut row, 3, 9);
        assert_eq!(row, [7, 0, 0, 9]);
        put(&mut row, 4, 5);
        put(&mut row, usize::MAX, 5);
        assert_eq!(row, [7, 0, 0, 9], "a place past the end writes nothing");
        const PUT: [usize; 3] = {
            let mut row = [0usize; 3];
            put(&mut row, 1, 2);
            row
        };
        assert_eq!(PUT, [0, 2, 0], "it runs when the build is compiled");
    }

    /// A plan of `slots` slots of `size` bytes for each kind named.
    fn plan_of(kinds: &[(Kind, usize, usize)]) -> Plan {
        let mut plan = Plan {
            classes: [ChunkClass::default(); POOLS],
            payload_bytes: 0,
            table: ChunkPlan::NONE,
        };
        for &(kind, slots, size) in kinds {
            plan.classes[kind as usize] = ChunkClass { size, count: slots };
        }
        with_table(plan)
    }

    /// `plan` with the table its classes lay, as checking it makes it, or a table of no chunk
    /// for classes no table is laid by, whatever else it holds.
    fn with_table(mut plan: Plan) -> Plan {
        plan.table = table_of(&plan.classes, plan.payload_bytes).unwrap_or(ChunkPlan::NONE);
        plan
    }

    const BOUNDED: Bounds = Bounds {
        gets: Some(8),
        advanced_publishers: Some(10),
        advanced_subscribers: Some(11),
    };

    const UNBOUNDED: Bounds = Bounds {
        gets: None,
        advanced_publishers: None,
        advanced_subscribers: None,
    };

    /// An object takes the smallest slot that holds it; one larger than the largest slot, or
    /// aligned past a slot, has none.
    #[test]
    fn an_object_takes_the_smallest_slot_that_holds_it() {
        assert_eq!(class_of(1, 1), Some(0));
        assert_eq!(class_of(16, 8), Some(0));
        assert_eq!(class_of(17, 8), Some(1));
        assert_eq!(class_of(100, 16), Some(3));
        assert_eq!(class_of(16 * 1024, 8), Some(CLASSES - 1));
        assert_eq!(class_of(16 * 1024 + 1, 8), None);
        assert_eq!(class_of(16, 32), None);
    }

    /// The class of every size up to past the largest slot is the first whose slot holds it.
    #[test]
    fn a_class_is_the_first_whose_slot_holds_the_size() {
        for size in 0..=slot_bytes(CLASSES - 1) + 1 {
            let first = (0..CLASSES).find(|&class| size <= slot_bytes(class));
            assert_eq!(class_of(size, 1), first, "size {size}");
        }
        assert_eq!(class_of(0, 1), Some(0));
        assert_eq!(class_of(32, 1), Some(1));
        assert_eq!(class_of(33, 1), Some(2));
        assert_eq!(class_of(usize::MAX, 1), None);
    }

    /// An object takes a slot of its own size, rounded up to the alignment of a slot, whichever
    /// class reports it; one larger than the largest class is counted after the last class; one of
    /// no bytes takes the alignment, where a free slot keeps its link.
    #[test]
    fn an_object_takes_a_slot_of_its_own_size() {
        assert_eq!(slot_size::<[u8; 100]>(), 112);
        assert_eq!(slot_size::<[u8; 112]>(), 112);
        assert_eq!(slot_size::<()>(), SLOT_ALIGN);
        assert_eq!(count_of(112), 3, "reported by the class of 128");
        assert_eq!(slot_size::<[u8; 16 * 1024]>(), 16 * 1024);
        assert_eq!(slot_size::<[u8; 16 * 1024 + 1]>(), 16 * 1024 + 16);
        assert_eq!(count_of(16 * 1024), CLASSES - 1);
        assert_eq!(count_of(16 * 1024 + 16), CLASSES);
        let config = slot_size::<crate::config::ConfigState>();
        assert!(config >= core::mem::size_of::<crate::config::ConfigState>());
        assert_eq!(config % SLOT_ALIGN, 0);
    }

    /// A bounded count left at zero takes its limit's bound, one stated above it is held to it,
    /// one under it is kept, and each is per session.
    #[test]
    fn an_entity_count_is_held_to_the_bound_of_its_limit_per_session() {
        let stated = Counts {
            sessions: 2,
            ..counts()
        };
        for (gets, held) in [(0, 16), (2, 4), (12, 16)] {
            let objects =
                resolve(&Counts { gets, ..stated }, &BOUNDED).expect("every count is bounded");
            assert_eq!(objects.sessions, 2);
            // A build that asks nothing holds none.
            let held = if cfg!(feature = "query") { held } else { 0 };
            assert_eq!(objects.gets, held, "{gets} stated, eight the bound");
        }
    }

    /// The cancellation tokens a program states are its own, for all sessions together, zero for
    /// none; a program whose counts end before them holds one for each get its sessions hold
    /// pending, and its tokens have a pool of their own, of slots of a token's lodging. Turned red
    /// by a count left unread for the gets' (`resolve`), or a pool the tokens do not have
    /// (`Plan::listed`).
    #[cfg(all(feature = "object-pool", feature = "query"))]
    #[test]
    fn a_programs_tokens_are_as_stated_or_one_for_each_pending_get() {
        let unstated = Counts {
            sessions: 2,
            gets: 2,
            cancellation_tokens: None,
            ..counts()
        };
        let objects = resolve(&unstated, &BOUNDED).expect("every count is bounded");
        assert_eq!(objects.cancellation_tokens, Some(objects.gets));
        for stated in [0, 5] {
            let objects = resolve(
                &Counts {
                    cancellation_tokens: Some(stated),
                    ..unstated
                },
                &BOUNDED,
            )
            .expect("every count is bounded");
            assert_eq!(objects.cancellation_tokens, Some(stated));
        }
        let plan = Plan::of(&Counts {
            cancellation_tokens: Some(3),
            ..Counts::NONE
        })
        .expect("three tokens are a plan");
        let token =
            slot_size::<wz_capi_port::lodge::Lodging<crate::cancellation::CancellationToken>>();
        assert_eq!(plan.slots()[Kind::CancellationToken as usize], 3);
        assert_eq!(plan.sizes()[Kind::CancellationToken as usize], token);
        assert_eq!(plan.slots().iter().sum::<usize>(), 3, "no other pool");
        assert_eq!(plan.bytes(), Ok(3 * token + mark_bytes(3)));
        let built = BUILT_PLAN.expect("the build's counts make pools");
        assert_eq!(
            built.slots()[Kind::CancellationToken as usize],
            BUILT_TOKENS,
            "the build's own"
        );
    }

    /// What no limit bounds is as stated, for all sessions together; the kept hellos only in a build
    /// that scouts.
    #[test]
    fn what_no_limit_bounds_is_as_stated() {
        let stated = Counts {
            sessions: 3,
            samples: 5,
            replies: 6,
            queries: 7,
            configs: 9,
            hellos: 10,
            payload_bytes: 11,
            encodings: 12,
            gets: 1,
            advanced_publishers: 1,
            advanced_subscribers: 1,
            #[cfg(feature = "object-pool")]
            cancellation_tokens: Some(16),
        };
        let objects = resolve(&stated, &UNBOUNDED).expect("every count is stated");
        assert_eq!(
            (
                objects.samples,
                objects.replies,
                objects.queries,
                objects.configs
            ),
            (5, 6, 7, 9)
        );
        let scouts = cfg!(any(feature = "scout", feature = "scout-mcu"));
        assert_eq!(objects.hellos, if scouts { 10 } else { 0 });
        assert_eq!(objects.payload_bytes, 11);
        assert_eq!(objects.encodings, 12);
        #[cfg(feature = "object-pool")]
        assert_eq!(
            objects.cancellation_tokens,
            Some(16),
            "for all sessions together"
        );
    }

    /// A bounded count left at zero whose limit holds no bound is refused, in a build that has an
    /// entity a limit bounds; with no session no entity is asked for, so nothing is refused.
    #[test]
    fn a_count_left_at_zero_whose_limit_holds_no_bound_is_refused() {
        let stated = Counts {
            sessions: 1,
            ..counts()
        };
        let bounded_entity = cfg!(any(
            feature = "query",
            feature = "liveliness-get",
            feature = "advanced"
        ));
        if bounded_entity {
            assert_eq!(resolve(&stated, &UNBOUNDED), Err(Unplanned::Unbounded));
        } else {
            assert!(
                resolve(&stated, &UNBOUNDED).is_ok(),
                "no entity is asked for"
            );
        }
        let no_session = Counts {
            configs: 1,
            ..counts()
        };
        let objects = resolve(&no_session, &UNBOUNDED).expect("no entity is asked for");
        assert_eq!(objects.gets, 0);
    }

    /// Counts past the address space are refused.
    #[test]
    fn counts_past_the_address_space_are_refused() {
        let stated = Counts {
            sessions: usize::MAX,
            gets: 2,
            ..counts()
        };
        if cfg!(feature = "query") {
            assert_eq!(resolve(&stated, &BOUNDED), Err(Unplanned::TooLarge));
        } else {
            assert!(
                resolve(&stated, &BOUNDED).is_ok(),
                "a build that asks for no get counts none"
            );
        }
        let configs = Counts {
            configs: usize::MAX,
            ..counts()
        };
        assert_eq!(Plan::of(&configs), Err(Unplanned::TooLarge));
    }

    /// Counts of nothing make no pool.
    #[test]
    fn counts_of_nothing_make_no_pool() {
        assert_eq!(Plan::of(&counts()), Err(Unplanned::Empty));
    }

    /// Each kind has a pool of its own, of slots of its object's size, and the bytes are the slots
    /// times their size.
    #[test]
    fn each_kind_has_a_pool_of_its_own_size() {
        let objects = Counts {
            samples: 3,
            configs: 2,
            encodings: 4,
            ..counts()
        };
        let plan = Plan::of(&objects).expect("three samples, two configs and four encodings");
        let sample_size = slot_size::<crate::pubsub::KeptSample>();
        let config_size = slot_size::<crate::config::ConfigState>();
        let encoding_size = slot_size::<crate::encoding::HeldEncoding>();
        assert_eq!(plan.slots()[Kind::Sample as usize], 3);
        assert_eq!(plan.sizes()[Kind::Sample as usize], sample_size);
        assert_eq!(plan.slots()[Kind::Config as usize], 2);
        assert_eq!(plan.sizes()[Kind::Config as usize], config_size);
        assert_eq!(plan.slots()[Kind::Encoding as usize], 4);
        assert_eq!(plan.sizes()[Kind::Encoding as usize], encoding_size);
        assert_eq!(plan.slots().iter().sum::<usize>(), 9);
        assert_eq!(
            plan.bytes(),
            Ok(3 * sample_size + 2 * config_size + 4 * encoding_size + 3 * SLOT_ALIGN),
            "each pool's marks in one alignment of a slot before its slots"
        );
    }

    /// Two kinds whose objects share a size keep the counts stated for each: a full pool of one
    /// refuses its object while the other's has a free slot of the same size.
    #[test]
    fn a_kind_never_takes_a_slot_of_another_kind_of_the_same_size() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Sample, 1, 16), (Kind::Config, 1, 16)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, false) };

        let sample = pools.take(Kind::Sample, 16).expect("the one sample slot");
        assert_eq!(
            pools.take(Kind::Sample, 16),
            None,
            "the sample pool is full, whatever the publisher pool holds"
        );
        let publisher = pools
            .take(Kind::Config, 16)
            .expect("the publisher's own slot");
        assert_ne!(sample, publisher);
        let report = pools.report(0);
        assert_eq!((report.slots, report.in_use, report.refused), (2, 2, 1));
        assert!(pools.give_back(publisher));
        assert_eq!(pools.take(Kind::Sample, 16), None, "still none of its own");
        assert!(pools.give_back(sample));
        assert_eq!(pools.take(Kind::Sample, 16), Some(sample));
        assert!(pools.give_back(sample));
        assert_eq!(pools.held(), 0);
    }

    /// A slot given back twice, as a handle copied and dropped twice gives it, stays the pools' and
    /// is refused the second time, whether the pool was full before it, holds another slot or holds
    /// none: its free list and its counts are as the first give left them, so each slot is handed
    /// out once. What a holder wrote in its slot decides nothing. Turned red by a give that asks no
    /// mark (the slot is handed out twice), a mark a give leaves set, one laid from memory not
    /// cleared, or a refusal handed to the heap.
    #[test]
    fn a_slot_given_back_twice_is_refused_and_handed_out_once() {
        let mut memory = Memory([0xA5; 512]);
        let plan = plan_of(&[(Kind::Sample, 2, 16)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, false) };
        assert!(pools.give_back(base), "the pools' place, never handed out");
        assert_eq!(pools.held(), 0);
        for byte in [0u8, 0xFF] {
            let first = pools.take(Kind::Sample, 16).expect("a free slot");
            let second = pools.take(Kind::Sample, 16).expect("a free slot");
            assert_eq!(pools.take(Kind::Sample, 16), None, "the pool is full");
            for slot in [first, second] {
                // SAFETY: the slot is held here, of sixteen bytes.
                unsafe { slot.write_bytes(byte, 16) };
            }
            assert!(pools.give_back(first));
            assert!(pools.give_back(first), "the pools' place, never the heap's");
            assert_eq!(pools.held(), 1, "the refusal counts nothing");
            assert_eq!(pools.report(0).in_use, 1);
            assert_eq!(pools.take(Kind::Sample, 16), Some(first));
            assert_eq!(pools.take(Kind::Sample, 16), None, "both slots held");
            assert!(pools.give_back(first) && pools.give_back(second));
            assert!(pools.give_back(second), "refused with no slot held");
            assert_eq!((pools.held(), pools.report(0).in_use), (0, 0));
        }
    }

    /// A pool's slots are marked each in a bit of its own, among the marks laid just before the
    /// pool's slots. Turned red by a mark found in another pool's marks, or a bit two slots share.
    #[test]
    fn each_slot_has_a_mark_of_its_own() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Config, 7, 16), (Kind::Sample, 10, 16)]);
        assert_eq!(
            plan.bytes(),
            Ok(17 * 16 + 2 * SLOT_ALIGN),
            "a pool's marks before its slots"
        );
        assert_eq!(mark_bytes(8 * SLOT_ALIGN), SLOT_ALIGN);
        assert_eq!(mark_bytes(8 * SLOT_ALIGN + 1), 2 * SLOT_ALIGN);
        assert_eq!(mark_bytes(0), 0);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, true) };
        let mut held = alloc::vec::Vec::new();
        for (kind, slots) in [(Kind::Config, 7), (Kind::Sample, 10)] {
            held.extend((0..slots).map(|_| pools.take(kind, 16).expect("a free slot")));
        }
        for (gone, &slot) in held.iter().enumerate() {
            assert!(pools.give_back(slot));
            assert!(pools.give_back(slot));
            assert_eq!(pools.held(), held.len() - gone - 1);
        }
    }

    /// A place goes back to the pool it lies in, found by where the pools end: past a pool of no
    /// slots, to the next one. Turned red by a search that stops at the empty pool or the one
    /// before it.
    #[test]
    fn a_place_goes_back_to_the_pool_it_lies_in_past_an_empty_one() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Config, 2, 16), (Kind::Sample, 1, 64)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, false) };
        let last_publisher = {
            let _first = pools.take(Kind::Config, 16).expect("a free slot");
            pools.take(Kind::Config, 16).expect("a free slot")
        };
        let sample = pools.take(Kind::Sample, 64).expect("the one sample slot");
        assert!(pools.give_back(sample), "the sample's place is the pools'");
        assert_eq!(
            pools.take(Kind::Sample, 64),
            Some(sample),
            "it went back to its own pool, past the empty one"
        );
        assert!(pools.give_back(last_publisher));
        assert_eq!(pools.take(Kind::Config, 16), Some(last_publisher));
        assert_eq!(pools.take(Kind::Config, 16), None, "no slot of its own");
    }

    /// The slots of a pool lie inside the memory, apart and aligned; a full pool refuses and
    /// counts it; a slot given back is the next one taken; a place outside is not the pools', and
    /// one inside a slot is theirs and gives nothing back.
    #[test]
    fn a_full_pool_refuses_and_a_slot_given_back_is_taken_again() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Config, 2, 16), (Kind::Sample, 3, 64)]);
        let bytes = plan.bytes().expect("small");
        assert_eq!(
            bytes,
            2 * 16 + 3 * 64 + 2 * SLOT_ALIGN,
            "the slots and each pool's marks"
        );
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, false) };

        let first = pools.take(Kind::Config, 16).expect("a free slot");
        let second = pools.take(Kind::Config, 16).expect("a free slot");
        assert_ne!(first, second);
        assert_eq!(
            pools.take(Kind::Config, 16),
            None,
            "two slots and both are held"
        );
        let report = pools.report(0);
        assert_eq!(
            (
                report.slots,
                report.in_use,
                report.high_water,
                report.refused
            ),
            (2, 2, 2, 1)
        );

        let large: alloc::vec::Vec<_> = (0..3)
            .map(|_| pools.take(Kind::Sample, 64).expect("free"))
            .collect();
        for slot in large.iter().chain([first, second].iter()) {
            let at = slot.as_ptr() as usize - base.as_ptr() as usize;
            assert!(at < bytes, "inside the memory");
            assert_eq!(slot.as_ptr() as usize % SLOT_ALIGN, 0, "aligned");
        }
        assert_eq!(pools.held(), 5);

        assert!(pools.give_back(second));
        assert_eq!(
            pools.take(Kind::Config, 16),
            Some(second),
            "the slot given back is taken again"
        );
        // Of the pools' base: a fresh borrow of the memory would end the pointer the pools hold.
        let outside = NonNull::new(base.as_ptr().wrapping_add(bytes)).expect("an array");
        assert!(!pools.give_back(outside), "past the pools' memory");
        let mut elsewhere = 0u128;
        assert!(!pools.give_back(NonNull::from(&mut elsewhere).cast()));
        // SAFETY: inside the slot.
        let inside = unsafe { first.add(4) };
        assert!(
            pools.give_back(inside),
            "the pools' memory, no slot's start"
        );
        assert_eq!(pools.held(), 5);
        for slot in large {
            assert!(pools.give_back(slot));
        }
        assert!(pools.give_back(first));
        assert!(pools.give_back(second));
        assert_eq!(pools.held(), 0);
        assert_eq!(pools.report(2).high_water, 3);
        assert_eq!(pools.report(0).bytes, 2 * 16);
        assert_eq!(pools.report(2).bytes, 3 * 64);
    }

    /// A class reports every pool whose slots it holds, slots of different sizes among them: its
    /// largest slot, their slots and the bytes they take, which a reader adds up to what the
    /// reservation took.
    #[test]
    fn a_class_reports_the_bytes_of_slots_smaller_than_its_own() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Sample, 2, 48), (Kind::Config, 1, 64)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let pools = unsafe { Pools::over(base, &plan, false) };
        let report = pools.report(count_of(48));
        assert_eq!(count_of(48), count_of(64), "one class holds both");
        assert_eq!(
            (report.slot_bytes, report.slots, report.bytes),
            (64, 3, 2 * 48 + 64)
        );
        assert_eq!(
            plan.bytes(),
            Ok(report.bytes + 2 * SLOT_ALIGN),
            "the slots and each pool's marks"
        );
    }

    /// A class past the last the pools count reports no slot and nothing held, its slot size
    /// alone.
    #[test]
    fn a_class_past_the_counted_ones_reports_nothing_held() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Sample, 2, 48)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, false) };
        assert!(pools.take(Kind::Sample, 48).is_some());
        let report = pools.report(CLASSES + 1);
        assert_eq!(
            report,
            ClassReport {
                slot_bytes: slot_bytes(CLASSES + 1),
                ..ClassReport::default()
            }
        );
        assert_eq!(pools.report(count_of(48)).in_use, 1);
    }

    /// Laying the pools over memory not said zero writes the link of each slot and the marks; a
    /// pool hands out its slots lowest first, a slot given back before any untouched one, and
    /// refuses, counted, once all are held.
    #[test]
    fn a_pool_hands_out_untouched_slots_in_order_and_lays_one_link_in_each() {
        let mut memory = Memory([0xA5; 512]);
        let plan = plan_of(&[(Kind::Config, 3, 16)]);
        let bytes = plan.bytes().expect("small");
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, false) };
        // SAFETY: the pools' memory, read through the pointer they were laid over.
        let laid = unsafe { core::slice::from_raw_parts(base.as_ptr(), bytes) };
        let (marks, slots) = laid.split_at(SLOT_ALIGN);
        for (at, &byte) in slots.iter().enumerate() {
            let link = at % 16 < wz_heap::chunks::LINK_BYTES;
            assert_eq!(byte == 0, link, "byte {at}: a slot's link and nothing else");
        }
        assert_eq!(marks, [0; SLOT_ALIGN], "no slot is out");
        let slot = |index: usize| {
            // SAFETY: the slots lie within the memory, past the pool's marks.
            NonNull::new(unsafe { base.as_ptr().add(SLOT_ALIGN + index * 16) })
                .expect("in the array")
        };
        let first = pools.take(Kind::Config, 16).expect("an untouched slot");
        assert_eq!(first, slot(0), "the lowest untouched slot first");
        assert_eq!(pools.take(Kind::Config, 16), Some(slot(1)));
        assert!(pools.give_back(first));
        assert_eq!(
            pools.take(Kind::Config, 16),
            Some(first),
            "a slot given back is taken before an untouched one"
        );
        assert_eq!(pools.take(Kind::Config, 16), Some(slot(2)));
        assert_eq!(pools.take(Kind::Config, 16), None, "three slots, all held");
        assert_eq!(pools.report(0).refused, 1);
        for index in 0..3 {
            assert!(pools.give_back(slot(index)));
        }
        assert_eq!(pools.held(), 0);
    }

    /// A pool of slots past the largest class lays and takes them as any other, is counted after
    /// the last class, and is reported by none.
    #[test]
    fn a_pool_past_the_largest_class_is_reported_by_no_class() {
        let size = slot_bytes(CLASSES - 1) + SLOT_ALIGN;
        let plan = plan_of(&[(Kind::Config, 2, size)]);
        let bytes = plan.bytes().expect("two slots");
        let layout = Layout::from_size_align(bytes, SLOT_ALIGN).expect("a layout");
        // SAFETY: the layout is not of zero bytes.
        let base = NonNull::new(unsafe { alloc::alloc::alloc(layout) }).expect("the test's heap");
        // SAFETY: the allocation is this layout's, as long as the plan, given back after the pools.
        let mut pools = unsafe { Pools::over(base, &plan, false) };
        let first = pools.take(Kind::Config, size).expect("a slot");
        let second = pools.take(Kind::Config, size).expect("a slot");
        assert_eq!(second.as_ptr() as usize - first.as_ptr() as usize, size);
        assert_eq!(pools.take(Kind::Config, size), None, "two and no more");
        assert_eq!(pools.held(), 2);
        for class in 0..CLASSES {
            assert_eq!(pools.report(class).slots, 0, "class {class}");
        }
        assert_eq!(pools.counts[CLASSES].refused, 1);
        assert!(pools.give_back(first));
        assert!(pools.give_back(second));
        assert_eq!(pools.held(), 0);
        // SAFETY: the allocation is this layout's, and nothing uses it after.
        unsafe { Origin::Heap(layout).free(base) };
    }

    /// The region is laid where the reservation holds it as a reservation of the same plan laid
    /// aside lays it, every pool of the plan in it, and once: the next asking finds the same
    /// region. Turned red by a region laid again for each asking, one that leaves a pool of the
    /// plan unlaid, or one of a plan other than the first object's.
    #[test]
    fn the_region_is_laid_where_it_is_held_whole_and_once() {
        let plan = first_plan().expect("the test binary's counts make pools");
        // Memory of the program's, aligned to a slot: the pools lay a link in each of its slots.
        let bytes = plan.bytes().expect("a checked plan");
        let mut memory = alloc::vec![0u128; bytes.div_ceil(16)];
        let at = NonNull::new(memory.as_mut_ptr()).expect("a vector").cast();
        // SAFETY: the memory holds the plan's bytes and is used by nothing else while it lives, and
        // the plan stands for good.
        let aside = unsafe { Pools::over(at, plan, false) };
        let mut reserved = Reserved::apart();
        let pools = reserved.region().expect("the test's heap has the memory");
        let base = pools.table.base();
        assert_eq!(pools.table.bytes(), aside.table.bytes());
        assert_eq!(pools.arena_bytes, aside.arena_bytes);
        assert_eq!(Ok(pools.table.bytes() + pools.arena_bytes), plan.bytes());
        for (pool, &slots) in plan.slots().iter().enumerate() {
            let laid = |pools: &Pools| {
                (
                    pools.table.size(pool),
                    pools.table.capacity(pool),
                    pools.table.free_in(pool),
                )
            };
            assert_eq!(laid(pools), laid(&aside));
            assert_eq!(
                pools.slots_of(pool),
                slots,
                "every pool of the plan lies in the region, a payload pool's in its arena"
            );
        }
        assert_eq!(pools.held(), 0);
        assert_eq!(
            reserved.region().map(|pools| pools.table.base()),
            Some(base)
        );
    }

    /// Pools of a program's counts read their plan in their own context, and keep what it states once
    /// the plan their reservation was asked by is gone. Turned red by pools that read the caller's
    /// plan.
    #[test]
    fn pools_of_stated_counts_keep_their_plan_themselves() {
        let stated = Counts {
            samples: 2,
            ..Counts::default()
        };
        let mut reserved = {
            let plan = alloc::boxed::Box::new(Plan::of(&stated).expect("two samples"));
            reserve_from_heap(&plan).expect("the test's heap has the memory")
        };
        let pools = reserved.pools_mut().expect("laid");
        let kind = Kind::Sample as usize;
        assert_eq!(pools.table.capacity(kind), 2);
        assert_eq!(pools.table.capacity(Kind::Config as usize), 0);
        let size = pools.table.size(kind);
        let slot = pools.take(Kind::Sample, size).expect("a slot");
        assert!(pools.take(Kind::Sample, size).is_some());
        assert_eq!(pools.take(Kind::Sample, size), None, "as many as stated");
        assert!(pools.give_back(slot));
        assert_eq!(pools.take(Kind::Sample, size), Some(slot));
    }

    /// The context makes the C locale as it is laid, and a number is read in it with a point.
    /// Turned red by a lay that leaves the locale out (`Reserved::lay`), or a locale whose radix
    /// is not the C one.
    #[cfg(all(feature = "advanced", feature = "os-host", any(unix, windows)))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads numbers with the C library's strtod_l, which the interpreter \
                  cannot call"
    )]
    fn the_context_makes_the_c_locale_as_it_is_laid() {
        let plan = LEAST_PLAN.expect("the least counts make pools");
        let mut reserved = reserve_from_heap(&plan).expect("the test's heap has the memory");
        let read = reserved.c_locale().map(|locale| {
            // SAFETY: a NUL-terminated literal and no end, and the locale is the context's, which
            // `reserved` holds.
            unsafe {
                locale
                    .reader()
                    .strtod(c"1.5".as_ptr(), core::ptr::null_mut())
            }
        });
        assert_eq!(read, Some(1.5));
    }

    /// No C locale is read where the build's memory has no region to give. Turned red by a
    /// locale read with no context laid.
    #[cfg(all(feature = "advanced", feature = "os-host", any(unix, windows)))]
    #[test]
    fn no_c_locale_is_read_where_no_region_is_reserved() {
        let mut reserved = Reserved::apart_from(|_| None);
        assert!(reserved.c_locale().is_none());
    }

    /// The default pools hold in any memory what a pico program holds when the largest channel zenoh-pico's
    /// examples and API tests open for a kind is full: its sixteen elements
    /// (`vendor/zenoh-pico/examples/unix/c11/z_querier.c` @
    /// `z_fifo_channel_reply_new(&closure, &handler, 16);`), the one handed to it while it is full
    /// and the one the program took. A build that states its own count is held to its own measure.
    #[test]
    fn the_default_pools_hold_a_full_channel_of_sixteen_and_two_more() {
        const HELD_BY_A_FULL_CHANNEL: usize = 16 + 1 + 1;
        let plan = LEAST_PLAN.expect("the least counts make pools");
        let mut reserved = reserve_from_heap(&plan).expect("the test's heap has the memory");
        let pools = reserved.pools_mut().expect("laid");
        let mut check = |kind: Kind, stated: Option<&str>| {
            if stated.is_some() {
                return;
            }
            let size = plan.sizes()[kind as usize];
            let taken: alloc::vec::Vec<Option<NonNull<u8>>> = (0..HELD_BY_A_FULL_CHANNEL)
                .map(|_| pools.take(kind, size))
                .collect();
            let held = taken.iter().filter(|slot| slot.is_some()).count();
            for slot in taken.into_iter().flatten() {
                assert!(pools.give_back(slot), "{kind:?}: its slot goes back");
            }
            assert_eq!(
                held, HELD_BY_A_FULL_CHANNEL,
                "{kind:?}: a full channel of sixteen, one handed in and one taken"
            );
        };
        check(Kind::Sample, option_env!("WZ_LIMIT_HELD_SAMPLES"));
        #[cfg(feature = "query")]
        check(Kind::Reply, option_env!("WZ_LIMIT_HELD_REPLIES"));
        #[cfg(feature = "queryable")]
        check(Kind::Query, option_env!("WZ_LIMIT_HELD_QUERIES"));
    }

    /// The plan the library was compiled with is the one the build's counts make when worked out
    /// as a program runs: making the planning `const` changed where it is evaluated, not what.
    #[test]
    fn the_plan_worked_out_when_compiled_is_the_one_the_counts_make() {
        assert_eq!(
            BUILT_PLAN,
            built_counts().and_then(|objects| Plan::of_the_build(&objects))
        );
        assert!(BUILT_PLAN.is_ok(), "the build's counts make pools");
    }

    /// A slot's bytes are its pool's whatever the counts, so a plan takes them whole from the
    /// build's: the plan of no object, of the build's counts and of one sample and one config each
    /// lists the same sizes, and laying it is listing it. Turned red by a pool whose slot's bytes
    /// hang on its count, or a laid plan whose sizes are not the listing's.
    #[test]
    fn a_plans_slot_sizes_are_the_builds_whatever_its_counts() {
        let built = built_counts().expect("the build's counts make pools");
        let ones = Counts {
            samples: 1,
            configs: 1,
            ..Counts::NONE
        };
        for objects in [Counts::NONE, built, ones] {
            let listed = Plan::listed(&objects);
            assert_eq!(
                listed.classes.map(|class| class.size),
                Plan::SIZES.map(|class| class.size),
                "{objects:?}"
            );
            assert_eq!(Plan::laid(&objects), listed, "{objects:?}");
        }
    }

    /// The plan an open lays is the one every entity's count makes: no entity lies in the process
    /// pools, so the limits a session opens under change nothing an open lays. Under the limits a
    /// session opens with and the build's, each held value at the build's, none or one, and an
    /// entity limit lowered, the declared keys' among them, wherever the full counts make pools.
    /// Turned red by a pool `open_plan` sizes from a count other than its own, or one it leaves
    /// out, or by a pool an entity's limit sizes.
    #[test]
    fn an_opens_plan_is_the_one_its_full_counts_make() {
        let mut lowered = session_limits();
        let mut limits = alloc::vec![session_limits(), SessionLimits::BUILD];
        if lowered
            .select_max_declared_keyexprs(Quota::at_most(1))
            .is_ok()
        {
            limits.push(lowered);
        }
        if lowered
            .select_max_pending_queries(Quota::at_most(1))
            .is_ok()
        {
            limits.push(lowered);
        }
        let mut compared = 0;
        for limits in &limits {
            for held in [Held::BUILD, Held::LEAST, Held([0; HELD]), Held([1; HELD])] {
                let Ok(objects) = counts_of(limits, &held) else {
                    continue;
                };
                assert_eq!(
                    open_plan(&held),
                    Plan::laid(&objects).with_the_builds_dictionaries(),
                    "{limits:?} {held:?}"
                );
                compared += 1;
            }
        }
        assert!(compared >= 3, "the opening limits' counts make pools");
    }

    /// The build's counts: its sessions, each holding as many of each entity as the session's
    /// limits admit within the build's values, and the held values' own limits.
    #[test]
    fn the_build_counts_are_the_builds_limits() {
        let objects = built_counts().expect("the build's counts make pools");
        assert_eq!(objects.sessions, caps::HELD_SESSIONS);
        assert_eq!(
            (
                objects.samples,
                objects.replies,
                objects.queries,
                objects.configs
            ),
            (
                most(caps::HELD_SAMPLES, LEAST_SAMPLES),
                most(caps::HELD_REPLIES, LEAST_REPLIES),
                most(caps::HELD_QUERIES, LEAST_QUERIES),
                caps::HELD_CONFIGS
            )
        );
        let scouts = cfg!(any(feature = "scout", feature = "scout-mcu"));
        assert_eq!(objects.hellos, if scouts { caps::HELD_HELLOS } else { 0 });
        assert_eq!(
            objects.payload_bytes,
            most(caps::HELD_PAYLOAD_BYTES, LEAST_PAYLOAD_BYTES)
        );
        assert_eq!(objects.encodings, caps::HELD_ENCODINGS);
    }

    /// Each pool of the plan of an open that states nothing takes as many objects as its count and
    /// refuses, counted, the one past it; every slot given back, the pools hold nothing.
    #[test]
    fn each_pool_of_the_build_takes_its_count_and_refuses_one_more() {
        let plan = LEAST_PLAN.expect("the least counts make pools");
        let mut reserved = reserve_from_heap(&plan).expect("the test's heap has the memory");
        let pools = reserved.pools_mut().expect("laid");
        let mut check = |kind: Kind| {
            let count = plan.slots()[kind as usize];
            let size = plan.sizes()[kind as usize];
            let taken: alloc::vec::Vec<NonNull<u8>> = (0..count)
                .map(|_| pools.take(kind, size).expect("a slot within its count"))
                .collect();
            let refused = pools.counts[count_of(size)].refused;
            assert_eq!(
                pools.take(kind, size),
                None,
                "{kind:?}: one past its count is refused"
            );
            assert_eq!(
                pools.counts[count_of(size)].refused,
                refused + 1,
                "and counted"
            );
            for slot in taken {
                assert!(pools.give_back(slot), "{kind:?}: its slot goes back");
            }
        };
        check(Kind::Sample);
        #[cfg(feature = "query")]
        check(Kind::Reply);
        #[cfg(feature = "queryable")]
        check(Kind::Query);
        check(Kind::Config);
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        check(Kind::Hello);
        check(Kind::Encoding);
        assert_eq!(pools.held(), 0);
    }

    /// The bound an entity takes of `value`, the limit a session opens under, where `build` is
    /// the build's value of it: the build's value for a limit left open, the limit for one closed
    /// at or under the build's value, and none for one over it or a build that states no bound.
    fn bound_within(value: Quota, build: usize) -> Option<usize> {
        let build = Quota::at_most(build).most();
        match (value.most(), build) {
            (_, None) => None,
            (None, Some(build)) => Some(build),
            (Some(value), Some(build)) => (value <= build).then_some(value),
        }
    }

    /// The limits a session opens under are read where they bound an entity, each within the
    /// build's value of it: an open limit takes the build's value, a closed one itself, and one
    /// over the build's value none. Turned red by a bound read off the limit alone, which leaves an
    /// open limit unbounded, or by one that takes the build's value over a closed limit.
    #[test]
    fn the_bounds_are_the_limits_of_the_session() {
        assert_eq!(
            each::<16>(Quota::UNBOUNDED),
            Some(16),
            "open: the build's value"
        );
        assert_eq!(each::<16>(Quota::at_most(3)), Some(3), "closed: the limit");
        assert_eq!(
            each::<16>(Quota::at_most(16)),
            Some(16),
            "closed at the build's value"
        );
        assert_eq!(
            each::<16>(Quota::at_most(17)),
            None,
            "over the build's value"
        );

        let limits = session_limits();
        let bounds = Bounds::of(&limits);
        assert_eq!(
            bounds.gets,
            bound_within(limits.max_pending_queries(), caps::MAX_PENDING_QUERIES)
        );
        assert_eq!(
            bounds.advanced_publishers,
            bound_within(
                limits.max_advanced_publishers(),
                caps::MAX_ADVANCED_PUBLISHERS
            )
        );
        assert_eq!(
            bounds.advanced_subscribers,
            bound_within(
                limits.max_advanced_subscribers(),
                caps::MAX_ADVANCED_SUBSCRIBERS
            )
        );
    }

    /// Pools of no slot, over no memory.
    fn no_pools() -> Pools {
        static NONE: Plan = Plan {
            classes: [ChunkClass { size: 0, count: 0 }; POOLS],
            payload_bytes: 0,
            table: ChunkPlan::NONE,
        };
        // SAFETY: the plan is of no byte, so the memory it is laid over is none, aligned to a slot,
        // and it stands for good.
        unsafe { Pools::over(NonNull::<Memory>::dangling().cast(), &NONE, true) }
    }

    /// The plan of `kinds` and a payload arena of `bytes` bytes after them, whose pool keeps the
    /// size a build's plan gives it.
    fn payload_plan(kinds: &[(Kind, usize, usize)], bytes: usize) -> Plan {
        let mut plan = plan_of(kinds);
        plan.classes[PAYLOAD_POOL] = Plan::SIZES[PAYLOAD_POOL];
        plan.payload_bytes = bytes;
        with_table(plan)
    }

    /// Pools of `plan`, which outlives them, over `memory`.
    fn payload_pools(memory: &mut Memory, plan: &Plan) -> Pools {
        assert!(plan.bytes().expect("small") <= memory.0.len());
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else; every caller keeps
        // the plan past the pools.
        unsafe { Pools::over(base, plan, false) }
    }

    /// A payload takes a block of its own bytes from the arena after every kind's slots, of any
    /// size the arena's free blocks hold; a block given back joins its free neighbours and is taken
    /// again. Turned red by a payload refused while the arena holds it, a block given back to no
    /// arena, or a give that leaves two free neighbours apart.
    #[test]
    fn a_payload_takes_a_block_of_its_own_bytes_from_the_arena() {
        let mut memory = Memory([0; 512]);
        let plan = payload_plan(&[(Kind::Sample, 2, 32)], 256);
        let mut pools = payload_pools(&mut memory, &plan);
        let arena = pools.arena.as_ref().expect("an arena").area_bytes();
        let (small, bytes) = pools.take_payload(20, 0).expect("a block");
        assert_eq!(bytes, 32, "the least block");
        assert!(pools.lies_in_payloads(small));
        assert!(
            small.as_ptr() as usize - pools.table.base().as_ptr() as usize >= 2 * 32,
            "after the kinds' slots"
        );
        let (large, bytes) = pools.take_payload(150, 0).expect("within the arena");
        assert_eq!(bytes, 160);
        assert!(pools.give_back(small), "the block goes back to the arena");
        assert!(pools.give_back(large));
        let (whole, bytes) = pools
            .take_payload(arena, 0)
            .expect("the arena joined whole");
        assert_eq!((whole, bytes), (small, arena));
        assert_eq!(pools.held(), 1);
        assert!(pools.give_back(whole));
        assert!(
            !pools.give_back_payload(pools.table.base()),
            "a slot is no arena block"
        );
    }

    /// A payload no free block holds is refused, the free bytes left as they were, and counted in
    /// the arena's pool; one the scattered free bytes would hold is taken once its neighbours come
    /// back. The pool counts the bytes its blocks hold, now and at most, and its largest free
    /// block. Turned red by a refusal left uncounted, blocks counted rather than their bytes, or a
    /// take that changes the arena on its way to a refusal.
    #[test]
    fn a_payload_no_free_block_holds_is_refused_and_counted() {
        let mut memory = Memory([0; 512]);
        let plan = payload_plan(&[], 384);
        let mut pools = payload_pools(&mut memory, &plan);
        let arena = pools.arena.as_ref().expect("an arena").area_bytes();
        assert_eq!(pools.payload_report().largest_free, arena);
        let mut held = alloc::vec::Vec::new();
        while let Some((block, _)) = pools.take_payload(32, 0) {
            held.push(block);
        }
        assert_eq!(held.len(), arena / 32, "the arena cut in least blocks");
        let report = pools.payload_report();
        assert_eq!(report.refused, 1, "the last take's");
        assert_eq!((report.in_use, report.largest_free), (arena, 0));
        assert_eq!(pools.take_payload(100, 0), None);
        assert_eq!(pools.payload_report().refused, 2);
        assert!(pools.give_back(held[0]) && pools.give_back(held[2]));
        assert_eq!(
            pools.take_payload(48, 0),
            None,
            "two free blocks apart hold no 48 bytes"
        );
        assert_eq!(pools.payload_report().largest_free, 32);
        assert!(pools.give_back(held[1]));
        let (joined, bytes) = pools.take_payload(96, 0).expect("the three joined");
        assert_eq!((joined, bytes), (held[0], 96));
        assert_eq!(pools.payload_report().in_use, arena);
        assert!(pools.give_back(joined));
        for &block in &held[3..] {
            assert!(pools.give_back(block));
        }
        assert_eq!(pools.held(), 0);
        let report = pools.payload_report();
        assert_eq!((report.in_use, report.high_water), (0, arena));
        assert_eq!(report.largest_free, arena);
    }

    /// The payload arena is reported by its own number in bytes, all of them reserved and
    /// committed, and in no size class, whose report holds the kinds' slots alone. Turned red by a
    /// payload counted in a class, or an arena reported in blocks.
    #[test]
    fn the_payload_arena_is_reported_in_bytes_and_in_no_class() {
        let mut memory = Memory([0; 512]);
        let plan = payload_plan(&[(Kind::Sample, 1, 64)], 256);
        let mut pools = payload_pools(&mut memory, &plan);
        let (block, bytes) = pools.take_payload(20, 0).expect("a block");
        assert_eq!(pools.take_payload(4096, 0), None);
        let report = pools.payload_report();
        assert_eq!(
            (
                report.slot_bytes,
                report.slots,
                report.bytes,
                report.committed
            ),
            (1, 256, 256, 256)
        );
        assert_eq!(
            (report.in_use, report.high_water, report.refused),
            (bytes, bytes, 1)
        );
        let arena = pools.arena.as_ref().expect("an arena").area_bytes();
        assert_eq!(report.largest_free, arena - bytes);
        for class in 0..CLASSES {
            let report = pools.report(class);
            assert_eq!(report.in_use + report.refused, 0, "class {class}");
        }
        let report = pools.report(class_of(64, 1).expect("a class"));
        assert_eq!(
            (report.slots, report.bytes),
            (1, 64),
            "the sample's pool alone"
        );
        let report = pools.report(class_of(SLOT_ALIGN, 1).expect("a class"));
        assert_eq!(report.slots, 0, "the arena's pool is in no class");
        assert!(pools.give_back(block));
        let report = pools.payload_report();
        assert_eq!((report.in_use, report.high_water), (0, bytes));
    }

    /// The payload arena lies after the kinds' slots, and a plan's bytes are every pool's slots,
    /// their marks and the arena's; an arena alone is a plan. Turned red by a plan that leaves
    /// the arena or the marks out of its bytes, or refuses an arena alone.
    #[test]
    fn the_payload_arena_lies_after_the_slots() {
        let mut plan = plan_of(&[(Kind::Sample, 2, 64)]);
        plan.payload_bytes = 1040;
        assert_eq!(
            plan.bytes(),
            Ok(2 * 64 + SLOT_ALIGN + 1040),
            "the kinds' slots, their marks and the arena"
        );
        assert_eq!(Plan::of(&Counts::default()), Err(Unplanned::Empty));
        let payloads_only = Counts {
            payload_bytes: 1040,
            ..Counts::default()
        };
        assert!(Plan::of(&payloads_only).is_ok(), "an arena alone is a plan");
        let too_many = Counts {
            samples: 1,
            payload_bytes: usize::MAX,
            ..Counts::default()
        };
        assert_eq!(Plan::of(&too_many), Err(Unplanned::TooLarge));
    }

    /// Once the region is reserved nothing more is: with every allocation refused, the region is
    /// found again where it was, an open that states no held value is admitted, and a config, a
    /// sample and a payload block are taken from the one region and given back. Turned red by a
    /// pool left to be reserved at its first take, or an open that reserves.
    #[test]
    fn the_region_is_reserved_once() {
        let mut reserved = Reserved::apart();
        let base = reserved
            .region()
            .expect("the test's heap has the memory")
            .table
            .base();
        crate::test_heap::refused(|| {
            assert_eq!(reserved.admit_open(&Held::LEAST), Ok(()));
            let pools = reserved.region().expect("the region is held");
            assert_eq!(pools.table.base(), base, "and not reserved again");
            for kind in [Kind::Config, Kind::Sample] {
                if pools.table.capacity(kind as usize) > 0 {
                    let size = pools.table.size(kind as usize);
                    let slot = pools.take(kind, size).expect("a slot of the region");
                    assert!(pools.lies_in(slot));
                    assert!(pools.give_back(slot));
                }
            }
            if pools.arena.is_some() {
                let (block, _) = pools.take_payload(1, 0).expect("a block of the region");
                assert!(pools.lies_in(block));
                assert!(pools.give_back(block));
            }
        });
    }

    /// The context heads the block its region is reserved in, and the pools follow it on a slot's
    /// alignment: the pools' span starts `HEAD` past the block, the block is of the head's, the
    /// pools' and the tail's bytes, and letting the context go gives back that block. Turned red by
    /// pools laid over the head, a region sized without it, or a block given back from another
    /// address than the one reserved.
    #[test]
    fn the_context_heads_its_block_and_its_pools_follow_it() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        static BLOCK: AtomicUsize = AtomicUsize::new(0);
        static RELEASED: AtomicUsize = AtomicUsize::new(0);

        /// The allocator's memory, keeping the address of the block it reserved and of the one
        /// given back.
        struct Kept;

        impl ArenaMemory for Kept {
            fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
                let block = wz_capi_coop::arena::AllocatorMemory.reserve(layout)?;
                BLOCK.store(block.as_ptr() as usize, Ordering::SeqCst);
                Some(block)
            }

            unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
                RELEASED.store(base.as_ptr() as usize, Ordering::SeqCst);
                // SAFETY: the caller's: `reserve` gave `base` for `layout`, given back once.
                unsafe { wz_capi_coop::arena::AllocatorMemory.release(base, layout) }
            }
        }

        fn kept(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
            arena_memory(AnyMemory::of(&Kept), bytes)
        }

        assert!(HEAD >= size_of::<Context>() && HEAD.is_multiple_of(SLOT_ALIGN));
        let plan = first_plan().expect("the test binary's counts make pools");
        let tail = Tail::taken();
        let mut reserved = Reserved::apart_from(kept);
        let pools = reserved.region().expect("the test's heap has the memory");
        let block = BLOCK.load(Ordering::SeqCst);
        assert_eq!(
            pools.table.base().as_ptr() as usize,
            block + HEAD + arena_control(plan.arena_bytes()),
            "the pools start past the context's head and the arena's control"
        );
        let laid = pools.table.bytes() + pools.arena_bytes;
        assert_eq!(
            Ok(laid),
            plan.bytes(),
            "the control, the slots and their marks, and the payload arena's blocks after them"
        );
        assert_eq!(plan.front() + plan.blocks(), laid);
        let (at, end) = tail.placed(plan.front()).expect("a tail");
        assert!(
            at >= plan.front() && end.is_multiple_of(SLOT_ALIGN),
            "the tail lies past the table"
        );
        let blocks = pools.arena.as_ref().expect("a payload arena").area();
        assert_eq!(
            blocks.as_ptr() as usize,
            block + HEAD + end,
            "the payload blocks start where the tail ends"
        );
        let (places, region) = region_end(plan, tail).expect("a region");
        let written = HEAD + end + plan.blocks();
        assert!(
            (written..written + SLOT_ALIGN).contains(&places),
            "head, pools and tail"
        );
        #[cfg(feature = "log-sink")]
        assert_eq!(region - places, size_of::<crate::log_sink::Places>());
        assert_eq!(region_bytes(plan, tail), Ok(region), "and the log's places");
        assert_eq!(
            reserved.context.map(|context| context.as_ptr() as usize),
            Some(block),
            "the context lies at the block's first byte"
        );
        drop(reserved);
        assert_eq!(
            RELEASED.load(Ordering::SeqCst),
            block,
            "the block given back"
        );
    }

    /// A reservation writes no record's place, and the first config's slot starts on the page the
    /// context does: over a block of zeros every byte from the places on is zero once the region is
    /// laid. Turned red by places laid in the head, before the pools, or by a word written in them.
    #[cfg(feature = "log-sink")]
    #[test]
    fn a_reservation_writes_no_place_of_the_logs_records() {
        /// A block whose bytes read zero, as a host's fresh pages do.
        struct Zeroed;

        impl ArenaMemory for Zeroed {
            fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
                let block = wz_capi_coop::arena::AllocatorMemory.reserve(layout)?;
                // SAFETY: the block just reserved, of the layout's bytes.
                unsafe { block.as_ptr().write_bytes(0, layout.size()) };
                Some(block)
            }

            unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
                // SAFETY: the caller's: `reserve` gave `base` for `layout`, given back once.
                unsafe { wz_capi_coop::arena::AllocatorMemory.release(base, layout) }
            }

            fn reserves_zeroed(&self) -> bool {
                true
            }
        }

        let plan = first_plan().expect("the test binary's counts make pools");
        let (places, end) = region_end(plan, Tail::taken()).expect("a region");
        let mut reserved =
            Reserved::apart_from(|bytes| arena_memory(AnyMemory::of(&Zeroed), bytes));
        assert!(
            reserved.region().is_some(),
            "the test's heap has the memory"
        );
        let block = reserved.context.expect("laid").as_ptr().cast::<u8>();
        // SAFETY: the region's own bytes, all written by `Zeroed` or since.
        let kept = unsafe { core::slice::from_raw_parts(block.add(places), end - places) };
        assert!(kept.iter().all(|byte| *byte == 0), "a place was written");
        let pools = reserved.pools_mut().expect("laid");
        let size = pools.table.size(Kind::Config as usize);
        let slot = pools.take(Kind::Config, size).expect("a slot");
        let at = slot.as_ptr() as usize - block as usize;
        assert!(at < 4096, "the first config lies {at} B past the context");
        assert!(pools.give_back(slot));
    }

    /// A block the program hands over heads the context as a block the library reserves does: the
    /// context at its first byte, the pools `HEAD` past it, laid over bytes not said zero, and the
    /// block is the program's again once the context is let go, which gives nothing back. Turned
    /// red by a context laid elsewhere than at the block's first byte, pools laid without a link
    /// in each slot over the program's bytes, or an origin that frees the program's memory.
    #[test]
    fn a_block_the_program_hands_over_heads_the_context_and_is_left_to_it() {
        let plan = first_plan().expect("the test binary's counts make pools");
        let tail = Tail::taken();
        let bytes = region_bytes(plan, tail).expect("a region");
        let mut memory = alloc::vec![u128::MAX; bytes.div_ceil(16)];
        let block = NonNull::new(memory.as_mut_ptr())
            .expect("a vector")
            .cast::<u8>();
        let mut reserved = Reserved::apart();
        // SAFETY: the vector holds the region's bytes on a slot's alignment, used by nothing else
        // while the context lives; no context is held.
        unsafe { reserved.lay(block, plan, tail, Origin::Program) };
        assert_eq!(reserved.context.map(NonNull::cast::<u8>), Some(block));
        let pools = reserved.pools_mut().expect("laid");
        assert_eq!(
            pools.table.base().as_ptr() as usize,
            block.as_ptr() as usize + HEAD + arena_control(plan.arena_bytes())
        );
        let pool = Kind::Config as usize;
        if pools.table.capacity(pool) > 0 {
            let size = pools.table.size(pool);
            let slot = pools.take(Kind::Config, size).expect("a slot");
            assert!(pools.lies_in(slot));
            assert!(pools.give_back(slot));
            assert_eq!(pools.take(Kind::Config, size), Some(slot), "linked again");
            assert!(pools.give_back(slot));
        }
        drop(reserved);
        // The vector frees the block: an origin that had freed it too would free it twice.
        drop(memory);
    }

    /// A sink's log is laid in the head of the context it reserves when no object has, and is the
    /// one the threads reach; asked again, the context and its log are found where they are.
    /// Turned red by a log laid outside the context's head, or a second context reserved for it.
    #[cfg(feature = "log-sink")]
    #[test]
    fn a_sinks_log_lies_in_the_head_of_the_context_it_reserves() {
        let mut reserved = Reserved::apart();
        let attached = reserved.attached();
        assert!(attached.reached().is_none(), "no log before a sink");
        assert!(reserved.attach_log(), "the test's heap has the memory");
        let context = reserved.context.expect("reserved for the log");
        let log = attached.reached().expect("reached");
        assert_eq!(log, Context::log(context));
        let (start, at) = (context.as_ptr() as usize, log.as_ptr() as usize);
        assert!(
            start <= at && at + size_of::<crate::log_sink::Log>() <= start + HEAD,
            "in the head"
        );
        assert!(reserved.attach_log());
        assert_eq!(reserved.context, Some(context), "the context found again");
        assert_eq!(attached.reached(), Some(log));
    }

    /// A release keeps a context whose log a sink is set on, its log reached as before; one the
    /// sessions keep has its log reached again after it was taken away; with neither the context
    /// is let go of and its log reached no more. Turned red by a release that lets a context go
    /// under a sink, or one that leaves the log unreached when the sessions keep the context.
    #[cfg(all(feature = "log-sink", feature = "object-pool"))]
    #[test]
    fn a_release_keeps_a_context_whose_log_has_a_sink() {
        use core::cell::RefCell;

        let holder = RefCell::new(Reserved::apart());
        let attached = holder.borrow().attached();
        assert!(holder.hold(Reserved::attach_log));
        let log = attached.reached().expect("reached");
        // SAFETY: the log of the context the holder holds, laid until the release below.
        let laid = unsafe { log.as_ref() };
        laid.set_test_sink(true);
        assert!(!release_in(&holder, || true), "a sink is set");
        assert!(holder.borrow().context.is_some());
        assert_eq!(attached.reached(), Some(log));
        laid.set_test_sink(false);
        assert!(!release_in(&holder, || false), "the sessions keep it");
        assert_eq!(attached.reached(), Some(log), "reached again");
        assert!(release_in(&holder, || true));
        assert!(holder.borrow().context.is_none());
        assert!(attached.reached().is_none(), "reached no more");
    }

    /// A release that finds a writer holding the log waits for it rather than refusing: the log is
    /// taken away first, the release ends once the writer lets go, and the block goes after that,
    /// never while the writer holds it. The writer is stopped with its pin held, and lets go at a
    /// step of the release's own wait, so nothing is left to a schedule. Turned red by a release
    /// refused for a writer, one that gives the block back before the writer let go, or one that
    /// does not wait.
    #[cfg(all(feature = "log-sink", feature = "object-pool"))]
    #[test]
    fn a_release_waits_for_a_writers_pin_and_gives_the_block_back_after_it() {
        use crate::log_sink::{Attached, Pin};
        use core::cell::{Cell, RefCell};

        std::thread_local! {
            static WRITER: RefCell<Option<Pin<'static>>> = const { RefCell::new(None) };
            static STEPS: Cell<usize> = const { Cell::new(0) };
            static GIVEN_BACK: Cell<bool> = const { Cell::new(false) };
            static GIVEN_BACK_WHILE_HELD: Cell<bool> = const { Cell::new(false) };
        }

        /// The allocator's memory, saying when the block is given back.
        struct Watched;

        impl ArenaMemory for Watched {
            fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
                wz_capi_coop::arena::AllocatorMemory.reserve(layout)
            }

            unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
                GIVEN_BACK.set(true);
                // SAFETY: the caller's: `reserve` gave `base` for `layout`, given back once.
                unsafe { wz_capi_coop::arena::AllocatorMemory.release(base, layout) }
            }
        }

        fn watched(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
            arena_memory(AnyMemory::of(&Watched), bytes)
        }

        /// A step of the release's wait: the writer lets go at the third.
        fn step() {
            STEPS.set(STEPS.get() + 1);
            if GIVEN_BACK.get() {
                GIVEN_BACK_WHILE_HELD.set(true);
            }
            if STEPS.get() == 3 {
                WRITER.with(|writer| drop(writer.borrow_mut().take()));
            }
            assert!(STEPS.get() < 10, "the wait outlived the writer's pin");
        }

        static WATCHED_LOG: Attached = Attached::waiting_with(step);

        let holder = RefCell::new(Reserved::apart_from(watched));
        holder.borrow_mut().attached = &WATCHED_LOG;
        assert!(holder.hold(Reserved::attach_log));
        let writer = WATCHED_LOG.pin();
        assert!(writer.reaches(), "CONTROL: the writer reaches the log");
        WRITER.with(|held| *held.borrow_mut() = Some(writer));
        assert!(
            release_in(&holder, || true),
            "a writer is waited for, not refused for"
        );
        assert_eq!(STEPS.get(), 3, "the release ended once the writer let go");
        assert!(
            !GIVEN_BACK_WHILE_HELD.get(),
            "the block stays while the writer holds the log"
        );
        assert!(GIVEN_BACK.get(), "the block is given back after");
        assert!(holder.borrow().context.is_none());
        assert!(WATCHED_LOG.reached().is_none());
    }

    /// A test's own holder of a reservation, which says whether it is held (`try_borrow_mut`).
    impl Holder for core::cell::RefCell<Reserved> {
        fn hold<R>(&self, f: impl FnOnce(&mut Reserved) -> R) -> R {
            f(&mut self.borrow_mut())
        }
    }

    /// The context is looked for and laid in one hold of its lock: a second take that arrives
    /// while the first asks for the region's memory, the one step between finding none and laying
    /// it, finds the lock held and waits, so the memory is asked once and both objects lie in the
    /// one region. The arrival is placed, not left to a schedule: the memory the test's region is
    /// asked of makes the second take there, through the one body every object is placed by
    /// (`take_in`), over a holder that says whether it is held. Turned red by a take that looks for
    /// the context in one hold of the lock and lays it in another: the second take then finds the
    /// lock free, reserves a region of its own, and the memory is asked twice.
    #[test]
    fn a_take_arriving_while_the_first_reserves_finds_the_lock_held() {
        use core::cell::{Cell, RefCell};

        fn config() -> (Kind, usize) {
            let plan = first_plan().expect("the test binary's counts make pools");
            (Kind::Config, plan.sizes()[Kind::Config as usize])
        }

        std::thread_local! {
            static HOLDER: RefCell<Reserved> = RefCell::new(Reserved::apart_from(asked));
            static ASKED: Cell<usize> = const { Cell::new(0) };
            static HELD_WHEN_ASKED: Cell<Option<bool>> = const { Cell::new(None) };
        }

        /// The region's memory, asked by the first take between finding no context and laying
        /// one; the second take arrives here.
        fn asked(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
            ASKED.set(ASKED.get() + 1);
            HOLDER.with(|holder| {
                let held = holder.try_borrow_mut().is_err();
                if HELD_WHEN_ASKED.get().is_none() {
                    HELD_WHEN_ASKED.set(Some(held));
                }
                if !held {
                    // What a lookup outside the lay's hold lets in: a take of its own, now.
                    let (kind, size) = config();
                    let _ = take_in(holder, kind, size);
                }
            });
            arena_memory(AnyMemory::of(&wz_capi_coop::arena::AllocatorMemory), bytes)
        }

        let (kind, size) = config();
        let plan = first_plan().expect("the test binary's counts make pools");
        assert!(
            plan.slots()[kind as usize] >= 2,
            "CONTROL: the test binary's counts hold two configs"
        );
        HOLDER.with(|holder| {
            let first = take_in(holder, kind, size).expect("a slot of the first region");
            assert_eq!(
                HELD_WHEN_ASKED.get(),
                Some(true),
                "the lock is held while the memory is asked"
            );
            assert_eq!(ASKED.get(), 1, "the memory is asked once");
            let second = take_in(holder, kind, size).expect("a slot of the same region");
            assert_eq!(ASKED.get(), 1, "the second take finds the context laid");
            assert_ne!(first, second);
            holder.hold(|reserved| {
                let pools = reserved.pools_mut().expect("one context, held");
                for slot in [first, second] {
                    assert!(pools.lies_in(slot), "in the one region");
                    assert!(pools.give_back(slot));
                }
            });
        });
    }

    /// The one place of the pools for a dictionary is lent to one block at a time and to none wider
    /// than it, a block that finds it held is no refusal of the pool, and it is lent again once it
    /// is given back. The CONTROL is a dictionary of the build's most entries, each as wide as a
    /// list may be beside its keys, which it holds. Turned red by a place lent twice or not given
    /// back, or by a refusal counted for a dictionary the heap takes.
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "os-host",
        any(unix, windows)
    ))]
    #[test]
    fn the_place_of_a_dictionary_is_lent_to_one_at_a_time() {
        let reserved = core::cell::RefCell::new(Reserved::apart());
        let (place, bytes) =
            dictionary_place(&reserved, PLACE_BYTES).expect("CONTROL: the build's widest");
        assert!(bytes >= PLACE_BYTES);
        assert_eq!(dictionary_place(&reserved, 1), None, "held");
        reserved.hold(|reserved| {
            let pools = reserved.pools_mut().expect("the region of the first take");
            assert_eq!(pools.pool_report(DICTIONARY_POOL).refused, 0);
            assert!(pools.give_back(place));
        });
        assert_eq!(dictionary_place(&reserved, bytes + 1), None, "too wide");
        let again = dictionary_place(&reserved, 1).expect("the place given back");
        assert_eq!(again, (place, bytes));
        reserved.hold(|reserved| {
            assert!(reserved
                .pools_mut()
                .is_some_and(|pools| pools.give_back(place)));
        });
    }

    /// The build's pools hold one dictionary and a program's own none, whose dictionaries are the
    /// heap's. Turned red by a place laid in the memory a program counted.
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "os-host",
        any(unix, windows)
    ))]
    #[test]
    fn the_builds_pools_alone_hold_a_dictionary() {
        let built = BUILT_PLAN.expect("the build's counts make pools");
        assert_eq!(built.slots()[DICTIONARY_POOL], 1);
        assert!(built.sizes()[DICTIONARY_POOL] >= PLACE_BYTES);
        let stated = Plan::laid(&Counts {
            configs: 1,
            ..Counts::NONE
        });
        assert_eq!(stated.slots()[DICTIONARY_POOL], 0);
    }

    /// An open whose config states as many of a held value as the region holds is admitted, and
    /// one that states one more is refused by name, answered with zenoh-pico's code for an
    /// allocation it cannot make, and counted as a refusal of that value's pool; the refusal takes
    /// no slot and leaves the region where it was, so as much again is admitted after it. Turned
    /// red by an open judged against no count, a refusal not counted, or one that reserves or takes.
    #[test]
    fn an_open_past_the_regions_counts_is_refused_by_name_and_counted() {
        assert_eq!(
            HELD_ROWS[0].pool,
            Kind::Sample as usize,
            "CONTROL: the first held value is the samples'"
        );
        let mut reserved = Reserved::apart();
        let (base, slots, class) = {
            let pools = reserved.region().expect("the test's heap has the memory");
            let pool = Kind::Sample as usize;
            (
                pools.table.base(),
                pools.table.capacity(pool),
                count_of(pools.table.size(pool)),
            )
        };
        let refused =
            |reserved: &Reserved| reserved.pools().map(|pools| pools.counts[class].refused);
        let mut as_many = Held::LEAST;
        as_many.0[0] = slots;
        assert_eq!(reserved.admit_open(&as_many), Ok(()));
        assert_eq!(
            refused(&reserved),
            Some(0),
            "an admitted open counts nothing"
        );
        let mut past = Held::LEAST;
        past.0[0] = slots + 1;
        assert_eq!(reserved.admit_open(&past), Err(OpenRefusal::PastCounts));
        assert_eq!(OpenRefusal::PastCounts.code(), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(
            refused(&reserved),
            Some(1),
            "counted in the class of its pool"
        );
        let pools = reserved.pools().expect("the region stays");
        assert_eq!(
            (pools.table.base(), pools.held()),
            (base, 0),
            "nothing reserved or taken"
        );
        assert_eq!(reserved.admit_open(&as_many), Ok(()), "as much again opens");
    }

    /// With no region reserved an open reserves it and is judged against it; when the memory has
    /// none to give, the open is refused by name with zenoh-pico's code, nothing is held, and the
    /// next asking reserves it. Turned red by an open admitted with no region, or a region held
    /// that was never laid.
    #[test]
    fn an_open_with_no_region_reserves_it_or_is_refused_for_want_of_memory() {
        let mut reserved = Reserved::apart();
        assert_eq!(
            Reserved::admitted(reserved.region_from(|_| None), &Held::LEAST),
            Err(OpenRefusal::NoMemory)
        );
        assert_eq!(OpenRefusal::NoMemory.code(), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(reserved.context.is_none(), "nothing is held");
        assert_eq!(reserved.admit_open(&Held::LEAST), Ok(()));
        assert!(reserved.context.is_some(), "the open reserved the region");
    }

    /// An open whose config states fewer of a held value than the region holds is admitted and
    /// sizes nothing: the region keeps its count, and a take past the open's statement is made.
    /// Turned red by an open that cuts the pools to its own statement.
    #[test]
    fn an_open_that_states_fewer_leaves_the_region_as_it_is() {
        let mut reserved = Reserved::apart();
        let mut none = Held::LEAST;
        none.0[0] = 0;
        assert_eq!(reserved.admit_open(&none), Ok(()));
        let pools = reserved.pools_mut().expect("the open reserved the region");
        let pool = Kind::Sample as usize;
        if pools.table.capacity(pool) == 0 {
            return;
        }
        let slot = pools
            .take(Kind::Sample, pools.table.size(pool))
            .expect("a sample past the open's none");
        assert!(pools.give_back(slot));
    }

    /// A held value's count is set to what is stated up to the build's value of it, a count past
    /// that is refused and sets nothing, and an id that is no held value's is not one. Each id
    /// is a capacity limit the declaration holds, which neither snapshot carries. Turned red by a
    /// count held to no bound, or an id the declaration does not spell.
    #[test]
    fn a_held_count_is_stated_up_to_the_builds_value() {
        for HeldRow {
            id, build: bound, ..
        } in HELD_ROWS
        {
            assert!(
                wz_session_core::limits::CAPACITY_LIMITS.contains(id),
                "{id}"
            );
            let mut held = Held::BUILD;
            assert_eq!(held.select(id.as_bytes(), 0), Some(true), "{id}");
            let mut past = Held::BUILD;
            assert_eq!(past.select(id.as_bytes(), bound + 1), Some(false), "{id}");
            assert_eq!(past, Held::BUILD, "{id}: nothing set");
        }
        let mut held = Held::BUILD;
        assert_eq!(held.select(b"HELD_CONFIGS", 1), None);
        assert_eq!(held.select(b"MAX_SUBSCRIPTIONS", 1), None);
        assert_eq!(held, Held::BUILD);
    }

    /// The build's held values are the rows', and each row's count reaches the count of its own
    /// object and no other's. Turned red by a reading of [`Held`] out of the rows' order.
    #[test]
    fn each_held_row_counts_its_own_object() {
        for ((row, count), least) in HELD_ROWS.iter().zip(Held::BUILD.0).zip(Held::LEAST.0) {
            assert_eq!((count, least), (row.build, row.least), "{}", row.id);
        }
        let of = |objects: &Counts, id: &str| match id {
            "HELD_SAMPLES" => objects.samples,
            "HELD_REPLIES" => objects.replies,
            "HELD_QUERIES" => objects.queries,
            "HELD_ENCODINGS" => objects.encodings,
            "HELD_HELLOS" => objects.hellos,
            "HELD_PAYLOAD_BYTES" => objects.payload_bytes,
            other => panic!("{other} is no held value"),
        };
        let kept =
            |id: &str| id != "HELD_HELLOS" || cfg!(any(feature = "scout", feature = "scout-mcu"));
        for (at, row) in HELD_ROWS.iter().enumerate() {
            let mut held = Held([0; HELD]);
            held.0[at] = 1;
            let objects = counts_of(&session_limits(), &held).expect("the counts make pools");
            for other in HELD_ROWS {
                let expected = usize::from(other.id == row.id && kept(other.id));
                assert_eq!(
                    of(&objects, other.id),
                    expected,
                    "{} stated, {}",
                    row.id,
                    other.id
                );
            }
        }
    }

    /// Each held value lies in the one pool its row names, and a value the build has no pool for
    /// names none: one of it stated makes one slot there, or one byte of the payload arena, and
    /// nothing elsewhere. Turned red by a row that names another kind's pool.
    #[test]
    fn each_held_row_names_the_pool_that_holds_it() {
        let plan_of = |held: &Held| {
            Plan::laid(&counts_of(&session_limits(), held).expect("the counts make pools"))
        };
        let none = plan_of(&Held([0; HELD]));
        for (at, row) in HELD_ROWS.iter().enumerate() {
            let mut held = Held([0; HELD]);
            held.0[at] = 1;
            let plan = plan_of(&held);
            let changed: alloc::vec::Vec<usize> = (0..POOLS)
                .filter(|pool| plan.slots()[*pool] != none.slots()[*pool])
                .collect();
            if row.pool >= POOLS {
                assert!(changed.is_empty(), "{}: {changed:?}", row.id);
            } else {
                assert_eq!(changed, [row.pool], "{}", row.id);
                assert_eq!(plan.slots()[row.pool], 1, "{}", row.id);
                assert!(plan.sizes()[row.pool] > 0, "{}", row.id);
            }
        }
    }

    /// No memory is asked for pools of no byte, nor for more bytes than a layout admits, and what
    /// is asked is aligned to a slot. Turned red by an allocation of zero bytes.
    #[test]
    fn no_memory_is_asked_for_no_byte_or_past_a_layout() {
        assert!(heap_memory(0).is_none());
        assert!(heap_memory(usize::MAX).is_none());
        {
            let memory = AnyMemory::of(&wz_capi_coop::arena::AllocatorMemory);
            assert!(arena_memory(memory, 0).is_none());
            assert!(arena_memory(memory, usize::MAX).is_none());
        }
        let (base, layout) = heap_memory(SLOT_ALIGN).expect("the test's heap has the memory");
        assert_eq!(
            (layout.size(), base.as_ptr() as usize % SLOT_ALIGN),
            (SLOT_ALIGN, 0)
        );
        // SAFETY: the allocation is this layout's, and nothing uses it after.
        unsafe { Origin::Heap(layout).free(base) };
    }

    /// Pools of no slot admit every held value at none and none at one, where the build has a pool
    /// of it; a value the build has no pool of is held by none and refuses nothing. Turned red by
    /// a value read in another value's pool, or a pool of no slot read as holding what is asked.
    #[test]
    fn pools_of_no_slot_admit_no_held_value() {
        let mut pools = no_pools();
        assert_eq!(pools.admit(&Held([0; HELD])), Ok(()));
        for (at, row) in HELD_ROWS.iter().enumerate() {
            let mut one = Held([0; HELD]);
            one.0[at] = 1;
            let expected = if row.pool < POOLS {
                Err(OpenRefusal::PastCounts)
            } else {
                Ok(())
            };
            assert_eq!(pools.admit(&one), expected, "{}", row.id);
        }
    }

    /// The build's region on a host is reserved from the memory a session's arena is, the system's
    /// fresh pages: with every allocation of the global allocator refused it is still reserved,
    /// of the plan's bytes, from a memory said zero, so a program that let go of everything it
    /// made has no block of it left on its heap. Turned red by a region taken from the heap
    /// (`heap_memory` in `build_memory`), which the refusal refuses.
    #[cfg(all(feature = "os-host", any(unix, windows)))]
    #[test]
    fn the_builds_region_on_a_host_takes_nothing_from_the_heap() {
        let plan = first_plan().expect("the test binary's counts make pools");
        let mut reserved = Reserved::apart();
        let origin = crate::test_heap::refused(|| {
            reserved.region()?;
            reserved.origin()
        });
        let (memory, layout) = match origin {
            Some(Origin::Memory(memory, layout)) => (memory, layout),
            #[cfg(wz_pools_late)]
            Some(Origin::Late(memory, layout, _)) => (memory, layout),
            _ => panic!("the region is reserved from the arena's memory, not the heap"),
        };
        assert!(memory.reserves_zeroed(), "the system's fresh pages");
        assert_eq!(Ok(layout.size()), region_bytes(plan, Tail::taken()));
    }

    /// What a waiting thread gives back of its own ask wakes no wait; what is given back beside an
    /// ask, and a channel's close within one, do. Turned red by an ask's give-back counted as room
    /// (`HeldRoom::tell_others`), which has the thread ask again and again and never wait.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_waiting_threads_own_give_back_is_no_room() {
        let room: &'static HeldRoom =
            alloc::boxed::Box::leak(alloc::boxed::Box::new(HeldRoom::new()));
        let wait = room.wait();
        let (seen, ()) = wait.ask(|| room.gave_back());
        assert!(!wait.past(seen, 1), "the ask's own");
        room.gave_back();
        assert!(wait.past(seen, 1), "given back past the ask");
        let (seen, ()) = wait.ask(|| room.tell());
        assert!(wait.past(seen, 1), "closed within the ask");
    }

    /// Two threads that each need a slot and a block, and one that gives back a block and then
    /// both, in every schedule within the model checker's bound: each takes both in the end, with no
    /// give-back missed (a wait that runs out), and asks no more often than something was given back
    /// by another. The last block comes with the last slot, so a take that finds a slot and no block
    /// is met. Turned red by an ask's own give-back counted as room, and by asks made at once whose
    /// give-backs are not.
    #[cfg(all(feature = "multi-thread", feature = "model", feature = "os-host"))]
    #[test]
    fn two_waiting_threads_miss_no_room_and_never_ask_for_their_own() {
        use alloc::boxed::Box;

        /// Free slots and free blocks.
        struct Toy {
            free: Lock<(usize, usize)>,
            room: HeldRoom,
        }

        /// A slot, then a block: the slot goes back where there is no block.
        fn take(toy: &'static Toy) -> bool {
            let slot = toy.free.with(|(slots, _)| {
                let some = *slots > 0;
                *slots -= usize::from(some);
                some
            });
            if !slot {
                return false;
            }
            let block = toy.free.with(|(_, blocks)| {
                let some = *blocks > 0;
                *blocks -= usize::from(some);
                some
            });
            if !block {
                toy.free.with(|(slots, _)| *slots += 1);
                toy.room.gave_back();
            }
            block
        }

        /// The first take, and the asks of the wait after it: how many there were.
        fn push(toy: &'static Toy) -> usize {
            if take(toy) {
                return 0;
            }
            let wait = toy.room.wait();
            let mut asks = 0;
            loop {
                let (seen, taken) = wait.ask(|| take(toy));
                asks += 1;
                if taken {
                    return asks;
                }
                assert!(
                    wait.past(seen, 10_000),
                    "room was given back and not told of"
                );
            }
        }

        wz_host_sync::model::check(|| {
            let toy: &'static Toy = Box::leak(Box::new(Toy {
                free: Lock::new((1, 0)),
                room: HeldRoom::new(),
            }));
            // Three give-backs of the program, and one of the other thread's first take.
            let pushes = move || assert!(push(toy) <= 5, "asked for its own give-back");
            let one = wz_host_sync::spawn_fn(pushes).expect("a thread of the model");
            let other = wz_host_sync::spawn_fn(pushes).expect("a thread of the model");
            toy.free.with(|(_, blocks)| *blocks += 1);
            toy.room.gave_back();
            toy.free.with(|(_, blocks)| *blocks += 1);
            toy.room.gave_back();
            toy.free.with(|(slots, _)| *slots += 1);
            toy.room.gave_back();
            one.join();
            other.join();
            assert_eq!(toy.free.with(|free| *free), (0, 0));
        });
    }

    /// A region of `plan` over a host's fresh pages, and the bytes of it that are resident.
    #[cfg(all(feature = "os-host", any(unix, windows)))]
    fn on_host_pages(plan: &'static Plan) -> (Reserved, impl Fn() -> Option<usize>) {
        let tail = Tail::taken();
        let bytes = region_bytes(plan, tail).expect("a region");
        let (block, origin) =
            arena_memory(REGION_MEMORY, bytes).expect("the host has the addresses");
        let mut reserved = Reserved::apart();
        // SAFETY: the block is of the region's bytes, aligned to a slot and no one else's; the plan
        // stands for good and no context is held.
        unsafe { reserved.lay(block, plan, tail, origin) };
        let resident = move || {
            let page = wz_host_sync::pages::page_bytes();
            wz_host_sync::pages::resident_bytes(block, bytes.next_multiple_of(page))
        };
        (reserved, resident)
    }

    /// A host's pools hold as many samples, replies and queries as the build states, with the bytes of a
    /// full channel of a thousand samples of 10 KB or of forty of 290 KB beside them, and refuse the one
    /// past their count and a block past the arena. Turned red by a plan of the build that keeps the
    /// counts of a memory taken whole (`most`).
    #[cfg(all(feature = "os-host", any(unix, windows)))]
    #[cfg_attr(
        miri,
        ignore = "the region is the host's pages, which the interpreter has none of"
    )]
    #[test]
    fn a_hosts_pools_hold_every_count_of_the_build_and_refuse_one_more() {
        const BUILT: &Result<Plan, Unplanned> = &BUILT_PLAN;
        let plan = BUILT.as_ref().expect("the build's counts make pools");
        let (mut reserved, _) = on_host_pages(plan);
        let pools = reserved.pools_mut().expect("laid");
        let kinds: &[(usize, Kind)] = &[
            (0, Kind::Sample),
            #[cfg(feature = "query")]
            (1, Kind::Reply),
            #[cfg(feature = "queryable")]
            (2, Kind::Query),
        ];
        for &(at, kind) in kinds {
            let size = pools.table.size(kind as usize);
            for held in 0..HELD_ROWS[at].build {
                assert!(pools.take(kind, size).is_some(), "{kind:?} {held}");
            }
            assert_eq!(pools.take(kind, size), None, "{kind:?}: one past its count");
        }
        if caps::HELD_PAYLOAD_BYTES < HOST_PAYLOAD_BYTES {
            return;
        }
        for (count, bytes) in [(1_000, 10_240), (40, 290_000)] {
            let blocks: alloc::vec::Vec<_> = (0..count)
                .map(|held| {
                    let block = pools.take_payload(bytes, 0);
                    block.unwrap_or_else(|| panic!("{held} of {bytes} B")).0
                })
                .collect();
            for block in blocks {
                assert!(pools.give_back(block));
            }
        }
        assert_eq!(pools.take_payload(HOST_PAYLOAD_BYTES, 0), None);
    }

    /// The counts a host's program may fill make no page of the region resident as it is laid and its
    /// first config is made: as many pages are as of the counts of a memory taken whole. Turned red by a
    /// wide pool laid before a small one (`LAID`), or an arena's control that pushes the first config off
    /// the context's page.
    #[cfg(all(feature = "os-host", any(unix, windows)))]
    #[cfg_attr(miri, ignore = "the interpreter answers no page as resident")]
    #[test]
    fn a_hosts_counts_make_no_more_pages_resident_at_an_open() {
        const BUILT: &Result<Plan, Unplanned> = &BUILT_PLAN;
        const LEAST: &Result<Plan, Unplanned> = &LEAST_PLAN;
        let opened = |plan: &'static Plan| {
            let (mut reserved, resident) = on_host_pages(plan);
            let pools = reserved.pools_mut().expect("laid");
            let size = pools.table.size(Kind::Config as usize);
            let config = pools.take(Kind::Config, size).expect("the first config");
            // SAFETY: the slot is this test's, of `size` bytes.
            unsafe { config.as_ptr().write_bytes(1, size) };
            resident()
        };
        let built = opened(BUILT.as_ref().expect("the build's counts make pools"));
        assert_eq!(
            built,
            opened(LEAST.as_ref().expect("the least counts make pools"))
        );
    }

    /// The wide pools lie past every other but the dictionaries', whose marks start a page of their
    /// own, so the small ones share pages. Turned red by an order of the kinds' numbers alone
    /// (`LAID`).
    #[test]
    fn the_wide_pools_lie_last() {
        let (kinds, dictionaries) = LAID.split_at(LAID.len() - DICTIONARY_POOLS);
        assert_eq!(&kinds[kinds.len() - WIDE.len()..], WIDE);
        assert!(dictionaries
            .iter()
            .all(|pool| *pool as usize == PAYLOADS_END + TOKEN_POOLS));
    }

    /// A count of memory taken whole stands for the host's default alone: a build's own number is its own.
    /// Turned red by a build's statement read as the default.
    #[test]
    fn a_count_the_build_states_is_what_every_memory_holds() {
        assert_eq!(where_memory_is_taken_whole(16_384, 16_384, 18), 18);
        assert_eq!(where_memory_is_taken_whole(800, 16_384, 18), 800);
        assert_eq!(where_memory_is_taken_whole(0, 16_384, 18), 0);
        for row in HELD_ROWS {
            assert!(row.least <= row.build, "{}", row.id);
        }
    }

    /// The host's pages through their own door, which counts what is asked of it on this thread and
    /// refuses the commit a test names.
    #[cfg(all(wz_pools_late, feature = "os-host", any(unix, windows)))]
    mod late {
        use super::*;
        use std::cell::{Cell, RefCell};
        use std::vec::Vec;

        std::thread_local! {
            /// The host's door of the block reserved last.
            static DOOR: Cell<Option<CommitDoor>> = const { Cell::new(None) };
            /// The bytes of each commit answered, in order.
            static COMMITS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
            /// The commits answered before every later one is refused; `None`, none is.
            static ANSWERS: Cell<Option<usize>> = const { Cell::new(None) };
            /// The blocks reserved and given back.
            static BLOCKS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
        }

        struct Doored;

        unsafe fn door(at: NonNull<u8>, bytes: usize) -> bool {
            match ANSWERS.get() {
                Some(0) => return false,
                Some(left) => ANSWERS.set(Some(left - 1)),
                None => {}
            }
            let host = DOOR.get().expect("a block is reserved");
            COMMITS.with_borrow_mut(|commits| commits.push(bytes));
            // SAFETY: the caller's: the pages of a block the host's memory reserved.
            unsafe { host(at, bytes) }
        }

        impl ArenaMemory for Doored {
            fn reserve(&self, _layout: Layout) -> Option<NonNull<u8>> {
                unreachable!("a region that waits for its pages is reserved by its addresses");
            }

            fn reserve_late(&self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
                let (block, host) = wz_capi_coop::arena::HostPages.reserve_late(layout)?;
                DOOR.set(host);
                BLOCKS.set((BLOCKS.get().0 + 1, BLOCKS.get().1));
                Some((block, Some(door)))
            }

            fn reserves_zeroed(&self) -> bool {
                true
            }

            unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
                BLOCKS.set((BLOCKS.get().0, BLOCKS.get().1 + 1));
                // SAFETY: the caller's: the host's memory gave the block, given back once.
                unsafe { wz_capi_coop::arena::HostPages.release(base, layout) }
            }
        }

        fn doored(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
            late_memory(AnyMemory::of(&Doored), bytes)
        }

        /// A region that guarantees one slot of each pool.
        fn one_kept() -> Reserved {
            let mut reserved = Reserved::apart_from(doored);
            reserved.kept = 1;
            reserved.kept_payload = 1;
            reserved
        }

        fn committed() -> usize {
            COMMITS.take().iter().sum()
        }

        /// The pool the tests take from: the one of the most bytes, of whose slots some wait for
        /// their pages. A pool of a few thousand bytes may lie whole on the pages its neighbours'
        /// guaranteed slots commit, and then has none to wait for; the features of a build decide
        /// both its size and what lies beside it.
        fn widest(pools: &Pools) -> Kind {
            [
                Kind::Sample,
                #[cfg(feature = "query")]
                Kind::Reply,
                #[cfg(feature = "queryable")]
                Kind::Query,
                Kind::Config,
                Kind::Encoding,
            ]
            .into_iter()
            .max_by_key(|&kind| pools.pool_report(kind as usize).bytes)
            .expect("a build keeps a pool of samples")
        }

        /// The slots past the guaranteed one of each pool are reserved and reported, and not
        /// committed: the report tells the two apart, a pool hands out every slot of its count, its
        /// pages committed on the way and counted in the report, and the last refusal is the full
        /// pool's. Turned red by slots committed as the region is laid, a slot handed out before
        /// its pages are, or a report that states what is reserved as committed.
        #[test]
        fn a_pools_slots_past_the_guaranteed_one_are_committed_as_they_are_taken() {
            let mut reserved = one_kept();
            let pools = reserved.region().expect("the host has the memory");
            let laid = committed();
            let kind = widest(pools);
            let pool = kind as usize;
            let report = pools.pool_report(pool);
            assert!(
                report.committed < report.bytes,
                "CONTROL: the pool has pages that wait: {report:?}"
            );
            assert!(laid < pools.table.bytes(), "the region was laid in {laid}");
            let size = pools.table.size(pool);
            let mut grown = 0;
            for slot in 0..report.slots {
                let place = pools.take(kind, size).expect("a slot of the pool's count");
                // SAFETY: the slot is this test's, of `size` bytes, aligned to a slot.
                unsafe { place.as_ptr().add(size - 1).write(1) };
                grown += committed();
                assert_eq!(
                    pools.pool_report(pool).committed,
                    report.committed + grown,
                    "after slot {slot}"
                );
            }
            assert_eq!(report.committed + grown, report.bytes, "all of them, once");
            assert_eq!(pools.take(kind, size), None, "a full pool");
            assert_eq!(pools.pool_report(pool).refused, 1);
            drop(reserved);
            assert_eq!(BLOCKS.get(), (1, 1));
        }

        /// A slot whose pages the system refuses is refused as a full pool's is, counted, with the
        /// pool as it was, and is taken once the system has them. Turned red by a pool that counts
        /// the slot taken, or hands out no slot afterwards.
        #[test]
        fn a_slot_whose_pages_are_refused_is_refused_alone() {
            let mut reserved = one_kept();
            let pools = reserved.region().expect("the host has the memory");
            let kind = widest(pools);
            let pool = kind as usize;
            let size = pools.table.size(pool);
            let before = pools.pool_report(pool);
            ANSWERS.set(Some(0));
            let held = (0..before.slots)
                .take_while(|_| pools.take(kind, size).is_some())
                .count();
            assert!(
                held > 0 && held < before.slots,
                "{held} of {} slots lie in the pages committed",
                before.slots
            );
            let refused = pools.pool_report(pool);
            assert_eq!((refused.in_use, refused.refused), (held, 1));
            assert_eq!(refused.committed, before.committed);
            ANSWERS.set(None);
            assert!(pools.take(kind, size).is_some(), "the system has them now");
        }

        /// The payload arena's bytes past the guaranteed ones are reserved and reported, and committed as a
        /// block needs them: a block the system has no page for is refused, counted, with the arena
        /// as it was, and taken once the system has them; one past the arena is refused with nothing
        /// committed. Turned red by an arena committed as the region is laid, a block handed out
        /// before its pages are, or a report that states what is reserved as committed.
        #[test]
        fn a_block_past_the_guaranteed_bytes_is_committed_as_it_is_taken() {
            let mut reserved = one_kept();
            let pools = reserved.region().expect("the host has the memory");
            committed();
            let laid = pools.payload_report();
            let area = pools.arena_area();
            assert!(laid.committed < laid.bytes, "CONTROL: {laid:?}");
            assert_eq!(laid.largest_free, area);
            let bytes = area / 2;
            ANSWERS.set(Some(0));
            assert_eq!(pools.take_payload(bytes, 0), None);
            let refused = pools.payload_report();
            assert_eq!((refused.in_use, refused.refused), (0, 1));
            assert_eq!(
                (refused.committed, refused.largest_free),
                (laid.committed, area)
            );
            ANSWERS.set(None);
            let (block, held) = pools
                .take_payload(bytes, 0)
                .expect("the system has them now");
            let head = wz_capi_port::payload::HEAD;
            // SAFETY: the block is this test's, of `held` bytes, the arena's words in its head.
            unsafe { block.as_ptr().add(head).write_bytes(1, held - head) };
            let taken = pools.payload_report();
            assert_eq!(taken.committed, laid.committed + committed());
            assert!(taken.committed < taken.bytes);
            assert_eq!(pools.take_payload(area, 0), None, "past what is left");
            assert_eq!(committed(), 0);
            assert!(pools.give_back(block));
            assert_eq!(pools.payload_report().largest_free, area);
            let whole = pools.take_payload(area, 0).expect("the arena whole");
            assert_eq!(whole.1, area);
            let full = pools.payload_report();
            assert_eq!((full.committed, full.largest_free), (full.bytes, 0));
        }

        /// A region refused any one of its commits, in their order, holds nothing and gives its block
        /// back; with each answered it is laid. Turned red by a region laid over pages it has not,
        /// or a block kept.
        #[test]
        fn a_region_refused_any_of_its_commits_gives_its_block_back() {
            let mut answered = 0;
            loop {
                BLOCKS.set((0, 0));
                ANSWERS.set(Some(answered));
                let mut reserved = one_kept();
                let laid = reserved.region().is_some();
                let asked = COMMITS.take().len();
                assert_eq!(asked, answered, "each commit is asked after the one before");
                if laid {
                    assert_eq!(BLOCKS.get(), (1, 0));
                    break;
                }
                assert_eq!(BLOCKS.get(), (1, 1), "after {answered} commits");
                assert!(reserved.pools().is_none());
                answered += 1;
            }
            assert!(answered > 2, "CONTROL: the head, the tail and the pools");
        }
    }

    /// A region reserved from a memory is given back to it, whole and once, when its pools are let
    /// go, as `release` and a refused `install` let them go. Turned red by an origin that gives
    /// nothing back, or gives back another size than it reserved.
    #[test]
    fn a_region_is_given_back_to_the_memory_it_came_from() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        /// The allocator's memory, counting the bytes reserved and given back.
        struct Counted {
            reserved: AtomicUsize,
            released: AtomicUsize,
        }

        impl ArenaMemory for Counted {
            fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
                self.reserved.fetch_add(layout.size(), Ordering::SeqCst);
                wz_capi_coop::arena::AllocatorMemory.reserve(layout)
            }

            unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
                self.released.fetch_add(layout.size(), Ordering::SeqCst);
                // SAFETY: the caller's: `reserve` gave `base` for `layout`, given back once.
                unsafe { wz_capi_coop::arena::AllocatorMemory.release(base, layout) }
            }
        }

        static COUNTED: Counted = Counted {
            reserved: AtomicUsize::new(0),
            released: AtomicUsize::new(0),
        };
        let mut reserved = Reserved::apart();
        let pools = reserved
            .region_from(|bytes| arena_memory(AnyMemory::of(&COUNTED), bytes))
            .expect("the test's heap has the memory")
            .table
            .bytes();
        let bytes = region_bytes(first_plan().expect("pools"), Tail::taken()).expect("a region");
        assert!(
            bytes >= pools,
            "the region holds its pools and the tail after them"
        );
        assert_eq!(COUNTED.reserved.load(Ordering::SeqCst), bytes);
        assert_eq!(
            COUNTED.released.load(Ordering::SeqCst),
            0,
            "held while laid"
        );
        assert!(reserved.region().is_some(), "and found again, not reserved");
        assert_eq!(COUNTED.reserved.load(Ordering::SeqCst), bytes);
        drop(reserved);
        assert_eq!(
            COUNTED.released.load(Ordering::SeqCst),
            bytes,
            "given back whole"
        );
    }

    /// An image's region lies in one block of static storage of the bytes worked out when the
    /// library is compiled (`static_region_bytes`): its pools are laid over the block as given,
    /// zero, a second region is refused while it is held, and the region given up gives the block
    /// back zero for the next. Turned red by a block smaller than the region, a release that keeps
    /// the block, or a block not said zero, so the pools would be laid over it slot by slot.
    #[cfg(not(any(feature = "event-ring", feature = "clock-source")))]
    #[test]
    fn the_builds_region_lies_in_one_static_block_of_its_bytes() {
        const BYTES: usize = static_region_bytes(&LEAST_PLAN);
        static BLOCK: wz_capi_coop::arena::StaticBlocks<1, BYTES> =
            wz_capi_coop::arena::StaticBlocks::new();
        let plan = LEAST_PLAN.expect("the least counts make pools");
        let tail = Tail::taken();
        let bytes = region_bytes(&plan, tail).expect("a region");
        assert_eq!(bytes, BYTES);
        for _ in 0..2 {
            let (base, origin) = arena_memory(AnyMemory::of(&BLOCK), bytes)
                .expect("the block holds the build's region");
            assert!(origin.zeroed(), "laid over as given, zero");
            let mut reserved = Reserved::apart();
            // SAFETY: `base` and `origin` are the block of the region's bytes `arena_memory`
            // gave, aligned to a slot, and no region is held.
            unsafe { reserved.lay_stated(base, &plan, tail, origin) };
            assert!(reserved.context.is_some(), "laid");
            assert!(
                arena_memory(AnyMemory::of(&BLOCK), bytes).is_none(),
                "one region at a time"
            );
            drop(reserved);
        }
    }

    /// Laying a region over one held keeps the held one and lets nothing go: the slot is filled
    /// only where it is empty. Turned red by a lay that assigns over the slot, which gives the held
    /// region back to its memory and holds the new one.
    #[test]
    fn a_region_laid_over_one_held_keeps_the_held_one() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        /// The allocator's memory, counting the bytes given back.
        struct Counted {
            released: AtomicUsize,
        }

        impl ArenaMemory for Counted {
            fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
                wz_capi_coop::arena::AllocatorMemory.reserve(layout)
            }

            unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
                self.released.fetch_add(layout.size(), Ordering::SeqCst);
                // SAFETY: the caller's: `reserve` gave `base` for `layout`, given back once.
                unsafe { wz_capi_coop::arena::AllocatorMemory.release(base, layout) }
            }
        }

        static COUNTED: Counted = Counted {
            released: AtomicUsize::new(0),
        };
        let mut reserved = Reserved::apart();
        let held = reserved
            .region_from(|bytes| arena_memory(AnyMemory::of(&COUNTED), bytes))
            .expect("the test's heap has the memory")
            .table
            .base();
        let plan = first_plan().expect("pools");
        let tail = Tail::taken();
        let bytes = region_bytes(plan, tail).expect("a region");
        let (base, origin) =
            arena_memory(AnyMemory::of(&COUNTED), bytes).expect("the test's heap has the memory");
        // SAFETY: `base` and `origin` are a block of the region's bytes from `arena_memory`; the
        // slot holds a region, the case under test, so the block is left alone.
        unsafe { reserved.lay(base, plan, tail, origin) };
        assert_eq!(
            reserved.pools().map(|pools| pools.table.base()),
            Some(held),
            "the held region is kept"
        );
        assert_eq!(COUNTED.released.load(Ordering::SeqCst), 0, "nothing let go");
        // SAFETY: the block the lay left alone is nobody's, given back once and unused.
        unsafe { origin.free(base) };
        drop(reserved);
        assert_eq!(
            COUNTED.released.load(Ordering::SeqCst),
            2 * bytes,
            "each block given back once"
        );
    }

    /// A region opens the instruments over the tail after its table, and lets them go before its
    /// memory goes; a second region over instruments open already uses them and lets nothing go.
    /// Turned red by a region that opens nothing (`open_instruments` not called from `lay`), one
    /// whose drop leaves them open, or one that opens over another's.
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    #[test]
    fn a_region_opens_its_instruments_over_its_tail_and_lets_them_go_with_it() {
        use wz_node_time::instruments::Standing;

        let mut first = Reserved::apart();
        let instruments = first.instruments;
        assert_eq!(instruments.standing(), Standing::Unopened);
        let pools = first
            .region()
            .expect("the test's heap has the memory")
            .table
            .bytes();
        assert_eq!(instruments.standing(), Standing::Open);
        #[cfg(feature = "event-ring")]
        assert_eq!(
            instruments.with_log(|log| log.capacity()),
            Ok(Tail::taken().slots.log),
            "the doors reach the log, of as many slots as the limits lend"
        );
        #[cfg(feature = "clock-source")]
        assert_eq!(
            instruments.with_clocks(|clocks| clocks.is_empty()),
            Ok(true),
            "the doors reach the registry, laid empty"
        );
        let (at, _) = Tail::taken().placed(pools).expect("a tail");
        assert!(at >= pools, "the tail lies after the pools");

        let mut second = Reserved::apart();
        second.instruments = instruments;
        assert!(second.region().is_some());
        assert!(
            second.pools().is_some_and(|p| p.instruments.is_none()),
            "the second region opens nothing"
        );
        drop(second);
        assert_eq!(
            instruments.standing(),
            Standing::Open,
            "and lets nothing go"
        );

        drop(first);
        assert_eq!(instruments.standing(), Standing::Released);
    }

    /// The held values are the capacities the declaration classes as counts the first open
    /// states, each once and no other: the configs' count, made before any open, is not among
    /// them. Turned red by an id dropped from either list, or added to one alone.
    #[test]
    fn the_held_values_are_the_declarations_process_open_counts() {
        let open_counts = &wz_session_core::limits::PROCESS_OPEN_COUNTS;
        let ids = HELD_ROWS.map(|row| row.id);
        assert_eq!(ids.len(), open_counts.len());
        for id in ids {
            let found = open_counts.iter().filter(|&&open| open == id).count();
            assert_eq!(found, 1, "{id} among the process open counts");
        }
        for id in open_counts {
            let found = ids.iter().filter(|&&held| held == *id).count();
            assert_eq!(found, 1, "{id} among the held values");
        }
    }

    /// Each pool counts its own takes, give-backs and refusals, apart from a pool of another kind
    /// whose slots are of the same size and so of the same class. Turned red by a count kept by
    /// class alone, or a give-back uncounted in the pool the place lies in.
    #[test]
    fn each_pool_counts_its_own_objects_apart_from_a_kind_of_the_same_size() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Sample, 1, 16), (Kind::Config, 2, 16)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, false) };
        let sample = pools.take(Kind::Sample, 16).expect("the one sample slot");
        assert_eq!(
            pools.take(Kind::Sample, 16),
            None,
            "the sample pool is full"
        );
        let config = pools.take(Kind::Config, 16).expect("a config slot");
        let samples = pools.pool_report(Kind::Sample as usize);
        let configs = pools.pool_report(Kind::Config as usize);
        assert_eq!(
            (
                samples.slots,
                samples.in_use,
                samples.high_water,
                samples.refused
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(
            (
                configs.slots,
                configs.in_use,
                configs.high_water,
                configs.refused
            ),
            (2, 1, 1, 0)
        );
        assert_eq!((samples.slot_bytes, samples.bytes), (16, 16));
        assert_eq!((configs.slot_bytes, configs.bytes), (16, 32));
        let class = pools.report(0);
        assert_eq!(
            (class.in_use, class.refused),
            (2, 1),
            "CONTROL: the class sums both kinds"
        );
        assert!(pools.give_back(config));
        assert_eq!(pools.pool_report(Kind::Config as usize).in_use, 0);
        assert_eq!(
            pools.pool_report(Kind::Sample as usize).in_use,
            1,
            "a give-back of a config leaves the sample counted"
        );
        assert!(pools.give_back(sample));
        assert_eq!(pools.pool_report(Kind::Sample as usize).in_use, 0);
        assert_eq!(pools.pool_report(Kind::Config as usize).high_water, 1);
    }

    /// An open that states more of a held value than its pool holds is a refusal of that pool.
    /// Turned red by a refusal counted in the class alone.
    #[test]
    fn an_open_past_a_held_value_is_a_refusal_of_its_pool() {
        let mut pools = no_pools();
        let (at, row) = HELD_ROWS
            .iter()
            .enumerate()
            .find(|(_, row)| row.pool < POOLS)
            .expect("the build keeps a pool of some held value");
        let mut one = Held([0; HELD]);
        one.0[at] = 1;
        assert_eq!(pools.admit(&one), Err(OpenRefusal::PastCounts));
        assert_eq!(pools.pool_report(row.pool).refused, 1, "{}", row.id);
        let others: usize = (0..POOLS)
            .filter(|&pool| pool != row.pool)
            .map(|pool| pools.pool_report(pool).refused)
            .sum();
        assert_eq!(others, 0, "no other pool counts it");
    }

    /// A payload block and a refusal are counted in the arena's pool alone, the block's bytes and
    /// the one refusal, never in a pool of slots. Turned red by a payload counted in a kind's pool.
    #[test]
    fn a_payload_is_counted_in_the_arenas_pool_alone() {
        let mut memory = Memory([0; 512]);
        let plan = payload_plan(&[(Kind::Sample, 1, 32)], 256);
        let mut pools = payload_pools(&mut memory, &plan);
        let (small, one) = pools.take_payload(32, 0).expect("a block");
        let (middle, other) = pools.take_payload(33, 0).expect("a block");
        assert_eq!(pools.payload_report().in_use, one + other);
        assert_eq!(pools.take_payload(1000, 0), None);
        assert_eq!(pools.payload_report().refused, 1);
        let slots: usize = (0..POOLS)
            .filter(|&pool| pool != PAYLOAD_POOL)
            .map(|pool| {
                let report = pools.pool_report(pool);
                report.in_use + report.refused
            })
            .sum();
        assert_eq!(slots, 0, "no pool of slots counts it");
        assert!(pools.give_back(small) && pools.give_back(middle));
        assert_eq!(pools.payload_report().in_use, 0);
    }

    /// The door's numbers name the kinds' own pools and, after them, the payload arena's; a gap
    /// and a number past the last, the arena's two retired numbers among them, name none. Turned
    /// red by a number moved off its kind, or a gap read as a kind.
    #[test]
    fn the_doors_numbers_name_each_kinds_own_pool() {
        assert_eq!(pool_of_kind(6), Ok(Kind::Sample as usize));
        assert_eq!(pool_of_kind(10), Ok(Kind::Config as usize));
        assert_eq!(pool_of_kind(14), Ok(Kind::Encoding as usize));
        assert_eq!(pool_of_kind(24), Ok(PAYLOAD_POOL));
        for gap in [
            1,
            2,
            3,
            4,
            5,
            9,
            12,
            17,
            19,
            22,
            25,
            26,
            KIND_NUMBERS,
            usize::MAX,
        ] {
            assert_eq!(pool_of_kind(gap), Err(KindNotReported::NoSuchKind), "{gap}");
        }
        assert_eq!(pool_of_kind(0), Err(KindNotReported::NotKept));
        assert_eq!(
            pool_of_kind(13),
            Err(KindNotReported::NotKept),
            "a declared key lies in the program's own struct"
        );
        #[cfg(feature = "query")]
        assert_eq!(pool_of_kind(7), Ok(Kind::Reply as usize));
    }
}
