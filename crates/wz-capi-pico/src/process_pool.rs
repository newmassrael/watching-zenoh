// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process pools: the places of the objects a program holds through this ABI that no session
//! holds for it, reserved once for the whole process, so that a program which made its first
//! object makes no allocation for them while it runs.
//!
//! # What they hold
//!
//! Each kind of object has a pool of its own (`crate::object_slot::Kind`): the objects behind the
//! owned handles (on the tokio engine its sessions and queriers, and the samples,
//! replies, queries and encodings a program holds), and what a program makes before any session:
//! its configs and the hellos it keeps. Beside them lie three pools of payload blocks: the bytes the
//! owned payloads, strings and slices carry, each in a block of the smallest of the three whose
//! blocks hold it and that has one free ([`PAYLOAD_BLOCKS`]); an owned payload itself takes no
//! place here, as its value holds it (`crate::bytes::ByteBuf`). Every pool is one of fixed
//! blocks, taken from its list of free blocks and given back to the pool its address lies in, by
//! the same code for an object and for a payload's bytes. A session of the cooperative engine
//! lies in its own arena, not here, and so do its entities, each in a place its open laid out
//! under the session's own limit (`crate::object_slot::held_places`): a count of the pools' for
//! an entity does not apply there, and no pool holds the session. Where the doors are, the count of
//! sessions a program states holds the cooperative engine's table of engines to that many rows
//! (`wz_capi_coop::RowClaim::hold_to`), one row for each session open at once, so the open of one
//! more is refused by its engine's claim of a row.
//!
//! The pools are in every library without the tokio engine, the C library's form with no heap, and
//! in one with it that has the doors which let a program reserve them itself (`object-pool`,
//! `crate::object_pool`). The build script says which (`wz_process_pools`); a library of the
//! tokio engine without the doors places its objects on the heap, as its sessions allocate.
//!
//! # Reserving
//!
//! The pools are one region, laid out by one plan and reserved once, in one block
//! ([`Reserved::region`]): by a program's first object (`z_config_default`), from the build's
//! counts, unless the program reserved its own before it through the doors. On the cooperative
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
//! pending `MAX_PENDING_QUERIES` and `MAX_PENDING_LIVELINESS_GETS`),
//! `HELD_SAMPLES`,
//! `HELD_REPLIES`, `HELD_QUERIES` and `HELD_ENCODINGS` of the values it holds, `HELD_CONFIGS`
//! configs, `HELD_HELLOS` kept hellos, and `HELD_SMALL_PAYLOAD_BLOCKS`,
//! `HELD_MEDIUM_PAYLOAD_BLOCKS` and `HELD_LARGE_PAYLOAD_BLOCKS` payload blocks. An open's
//! refusal is judged by the held values alone: a session's own objects that still lie here (its
//! declared keys) are held to the region's count at each take, as a pool holds any object.
//!
//! # The counts and the limits of a session
//!
//! A session's entities are bounded by the limits it opens under: its queriers by
//! `MAX_QUERIERS`, its declared keys by `MAX_DECLARED_KEYEXPRS`, and so on for each kind a pool
//! holds. A subscriber, a queryable, a liveliness token and a liveliness subscriber take no slot
//! here in any engine: the handle of one is its row in its session's table
//! (`crate::entity_handle`), which the limit of its kind bounds. A count of one of those a pool holds left at zero takes the bound of its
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

#[cfg(not(feature = "engine-tokio"))]
use wz_capi_coop::arena::ArenaMemory;
use wz_platform::sync::Lock;
use wz_session_core::caps;
use wz_session_core::limit_binding::Quota;
use wz_session_core::limits::SessionLimits;

use crate::object_slot::Kind;
use crate::result::{ZResult, Z_ERR_SYSTEM_OUT_OF_MEMORY};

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

/// How many pools of payload blocks there are: a small, a middle and a largest size.
pub(crate) const PAYLOAD_CLASSES: usize = 3;

/// The largest message a session of the build hands a program: one rejoined from fragments, or
/// one that arrives whole in a batch of either kind, which no rejoining ceiling measures.
const LARGEST_MESSAGE: usize = larger(
    larger(caps::PICO_FRAG_MAX_BYTES, caps::PICO_UNICAST_BATCH_BYTES),
    caps::PICO_MULTICAST_BATCH_BYTES,
);

/// The bytes of each block of the largest pool of payload blocks: the largest message, the longest
/// key a session holds and the head of the block they lie in, so every payload a session hands a
/// program has a block that holds it, whatever the counts, and a sample kept past its callback
/// copies its key and the message's bytes it reads into one block (`crate::pubsub::SampleParts`).
pub(crate) const LARGEST_BLOCK: usize = block_of(
    LARGEST_MESSAGE
        .saturating_add(caps::MAX_KEYEXPR_BYTES)
        .saturating_add(crate::bytes::HEAD),
);

/// The bytes of each block of the three pools of payload blocks, in the order their counts are
/// stated: the two the limits state, and the largest.
const PAYLOAD_BLOCKS: [usize; PAYLOAD_CLASSES] = [
    block_of(caps::PAYLOAD_SMALL_BLOCK_BYTES),
    block_of(caps::PAYLOAD_MEDIUM_BLOCK_BYTES),
    LARGEST_BLOCK,
];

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
    /// Queriers of each session.
    pub(crate) queriers: usize,
    /// Key expressions of each session a program holds declared (`z_declare_keyexpr`).
    pub(crate) keyexprs: usize,
    /// The blocks of each pool of payload blocks, small, middle and largest
    /// ([`PAYLOAD_BLOCKS`]).
    pub(crate) payload_blocks: [usize; PAYLOAD_CLASSES],
    /// Owned encodings, each with room for a schema of `MAX_ENCODING_SCHEMA_BYTES`.
    pub(crate) encodings: usize,
    /// Gets each session holds pending, its queriers' and its advanced subscribers' among them.
    pub(crate) gets: usize,
    /// Liveliness gets each session holds pending.
    pub(crate) liveliness_gets: usize,
    /// Declaration watches of each session.
    pub(crate) decl_watches: usize,
    /// Transport events listeners of each session.
    pub(crate) transport_events_listeners: usize,
    /// Advanced publishers of each session.
    pub(crate) advanced_publishers: usize,
    /// Advanced subscribers of each session, owned and background.
    pub(crate) advanced_subscribers: usize,
    /// Link events listeners of each session.
    pub(crate) link_events_listeners: usize,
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
        queriers: 0,
        keyexprs: 0,
        payload_blocks: [0; PAYLOAD_CLASSES],
        encodings: 0,
        gets: 0,
        liveliness_gets: 0,
        decl_watches: 0,
        transport_events_listeners: 0,
        advanced_publishers: 0,
        advanced_subscribers: 0,
        link_events_listeners: 0,
    };
}

/// A value a program holds apart from any session: the `HELD_*` limit the first open's config
/// states its count by, as its declaration spells it (`crate::config_limits`), and the build's
/// value of it, the most a statement may ask, the build reserving memory for no more.
#[derive(Clone, Copy, Debug)]
struct HeldRow {
    /// Read by name only where the limits key states a count (`config-limits`) and by the tests.
    #[cfg(any(test, feature = "config-limits"))]
    id: &'static str,
    build: usize,
    /// The pool that holds the value among a plan's, or [`POOLS`] where the build has none.
    pool: usize,
}

/// How many values a program holds apart from any session.
pub(crate) const HELD: usize = 8;

/// Every value a program holds apart from any session, in the order of [`Held`]'s counts: one
/// table a statement's name is found in and its count bounded by, so the doors that read one
/// walk it once rather than branch on each name. The configs' count is not among them: the
/// first config is made before any open states anything.
const HELD_ROWS: [HeldRow; HELD] = [
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_SAMPLES",
        build: caps::HELD_SAMPLES,
        pool: Kind::Sample as usize,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_REPLIES",
        build: caps::HELD_REPLIES,
        pool: REPLY_POOL,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_QUERIES",
        build: caps::HELD_QUERIES,
        pool: QUERY_POOL,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_ENCODINGS",
        build: caps::HELD_ENCODINGS,
        pool: Kind::Encoding as usize,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_HELLOS",
        build: caps::HELD_HELLOS,
        pool: HELLO_POOL,
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_SMALL_PAYLOAD_BLOCKS",
        build: caps::HELD_SMALL_PAYLOAD_BLOCKS,
        pool: payload_pool(0),
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_MEDIUM_PAYLOAD_BLOCKS",
        build: caps::HELD_MEDIUM_PAYLOAD_BLOCKS,
        pool: payload_pool(1),
    },
    HeldRow {
        #[cfg(any(test, feature = "config-limits"))]
        id: "HELD_LARGE_PAYLOAD_BLOCKS",
        build: caps::HELD_LARGE_PAYLOAD_BLOCKS,
        pool: payload_pool(2),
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
    #[cfg(all(wz_process_pools, any(feature = "scout", feature = "scout-mcu")))]
    let pool = Kind::Hello as usize;
    #[cfg(not(all(wz_process_pools, any(feature = "scout", feature = "scout-mcu"))))]
    let pool = POOLS;
    pool
};

/// The pool of the payload blocks of `class` (small, middle, largest), after the kinds' and in
/// the order of the blocks' bytes, as [`Plan::with_payloads`] lays them: its rank among the
/// classes, a class of the same bytes as an earlier one after it.
const fn payload_pool(class: usize) -> usize {
    let mut own = 0;
    let mut rest: &[usize] = &PAYLOAD_BLOCKS;
    let mut at: usize = 0;
    while let [bytes, tail @ ..] = rest {
        if at == class {
            own = *bytes;
        }
        at = at.saturating_add(1);
        rest = tail;
    }
    let mut rank: usize = 0;
    rest = &PAYLOAD_BLOCKS;
    at = 0;
    while let [bytes, tail @ ..] = rest {
        if *bytes < own || (*bytes == own && at < class) {
            rank = rank.saturating_add(1);
        }
        at = at.saturating_add(1);
        rest = tail;
    }
    KINDS.saturating_add(rank)
}

/// The counts of the values a program holds apart from any session, one for each row of
/// [`HELD_ROWS`] and in its order: samples, replies, queries, encodings, hellos, and the small,
/// middle and largest payload blocks, as [`Counts::payload_blocks`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Held([usize; HELD]);

impl Held {
    /// The build's values.
    pub(crate) const BUILD: Self = {
        let mut counts = [0; HELD];
        let mut rows: &[HeldRow] = &HELD_ROWS;
        let mut at: usize = 0;
        while let [row, rest @ ..] = rows {
            put(&mut counts, at, row.build);
            at = at.saturating_add(1);
            rows = rest;
        }
        Self(counts)
    };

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
    Unbounded,
    /// More slots, or more bytes, than the address space holds.
    TooLarge,
    /// No slot at all.
    Empty,
}

/// The bounds the limits of a session put on its entities, `None` where a limit holds none.
#[cfg(any(test, feature = "object-pool"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    queriers: Option<usize>,
    keyexprs: Option<usize>,
    gets: Option<usize>,
    liveliness_gets: Option<usize>,
    decl_watches: Option<usize>,
    transport_events_listeners: Option<usize>,
    advanced_publishers: Option<usize>,
    advanced_subscribers: Option<usize>,
    link_events_listeners: Option<usize>,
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
            queriers: each::<{ caps::MAX_QUERIERS }>(limits.max_queriers()),
            keyexprs: each::<{ caps::MAX_DECLARED_KEYEXPRS }>(limits.max_declared_keyexprs()),
            gets: each::<{ caps::MAX_PENDING_QUERIES }>(limits.max_pending_queries()),
            liveliness_gets: each::<{ caps::MAX_PENDING_LIVELINESS_GETS }>(
                limits.max_pending_liveliness_gets(),
            ),
            decl_watches: each::<{ caps::MAX_DECL_WATCHES }>(limits.max_decl_watches()),
            transport_events_listeners: each::<{ caps::MAX_TRANSPORT_EVENTS_LISTENERS }>(
                limits.max_transport_events_listeners(),
            ),
            advanced_publishers: each::<{ caps::MAX_ADVANCED_PUBLISHERS }>(
                limits.max_advanced_publishers(),
            ),
            advanced_subscribers: each::<{ caps::MAX_ADVANCED_SUBSCRIBERS }>(
                limits.max_advanced_subscribers(),
            ),
            link_events_listeners: each::<{ caps::MAX_LINK_EVENTS_LISTENERS }>(
                limits.max_link_events_listeners(),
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
const fn per_session(each: usize, sessions: usize) -> Result<usize, Unplanned> {
    match each.checked_mul(sessions) {
        Some(all) => Ok(all),
        None => Err(Unplanned::TooLarge),
    }
}

/// How many of an entity the pools hold for `sessions` sessions: `stated` held to `bound`, the
/// bound itself for a count left at zero. A build without the plane (`has` false) holds none,
/// whatever its limit says.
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
        queriers: planned!(bounded(
            cfg!(feature = "query"),
            sessions,
            stated.queriers,
            bounds.queriers,
        )),
        keyexprs: planned!(bounded(true, sessions, stated.keyexprs, bounds.keyexprs)),
        payload_blocks: stated.payload_blocks,
        encodings: stated.encodings,
        gets: planned!(bounded(
            cfg!(feature = "query"),
            sessions,
            stated.gets,
            bounds.gets,
        )),
        liveliness_gets: planned!(bounded(
            cfg!(feature = "liveliness-get"),
            sessions,
            stated.liveliness_gets,
            bounds.liveliness_gets,
        )),
        decl_watches: planned!(bounded(
            cfg!(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            )),
            sessions,
            stated.decl_watches,
            bounds.decl_watches,
        )),
        transport_events_listeners: planned!(bounded(
            cfg!(feature = "connectivity"),
            sessions,
            stated.transport_events_listeners,
            bounds.transport_events_listeners,
        )),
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
        link_events_listeners: planned!(bounded(
            cfg!(feature = "connectivity"),
            sessions,
            stated.link_events_listeners,
            bounds.link_events_listeners,
        )),
    })
}

/// How many kinds of object have a pool: the variants of `Kind`, those a build has none of
/// included, so each keeps its index in every build.
const KINDS: usize = 23;

/// How many pools there are: one for each kind, then the pools of payload blocks, smallest first.
const POOLS: usize = KINDS + PAYLOAD_CLASSES;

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

/// Each pool, its slots and the bytes of each: one for each kind, then the pools of payload
/// blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    slots: [usize; POOLS],
    sizes: [usize; POOLS],
}

impl Plan {
    /// The pools `objects` make: one per kind, each slot of the size of that kind's object.
    #[cfg(any(test, feature = "object-pool"))]
    pub(crate) const fn of(objects: &Counts) -> Result<Self, Unplanned> {
        Self::laid(objects).checked()
    }

    /// This plan, where it holds a slot and its pools' bytes fit the address space.
    const fn checked(self) -> Result<Self, Unplanned> {
        let mut holds = false;
        let mut rest: &[usize] = &self.slots;
        while let [slots, tail @ ..] = rest {
            holds |= *slots != 0;
            rest = tail;
        }
        if !holds {
            return Err(Unplanned::Empty);
        }
        planned!(self.bytes());
        Ok(self)
    }

    /// The pools `objects` make, unchecked: a plan of no slot, or of more bytes than the address
    /// space holds, is laid out all the same, and refused where it is checked
    /// ([`Self::checked`]). Its slots' bytes are copied from [`Self::SIZES`] whole, not written one
    /// pool at a time where an open lays its plan.
    const fn laid(objects: &Counts) -> Self {
        Self {
            slots: Self::listed(objects).slots,
            sizes: Self::SIZES,
        }
    }

    /// The bytes of a slot of each pool in every plan the build lays, whatever its counts: each
    /// kind's object's, then the payload blocks', smallest first.
    const SIZES: [usize; POOLS] = Self::listed(&Counts::NONE).sizes;

    /// Each kind's pool of its count of `objects` and the payload blocks' pools: the one listing
    /// of the pools a build has, which [`Self::laid`] takes the slots of.
    const fn listed(objects: &Counts) -> Self {
        let mut plan = Self {
            slots: [0; POOLS],
            sizes: [0; POOLS],
        }
        .with_payloads(&objects.payload_blocks);
        // A session of the tokio engine lies in its slot. One of the cooperative engine lies in
        // its own arena and takes a row of its engine's table, to which the doors hold the
        // sessions the program reserved (`install`), so no pool of the process holds it.
        #[cfg(feature = "engine-tokio")]
        {
            plan = plan.with::<crate::session::SessionPlace>(Kind::Session, objects.sessions);
        }
        // An entity of the cooperative engine lies in its own session's arena, as many as the
        // limit that session opened under admits (`crate::object_slot::held_places`): a pool of
        // the process's would let one session's entities spend another's.
        // A publisher, a subscriber, a queryable, a liveliness token and a liveliness subscriber
        // keep no place: their handles are their engine and their row
        // (`crate::entity_handle::EntityHandle`, `crate::pubsub::PublisherHandle`).
        plan = plan.with::<crate::pubsub::KeptSample>(Kind::Sample, objects.samples);
        #[cfg(feature = "query")]
        {
            plan = plan.with::<crate::get::ReplyMarshal>(Kind::Reply, objects.replies);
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
        #[cfg(all(feature = "engine-tokio", feature = "query"))]
        {
            plan = plan.with::<crate::object_slot::Answering<crate::querier::QuerierState>>(
                Kind::Querier,
                objects.queriers,
            );
        }
        plan = plan.with::<crate::keyexpr::DeclaredKeyexpr>(Kind::Keyexpr, objects.keyexprs);
        plan = plan.with::<crate::encoding::HeldEncoding>(Kind::Encoding, objects.encodings);
        #[cfg(all(feature = "engine-tokio", feature = "query"))]
        {
            plan = plan.with::<crate::get_row::GetRecord>(Kind::Get, objects.gets);
        }
        #[cfg(all(feature = "engine-tokio", feature = "liveliness-get"))]
        {
            plan = plan
                .with::<crate::get_row::GetRecord>(Kind::LivelinessGet, objects.liveliness_gets);
        }
        #[cfg(all(
            feature = "engine-tokio",
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            )
        ))]
        {
            plan =
                plan.with::<crate::decl_watch::WatchPlace>(Kind::DeclWatch, objects.decl_watches);
        }
        #[cfg(all(feature = "engine-tokio", feature = "connectivity"))]
        {
            plan = plan.with::<crate::connectivity::ListenerPlace>(
                Kind::TransportEventsListener,
                objects.transport_events_listeners,
            );
        }
        #[cfg(all(feature = "engine-tokio", feature = "advanced"))]
        {
            plan = plan.with::<crate::advanced::AdvPubPlace>(
                Kind::AdvancedPublisher,
                objects.advanced_publishers,
            );
            plan = plan.with::<crate::advanced::AdvSubPlace>(
                Kind::AdvancedSubscriber,
                objects.advanced_subscribers,
            );
        }
        #[cfg(all(feature = "engine-tokio", feature = "connectivity"))]
        {
            plan = plan.with::<crate::connectivity::ListenerPlace>(
                Kind::LinkEventsListener,
                objects.link_events_listeners,
            );
        }
        plan
    }

    /// This plan with the pool of `kind`: `count` slots, each of the bytes a slot for a `T` takes.
    const fn with<T>(mut self, kind: Kind, count: usize) -> Self {
        put(&mut self.slots, kind as usize, count);
        put(&mut self.sizes, kind as usize, const { slot_size::<T>() });
        self
    }

    /// This plan with the pools of payload blocks after the kinds', `blocks` of each size of
    /// [`PAYLOAD_BLOCKS`], laid smallest first: a payload's walk over them meets the smallest that
    /// holds it first, whatever order the limits state the sizes in.
    const fn with_payloads(mut self, blocks: &[usize; PAYLOAD_CLASSES]) -> Self {
        let [small, middle, largest] = *blocks;
        let [small_bytes, middle_bytes, largest_bytes] = PAYLOAD_BLOCKS;
        let pools = ascending([
            (small_bytes, small),
            (middle_bytes, middle),
            (largest_bytes, largest),
        ]);
        let mut at = KINDS;
        let mut rest: &[(usize, usize)] = &pools;
        while let [(size, count), tail @ ..] = rest {
            put(&mut self.slots, at, *count);
            put(&mut self.sizes, at, *size);
            at = at.saturating_add(1);
            rest = tail;
        }
        self
    }

    /// The bytes every pool's slots take together.
    const fn slot_bytes(&self) -> Result<usize, Unplanned> {
        let mut total: usize = 0;
        let mut pools: (&[usize], &[usize]) = (&self.slots, &self.sizes);
        while let ([slots, slots_rest @ ..], [size, sizes_rest @ ..]) = pools {
            total = match slots.checked_mul(*size) {
                Some(bytes) => match total.checked_add(bytes) {
                    Some(total) => total,
                    None => return Err(Unplanned::TooLarge),
                },
                None => return Err(Unplanned::TooLarge),
            };
            pools = (slots_rest, sizes_rest);
        }
        Ok(total)
    }

    /// The bytes the pools take together.
    pub(crate) const fn bytes(&self) -> Result<usize, Unplanned> {
        self.slot_bytes()
    }
}

/// The three pools of payload blocks, each a block's bytes and its count, ordered by the bytes.
const fn ascending(pools: [(usize, usize); PAYLOAD_CLASSES]) -> [(usize, usize); PAYLOAD_CLASSES] {
    let [a, b, c] = pools;
    let (a, b) = if b.0 < a.0 { (b, a) } else { (a, b) };
    let (b, c) = if c.0 < b.0 { (c, b) } else { (b, c) };
    let (a, b) = if b.0 < a.0 { (b, a) } else { (a, b) };
    [a, b, c]
}

/// Where the memory of the pools came from, and so what giving them up does with it.
#[derive(Clone, Copy)]
enum Origin {
    /// The heap's, one allocation of this layout, freed when the pools are given up.
    #[cfg(any(test, feature = "object-pool", feature = "engine-tokio"))]
    Heap(Layout),
    /// A session arena's memory, one block of this layout, given back to it when the pools are
    /// given up.
    #[cfg(not(feature = "engine-tokio"))]
    Memory(&'static dyn ArenaMemory, Layout),
    /// The program's, handed back untouched when the pools are given up.
    #[cfg(any(test, feature = "object-pool-region"))]
    Program,
}

impl Origin {
    /// Let go of the memory at `base` as its origin says.
    ///
    /// # Safety
    /// `base` is the memory this origin describes, and nothing uses it after.
    unsafe fn free(self, base: NonNull<u8>) {
        match self {
            // SAFETY: the caller's: the doors' entry took `base` for `layout` (`heap_memory`).
            #[cfg(any(test, feature = "object-pool", feature = "engine-tokio"))]
            Origin::Heap(layout) => unsafe { crate::object::give(base, layout) },
            #[cfg(not(feature = "engine-tokio"))]
            Origin::Memory(memory, layout) => memory.release(base, layout),
            #[cfg(any(test, feature = "object-pool-region"))]
            Origin::Program => {}
        }
    }
}

/// The pool of one kind: where its slots start, their bytes, how many of them were ever handed
/// out, and the slots given back, linked through their first word.
///
/// A slot never handed out is not on the list: the pool hands out its untouched slots in order
/// after the list is empty, so laying the pools out writes nothing into their slots and the
/// reservation is not a pass over every slot of every kind.
#[derive(Clone, Copy, Debug)]
struct Pool {
    /// The offset of its first slot from the start of the memory.
    start: usize,
    slots: usize,
    size: usize,
    /// The slots handed out at least once: the next untouched slot is this one.
    fresh: usize,
    free: Option<NonNull<u8>>,
}

/// Every pool of no slot: the pools before they are laid out.
const NO_POOLS: &[Pool; POOLS] = &[Pool {
    start: 0,
    slots: 0,
    size: 0,
    fresh: 0,
    free: None,
}; POOLS];

impl Pool {
    /// A free slot of this pool, or `None` when it has none: a slot given back before an untouched
    /// one, and the untouched ones lowest first. Counted by its caller.
    ///
    /// # Safety
    /// The pool was laid over the memory at `base`.
    unsafe fn take(&mut self, base: NonNull<u8>) -> Option<NonNull<u8>> {
        if let Some(slot) = self.free {
            // SAFETY: the first word of a slot on the list is the link to the next one, written
            // when it was given back.
            self.free = unsafe { slot.as_ptr().cast::<Option<NonNull<u8>>>().read() };
            return Some(slot);
        }
        if self.fresh >= self.slots {
            return None;
        }
        // SAFETY: an untouched slot lies within the pool's slots, inside the memory the pools were
        // laid over, which is not null; the plan counted those bytes with checked arithmetic, so
        // the slot's offset does not saturate.
        let slot = unsafe {
            NonNull::new_unchecked(
                base.as_ptr()
                    .add(self.start)
                    .add(self.fresh.saturating_mul(self.size)),
            )
        };
        self.fresh = self.fresh.saturating_add(1);
        Some(slot)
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
    pub(crate) in_use: usize,
    pub(crate) high_water: usize,
    pub(crate) refused: usize,
}

/// Every pool, laid out over one memory: each pool's slots after the one before, the kinds' first,
/// then the pools of payload blocks.
pub(crate) struct Pools {
    base: NonNull<u8>,
    /// The bytes of the slots, from `base`.
    bytes: usize,
    origin: Origin,
    pools: [Pool; POOLS],
    /// Where each pool ends, from `base`: the pools lie one after another, so the pool a place
    /// lies in is the first that ends past it.
    ends: [usize; POOLS],
    #[cfg(any(test, feature = "object-pool"))]
    counts: [ClassCount; CLASSES + 1],
    /// What each pool has done, the same counts as [`Self::counts`] kept pool by pool, so a
    /// report names the kind that holds or was refused a slot and not only its class.
    #[cfg(any(test, feature = "object-pool"))]
    by_pool: [ClassCount; POOLS],
}

impl Pools {
    /// Pools of no slot over the memory at `base`, which [`Self::lay`] lays where they are held:
    /// what it fills is too large to be laid aside and copied in.
    fn unlaid(base: NonNull<u8>, origin: Origin) -> Self {
        Self {
            base,
            bytes: 0,
            origin,
            pools: *NO_POOLS,
            ends: [0; POOLS],
            #[cfg(any(test, feature = "object-pool"))]
            counts: [ClassCount::default(); CLASSES + 1],
            #[cfg(any(test, feature = "object-pool"))]
            by_pool: [ClassCount::default(); POOLS],
        }
    }

    /// Lay `plan` out over the pools' memory, every slot free and none of them written. The bytes
    /// they take together are counted here, held at `usize::MAX`, which no layout admits, where
    /// they would pass it: the plan's bytes, which its memory was sized by.
    ///
    /// # Safety
    /// The pools are [`Self::unlaid`] and hold no object. Before a slot is taken their `base` is
    /// aligned to `SLOT_ALIGN`, the `self.bytes` bytes from it are writable and used by nothing
    /// else while the pools live, and their `origin` says where they came from.
    unsafe fn lay(&mut self, plan: &Plan) {
        let mut at: usize = 0;
        let planned = plan.slots.iter().zip(plan.sizes.iter());
        let laid = self.pools.iter_mut().zip(self.ends.iter_mut());
        for ((pool, end), (&slots, &size)) in laid.zip(planned) {
            pool.size = size;
            pool.start = at;
            pool.slots = slots;
            at = at.saturating_add(slots.saturating_mul(size));
            *end = at;
        }
        self.bytes = at;
    }

    /// Lay `plan` out over the memory at `base`, every slot free and none of them written.
    ///
    /// # Safety
    /// As [`Self::lay`], for `base` and `origin`.
    #[cfg(test)]
    unsafe fn over(base: NonNull<u8>, plan: &Plan, origin: Origin) -> Self {
        let mut pools = Self::unlaid(base, origin);
        pools.lay(plan);
        pools
    }

    /// A free slot of the pool of `kind` for an object whose slot takes `size` bytes, or `None`
    /// when it has none, either counted where the pools are reported ([`Self::counted`]). Only
    /// that pool is asked: a slot of another kind's pool is never taken, so each kind holds what
    /// was stated for it and no more. A slot given back is taken before an untouched one, and the
    /// untouched ones go lowest first.
    fn take(&mut self, kind: Kind, size: usize) -> Option<NonNull<u8>> {
        let base = self.base;
        let pool = self.pools.get_mut(kind as usize)?;
        debug_assert!(
            pool.slots == 0 || size <= pool.size,
            "an object is taken from the pool of its own kind, whose slots hold it"
        );
        let size = pool.size;
        // SAFETY: the pool was laid over the memory at `base`.
        let slot = unsafe { pool.take(base) };
        self.counted(Some(kind as usize), size, slot)
    }

    /// A block of at least `bytes` bytes from the pools of payload blocks, and the bytes it has:
    /// one of the smallest pool whose blocks hold them and that has one free, the pools met smallest
    /// first; `None`, counted against the smallest pool that holds them, when none has, or against
    /// the bytes' own class when no pool's blocks hold them.
    fn take_payload(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        let base = self.base;
        // The smallest pool whose blocks hold the bytes, by its place among the pools and its
        // blocks' size: where a refusal is counted.
        let mut home = None;
        let mut taken = None;
        for (at, pool) in self.pools.iter_mut().enumerate().skip(KINDS) {
            if pool.size < bytes {
                continue;
            }
            home = home.or(Some((at, pool.size)));
            // SAFETY: the pool was laid over the memory at `base`.
            if let Some(block) = unsafe { pool.take(base) } {
                taken = Some((at, block, pool.size));
                break;
            }
        }
        match taken {
            Some((at, block, size)) => self
                .counted(Some(at), size, Some(block))
                .map(|block| (block, size)),
            None => {
                self.counted(
                    home.map(|(at, _)| at),
                    home.map_or(bytes, |(_, size)| size),
                    None,
                );
                None
            }
        }
    }

    /// Count a take from `pool`, of slots of `size` bytes, in that pool and in its class: one
    /// more in use, or one more refused for a `slot` of none. A refusal no pool's slots would
    /// have held names no pool and is counted in the class of its bytes alone. Out of line: an
    /// object's take and a payload's both end here.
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

    /// Whether `place` lies in the memory of the pools.
    #[cfg(test)]
    fn lies_in(&self, place: NonNull<u8>) -> bool {
        (place.as_ptr() as usize).wrapping_sub(self.base.as_ptr() as usize) < self.bytes
    }

    /// Whether `place` lies in the pools of payload blocks.
    #[cfg(test)]
    fn lies_in_payloads(&self, place: NonNull<u8>) -> bool {
        let at = (place.as_ptr() as usize).wrapping_sub(self.base.as_ptr() as usize);
        self.pools
            .get(KINDS)
            .is_some_and(|first| at >= first.start && at < self.bytes)
    }

    /// Give `place` back to the pool it lies in; `false` when it lies in none of them.
    fn give_back(&mut self, place: NonNull<u8>) -> bool {
        let at = (place.as_ptr() as usize).wrapping_sub(self.base.as_ptr() as usize);
        if at >= self.bytes {
            return false;
        }
        // The first pool that ends past the place, a pool of no slots ending where it starts.
        let kind = self.ends.partition_point(|&end| end <= at);
        let Some(pool) = self.pools.get_mut(kind) else {
            return false;
        };
        debug_assert_eq!(
            at.checked_sub(pool.start)
                .and_then(|offset| offset.checked_rem(pool.size)),
            Some(0),
            "a place given back is the start of a slot"
        );
        // SAFETY: the slot lies in this pool and was handed out, and its value is gone, so its
        // first word may hold the link.
        unsafe {
            place
                .as_ptr()
                .cast::<Option<NonNull<u8>>>()
                .write(pool.free)
        };
        pool.free = Some(place);
        #[cfg(any(test, feature = "object-pool"))]
        {
            let size = pool.size;
            let by_pool = self.by_pool.get_mut(kind);
            let by_class = self.counts.get_mut(count_of(size));
            for count in [by_pool, by_class].into_iter().flatten() {
                count.in_use = count.in_use.saturating_sub(1);
            }
        }
        true
    }

    /// Admit an open whose config states `asked`: these pools hold at least as many of each held
    /// value, each read in the one pool that holds it, a value the build has no pool of held by
    /// none. One past them is refused ([`OpenRefusal::PastCounts`]) and counted in the class of
    /// the pool that holds too few, as a take that finds it full is ([`Self::counted`]).
    fn admit(&mut self, asked: &Held) -> Result<(), OpenRefusal> {
        let short = HELD_ROWS.iter().zip(asked.0).find_map(|(row, count)| {
            self.pools
                .get(row.pool)
                .filter(|pool| count > pool.slots)
                .map(|pool| (row.pool, pool.size))
        });
        let Some((pool, size)) = short else {
            return Ok(());
        };
        self.counted(Some(pool), size, None);
        Err(OpenRefusal::PastCounts)
    }

    /// How many objects the pools hold now, the payloads' blocks among them.
    #[cfg(any(test, feature = "object-pool"))]
    fn held(&self) -> usize {
        self.counts
            .iter()
            .map(|count| count.in_use)
            .fold(0, usize::saturating_add)
    }

    /// The pool at `pool` among the pools (a kind's number, or a pool of payload blocks after
    /// the kinds) alone: its slots' size, its slots and their bytes, and its own counts.
    #[cfg(any(test, feature = "object-pool"))]
    fn pool_report(&self, pool: usize) -> ClassReport {
        let count = self.by_pool.get(pool).copied().unwrap_or_default();
        let (slots, size) = self
            .pools
            .get(pool)
            .map_or((0, 0), |pool| (pool.slots, pool.size));
        ClassReport {
            slot_bytes: size,
            slots,
            bytes: slots.saturating_mul(size),
            in_use: count.in_use,
            high_water: count.high_water,
            refused: count.refused,
        }
    }

    /// The pools of size class `class` together.
    #[cfg(any(test, feature = "object-pool"))]
    fn report(&self, class: usize) -> ClassReport {
        let count = self.counts.get(class).copied().unwrap_or_default();
        let pools = || {
            self.pools
                .iter()
                .filter(move |pool| count_of(pool.size) == class)
        };
        ClassReport {
            slot_bytes: slot_bytes(class),
            slots: pools().map(|pool| pool.slots).sum(),
            bytes: pools()
                .map(|pool| pool.slots.saturating_mul(pool.size))
                .sum(),
            in_use: count.in_use,
            high_water: count.high_water,
            refused: count.refused,
        }
    }
}

impl Drop for Pools {
    fn drop(&mut self) {
        // SAFETY: the pools are gone, and with them every use of their memory.
        unsafe { self.origin.free(self.base) }
    }
}

/// The process pools: one region, reserved once ([`Self::region`]), or none before the first
/// object and after a program's door gave it up (`release`).
struct Reserved {
    pools: Option<Pools>,
}

impl Reserved {
    /// None reserved.
    const NONE: Self = Self { pools: None };

    /// The region, reserved here from [`first_plan`] in one block of the build's memory
    /// ([`build_memory`]) when none is; `None` when that memory has none to give, and the next
    /// asking asks again. One body for every caller: an object's take, a payload block's and an
    /// open's judgement.
    #[inline(never)]
    fn region(&mut self) -> Option<&mut Pools> {
        self.region_from(build_memory)
    }

    /// [`Self::region`], reserved when none is from `memory`, which gives a block of the bytes it
    /// is asked, aligned to a slot, and the origin that lets it go, or `None` when it has none.
    fn region_from(
        &mut self,
        memory: impl FnOnce(usize) -> Option<(NonNull<u8>, Origin)>,
    ) -> Option<&mut Pools> {
        if self.pools.is_none() {
            let plan = first_plan()?;
            let (base, origin) = plan.bytes().ok().and_then(memory)?;
            // SAFETY: no region is held; the block is the origin's, of the plan's bytes, aligned
            // to the slot, and no one else's.
            unsafe { self.lay(base, plan, origin) };
        }
        self.pools.as_mut()
    }

    /// Hold `plan` laid out over the memory at `base` as the region, laid where it is held rather
    /// than returned and copied in: what it fills is too large to be laid aside.
    ///
    /// # Safety
    /// No region is held, and `base` and `origin` are as [`Pools::lay`] asks.
    unsafe fn lay(&mut self, base: NonNull<u8>, plan: &Plan, origin: Origin) {
        self.pools.insert(Pools::unlaid(base, origin)).lay(plan);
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

// SAFETY: the memory of the pools is reached only through the lock this is held behind, by one
// thread at a time, and no pointer into it is handed out except to the slot's own object.
unsafe impl Send for Reserved {}

static RESERVED: Lock<Reserved> = Lock::new(Reserved::NONE);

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
    RESERVED.with(|reserved| reserved.region()?.take(kind, size))
}

/// Admit an open whose config states `held`: the region, reserved here when none is, holds at
/// least as many of each held value ([`Pools::admit`]). Nothing is reserved for the open, so an
/// open makes no allocation for the pools but the region's own when it reserves the first.
pub(crate) fn admit_open(held: &Held) -> Result<(), OpenRefusal> {
    RESERVED.with(|reserved| reserved.admit_open(held))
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
    let Held([samples, replies, queries, encodings, hellos, small, middle, largest]) = *held;
    let bounds = Bounds {
        queriers: each::<{ caps::MAX_QUERIERS }>(limits.max_queriers()),
        keyexprs: each::<{ caps::MAX_DECLARED_KEYEXPRS }>(limits.max_declared_keyexprs()),
        gets: each::<{ caps::MAX_PENDING_QUERIES }>(limits.max_pending_queries()),
        liveliness_gets: each::<{ caps::MAX_PENDING_LIVELINESS_GETS }>(
            limits.max_pending_liveliness_gets(),
        ),
        decl_watches: each::<{ caps::MAX_DECL_WATCHES }>(limits.max_decl_watches()),
        transport_events_listeners: each::<{ caps::MAX_TRANSPORT_EVENTS_LISTENERS }>(
            limits.max_transport_events_listeners(),
        ),
        advanced_publishers: each::<{ caps::MAX_ADVANCED_PUBLISHERS }>(
            limits.max_advanced_publishers(),
        ),
        advanced_subscribers: each::<{ caps::MAX_ADVANCED_SUBSCRIBERS }>(
            limits.max_advanced_subscribers(),
        ),
        link_events_listeners: each::<{ caps::MAX_LINK_EVENTS_LISTENERS }>(
            limits.max_link_events_listeners(),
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
        // At the bound of their limits, as the entities above.
        queriers: 0,
        keyexprs: 0,
        payload_blocks: [small, middle, largest],
        encodings,
        gets: 0,
        liveliness_gets: 0,
        decl_watches: 0,
        transport_events_listeners: 0,
        advanced_publishers: 0,
        advanced_subscribers: 0,
        link_events_listeners: 0,
    };
    resolve(&built, &bounds)
}

/// The pools of an open under `limits` that states `held`, laid out unchecked ([`Plan::laid`]):
/// `HELD_SESSIONS` sessions' entities ([`pooled_entities`]), the held values and `HELD_CONFIGS`
/// configs. The build's region is this plan of the limits the library opens a session under and
/// the build's held values ([`BUILT_PLAN`]), so a count that sizes nothing neither costs it a
/// reading nor refuses it. Refused only by counts past the address space, or by a limit of no
/// bound over an entity the build has a pool of.
const fn open_plan(limits: &SessionLimits, held: &Held) -> Result<Plan, Unplanned> {
    let entities = planned!(pooled_entities(limits, caps::HELD_SESSIONS));
    // Copied whole and then given the counts the open states, each in its own pool: a plan written
    // pool by pool spells out the count of every pool, the many an open leaves at none included.
    let mut plan = OPEN_FRAME;
    let mut rows: (&[HeldRow], &[usize]) = (&HELD_ROWS, &held.0);
    while let ([row, rows_rest @ ..], [count, counts_rest @ ..]) = rows {
        put(&mut plan.slots, row.pool, *count);
        rows = (rows_rest, counts_rest);
    }
    // The entities' pools, which the frame leaves at none: a pool the build lays of no entity is
    // none here too, and its count, known when the library is compiled, writes nothing.
    let listed = Plan::listed(&entities).slots;
    let mut pools: (&mut [usize], &[usize]) = (&mut plan.slots, &listed);
    while let ([slot, slots_rest @ ..], [count, counts_rest @ ..]) = pools {
        if *count != 0 {
            *slot = *count;
        }
        pools = (slots_rest, counts_rest);
    }
    Ok(plan)
}

/// The plan of an open before the counts it states: `HELD_SESSIONS` sessions' places and
/// `HELD_CONFIGS` configs, every other pool at none ([`open_plan`]).
const OPEN_FRAME: Plan = Plan::laid(&Counts {
    sessions: caps::HELD_SESSIONS,
    configs: caps::HELD_CONFIGS,
    ..Counts::NONE
});

/// The entities of `sessions` sessions under `limits` that lie in the process pools, every other
/// count none: each session's declared keys, and on the tokio engine every entity of a session,
/// as the cooperative engine holds the rest in each session's own arena. Each count is as many as
/// `limits` admit within the build's value of the limit, the bound itself where it holds one.
const fn pooled_entities(limits: &SessionLimits, sessions: usize) -> Result<Counts, Unplanned> {
    let entities = Counts {
        keyexprs: planned!(entity_count::<{ caps::MAX_DECLARED_KEYEXPRS }>(
            true,
            limits.max_declared_keyexprs(),
            sessions,
        )),
        ..Counts::NONE
    };
    #[cfg(feature = "engine-tokio")]
    let entities = Counts {
        queriers: planned!(entity_count::<{ caps::MAX_QUERIERS }>(
            cfg!(feature = "query"),
            limits.max_queriers(),
            sessions,
        )),
        gets: planned!(entity_count::<{ caps::MAX_PENDING_QUERIES }>(
            cfg!(feature = "query"),
            limits.max_pending_queries(),
            sessions,
        )),
        liveliness_gets: planned!(entity_count::<{ caps::MAX_PENDING_LIVELINESS_GETS }>(
            cfg!(feature = "liveliness-get"),
            limits.max_pending_liveliness_gets(),
            sessions,
        )),
        decl_watches: planned!(entity_count::<{ caps::MAX_DECL_WATCHES }>(
            cfg!(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            )),
            limits.max_decl_watches(),
            sessions,
        )),
        transport_events_listeners: planned!(entity_count::<
            { caps::MAX_TRANSPORT_EVENTS_LISTENERS },
        >(
            cfg!(feature = "connectivity"),
            limits.max_transport_events_listeners(),
            sessions,
        )),
        advanced_publishers: planned!(entity_count::<{ caps::MAX_ADVANCED_PUBLISHERS }>(
            cfg!(feature = "advanced"),
            limits.max_advanced_publishers(),
            sessions,
        )),
        advanced_subscribers: planned!(entity_count::<{ caps::MAX_ADVANCED_SUBSCRIBERS }>(
            cfg!(feature = "advanced"),
            limits.max_advanced_subscribers(),
            sessions,
        )),
        link_events_listeners: planned!(entity_count::<{ caps::MAX_LINK_EVENTS_LISTENERS }>(
            cfg!(feature = "connectivity"),
            limits.max_link_events_listeners(),
            sessions,
        )),
        ..entities
    };
    Ok(entities)
}

/// How many of an entity `sessions` sessions hold where the build has it (`has`): as many as
/// `value` admits within `CEILING`, the build's value of its limit, each ([`bounded`]).
const fn entity_count<const CEILING: usize>(
    has: bool,
    value: Quota,
    sessions: usize,
) -> Result<usize, Unplanned> {
    bounded(has, sessions, 0, each::<CEILING>(value))
}

/// How many of an entity one session holds: `value`, the limit the library opens a session under,
/// within `CEILING`, the build's value of it, which sizes the pool; `None` where the limit holds no
/// bound.
const fn each<const CEILING: usize>(value: Quota) -> Option<usize> {
    match value.lent_under(Quota::at_most(CEILING)) {
        Ok(each) => Some(each),
        Err(_) => None,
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
#[cfg(any(test, feature = "object-pool", feature = "engine-tokio"))]
fn heap_memory(bytes: usize) -> Option<(NonNull<u8>, Layout)> {
    let layout = region_layout(bytes)?;
    let base = crate::object::take(layout)?;
    Some((base, layout))
}

/// The memory of pools of `bytes` bytes from `memory`, in one block, and the origin that gives it
/// back; `None` when `memory` has none to give, or no layout admits the bytes or they are none.
#[cfg(not(feature = "engine-tokio"))]
fn arena_memory(memory: &'static dyn ArenaMemory, bytes: usize) -> Option<(NonNull<u8>, Origin)> {
    let layout = region_layout(bytes)?;
    let base = memory.reserve(layout)?;
    Some((base, Origin::Memory(memory, layout)))
}

/// The memory the library reserves the build's region from itself ([`Reserved::region`]): on the
/// cooperative engine the memory its sessions' arenas are reserved from, which on a host is the
/// system's fresh pages, never the program's `malloc`, so a program that let go of everything it
/// made has nothing left on its heap.
#[cfg(not(feature = "engine-tokio"))]
fn build_memory(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
    arena_memory(crate::session::PRESET_MEMORY, bytes)
}

/// The memory the library reserves the build's region from itself on the tokio engine: its heap,
/// as its sessions allocate.
#[cfg(feature = "engine-tokio")]
fn build_memory(bytes: usize) -> Option<(NonNull<u8>, Origin)> {
    heap_memory(bytes).map(|(base, layout)| (base, Origin::Heap(layout)))
}

/// The pools of `plan` from the heap in one allocation, or `None` when the heap has not the
/// memory.
#[cfg(test)]
fn reserve_from_heap(plan: &Plan) -> Option<Pools> {
    let (base, layout) = heap_memory(plan.bytes().ok()?)?;
    // SAFETY: the allocation is this layout's, aligned to the slot, as long as the plan and no
    // one else's.
    Some(unsafe { Pools::over(base, plan, Origin::Heap(layout)) })
}

/// The plan of the build's pools ([`open_plan`] of the limits the library opens a session under
/// and the build's held values), worked out when the library is compiled: the counts are the
/// build's constants and the limits it opens sessions under, so nothing of it is left to the first
/// object a program makes, which reserves the region of it ([`Reserved::region`]).
const BUILT_PLAN: Result<Plan, Unplanned> = match open_plan(&session_limits(), &Held::BUILD) {
    Ok(plan) => plan.checked(),
    Err(unplanned) => Err(unplanned),
};

/// The plan the region is reserved from when no program's door reserved one: the build's
/// ([`BUILT_PLAN`]), read where it lies rather than copied out.
#[cfg(not(test))]
fn first_plan() -> Option<&'static Plan> {
    const BUILT: &Result<Plan, Unplanned> = &BUILT_PLAN;
    BUILT.as_ref().ok()
}

/// The plan this crate's unit-test binary reserves its region from ([`test_counts`]).
#[cfg(test)]
fn first_plan() -> Option<&'static Plan> {
    extern crate std;
    static PLAN: std::sync::OnceLock<Option<Plan>> = std::sync::OnceLock::new();
    PLAN.get_or_init(|| Plan::of(&test_counts()?).ok()).as_ref()
}

/// The counts of this crate's unit-test binary: the build's once for each test the runner runs
/// at once. Each test is a program of its own, which may hold what the build's counts admit, but
/// the runner runs them on its threads in one process, which has one reservation: held to one
/// program's counts, the tests that each hold a config while their open reads it would, started
/// together, find the pool of configs empty, though none of them holds more than a program may.
#[cfg(test)]
fn test_counts() -> Option<Counts> {
    let objects = built_counts().ok()?;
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
            queriers,
            keyexprs,
            payload_blocks,
            encodings,
            gets,
            liveliness_gets,
            decl_watches,
            transport_events_listeners,
            advanced_publishers,
            advanced_subscribers,
            link_events_listeners,
        } = *self;
        let each = |count: usize| count.saturating_mul(programs);
        Self {
            sessions: each(sessions),
            samples: each(samples),
            replies: each(replies),
            queries: each(queries),
            configs: each(configs),
            hellos: each(hellos),
            queriers: each(queriers),
            keyexprs: each(keyexprs),
            payload_blocks: payload_blocks.map(each),
            encodings: each(encodings),
            gets: each(gets),
            liveliness_gets: each(liveliness_gets),
            decl_watches: each(decl_watches),
            transport_events_listeners: each(transport_events_listeners),
            advanced_publishers: each(advanced_publishers),
            advanced_subscribers: each(advanced_subscribers),
            link_events_listeners: each(link_events_listeners),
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
#[cfg(test)]
pub(crate) fn lies_in_pools(place: NonNull<u8>) -> bool {
    RESERVED.with(|reserved| {
        reserved
            .pools
            .as_ref()
            .is_some_and(|pools| pools.lies_in(place))
    })
}

/// Whether `place` lies in the pools of payload blocks reserved now.
#[cfg(test)]
pub(crate) fn lies_in_payloads(place: NonNull<u8>) -> bool {
    RESERVED.with(|reserved| {
        reserved
            .pools
            .as_ref()
            .is_some_and(|pools| pools.lies_in_payloads(place))
    })
}

/// Give `place` back to the pool of the region it lies in; `false` when it lies in none, and is
/// the heap's. One body out of line: every release, slot drop and payload block's return reaches
/// it, and in line each of them carried the region's lookup and the pool's free-list write.
#[inline(never)]
pub(crate) fn give_back(place: NonNull<u8>) -> bool {
    RESERVED.with(|reserved| {
        reserved
            .pools
            .as_mut()
            .is_some_and(|pools| pools.give_back(place))
    })
}

/// A payload block of at least `bytes` bytes, aligned to 16, and the bytes it has: one of the
/// smallest pool of payload blocks that holds them and has one free; `None`, counted, when none
/// has. Given back as any slot is ([`give_back`]). The blocks lie in the region, which a block
/// taken first reserves, as an object does ([`take`]).
pub(crate) fn take_block(bytes: usize) -> Option<(NonNull<u8>, usize)> {
    RESERVED.with(|reserved| reserved.region()?.take_payload(bytes))
}

/// The limits every session of this ABI opens under before its config states any: the snapshot
/// `z_open` starts from (`crate::session::opening_limits`).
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

/// Lay `plan` out over the memory at `base` and hold it as the reservation, with `sessions`
/// sessions open at once, unless one is held already: then the memory is not touched, and is let
/// go as `origin` says. On the tokio engine the sessions are the plan's slots of handles; on the
/// cooperative engine they hold its table of engines to that many rows
/// (`wz_capi_coop::RowClaim::hold_to`), which a heap with no room for them refuses, the memory
/// let go the same way.
///
/// # Safety
/// As [`Pools::lay`], for `base` and `origin`.
#[cfg(feature = "object-pool")]
unsafe fn install(
    base: NonNull<u8>,
    plan: &Plan,
    sessions: usize,
    origin: Origin,
) -> Result<(), Refused> {
    let refused = RESERVED.with(|reserved| {
        if reserved.pools.is_some() {
            return Some(Refused::Reserved);
        }
        #[cfg(not(feature = "engine-tokio"))]
        if let Err(rows) = wz_capi_coop::RowClaim::hold_to(sessions) {
            return Some(match rows {
                // A session is open or opening though no pools are reserved: the program states its
                // counts before its first object, so these come too late, as counts stated over
                // the build's pools do.
                wz_capi_coop::RowsRefused::Open => Refused::Reserved,
                wz_capi_coop::RowsRefused::NoMemory => Refused::NoMemory,
            });
        }
        #[cfg(feature = "engine-tokio")]
        let _ = sessions;
        // The program stated every count at once: this is the region, and every open is judged
        // against what it holds.
        reserved.lay(base, plan, origin);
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
    let (base, layout) = plan
        .bytes()
        .ok()
        .and_then(heap_memory)
        .ok_or(Refused::NoMemory)?;
    // SAFETY: the allocation is this layout's, aligned to the slot, as long as the plan and no
    // one else's.
    unsafe { install(base, plan, sessions, Origin::Heap(layout)) }
}

/// Reserve the pools of `plan` over the program's memory at `base`, for `sessions` sessions
/// open at once ([`install`]).
///
/// # Safety
/// `base` is aligned to `SLOT_ALIGN`, and the `plan.bytes()` bytes from it are the program's,
/// handed over for the pools alone until they are given up.
#[cfg(feature = "object-pool-region")]
pub(crate) unsafe fn place(base: NonNull<u8>, plan: &Plan, sessions: usize) -> Result<(), Refused> {
    install(base, plan, sessions, Origin::Program)
}

/// The pools of size class `class` together; with none reserved, the class's slot size alone.
#[cfg(feature = "object-pool")]
pub(crate) fn report(class: usize) -> ClassReport {
    RESERVED.with(|reserved| match &reserved.pools {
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

/// How many numbers the kinds and the pools of payload blocks take, the kinds' first: the numbers
/// `zext.h` names them by, which [`pool_of_kind`] spells out.
#[cfg(any(test, feature = "object-pool"))]
pub(crate) const KIND_NUMBERS: usize = KINDS + PAYLOAD_CLASSES;

#[cfg(any(test, feature = "object-pool"))]
const _: () = assert!(
    KINDS == 23 && PAYLOAD_CLASSES == 3,
    "the header numbers the pools of payload blocks 23, 24 and 25"
);

/// A pool as the index of the pools, where this build lays it out: `None` for [`POOLS`], the
/// index of a kind the build has none of, and for a kind whose objects lie elsewhere, which the
/// build's plans give no slot bytes (an entity of the cooperative engine lies in its session's
/// arena).
#[cfg(any(test, feature = "object-pool"))]
fn kept(pool: usize) -> Option<usize> {
    Plan::SIZES
        .get(pool)
        .is_some_and(|&bytes| bytes > 0)
        .then_some(pool)
}

/// The pool of the tokio engine's sessions, or none on the cooperative engine, whose sessions lie
/// in their own arenas.
#[cfg(any(test, feature = "object-pool"))]
const SESSION_POOL: usize = {
    #[cfg(feature = "engine-tokio")]
    let pool = Kind::Session as usize;
    #[cfg(not(feature = "engine-tokio"))]
    let pool = POOLS;
    pool
};

/// The pool of queriers, or none in a build without them.
#[cfg(any(test, feature = "object-pool"))]
const QUERIER_POOL: usize = {
    #[cfg(feature = "query")]
    let pool = Kind::Querier as usize;
    #[cfg(not(feature = "query"))]
    let pool = POOLS;
    pool
};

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

/// The pool of declaration watches, or none in a build without them.
#[cfg(any(test, feature = "object-pool"))]
const DECL_WATCH_POOL: usize = {
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    let pool = Kind::DeclWatch as usize;
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    let pool = POOLS;
    pool
};

/// The pools of transport and of link events listeners, or none in a build without them.
#[cfg(any(test, feature = "object-pool"))]
const EVENTS_LISTENER_POOLS: [usize; 2] = {
    #[cfg(feature = "connectivity")]
    let pools = [
        Kind::TransportEventsListener as usize,
        Kind::LinkEventsListener as usize,
    ];
    #[cfg(not(feature = "connectivity"))]
    let pools = [POOLS; 2];
    pools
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
/// (`crate::object_slot::Kind`) and after them the pools of payload blocks, small, middle and
/// largest: `Ok` with its index among the pools; [`KindNotReported::NoSuchKind`] for a number no
/// kind has; [`KindNotReported::NotKept`] for a kind this build keeps no pool of.
#[cfg(any(test, feature = "object-pool"))]
pub(crate) fn pool_of_kind(number: usize) -> Result<usize, KindNotReported> {
    let pool = match number {
        0 => SESSION_POOL,
        6 => Kind::Sample as usize,
        7 => REPLY_POOL,
        8 => QUERY_POOL,
        10 => Kind::Config as usize,
        11 => HELLO_POOL,
        12 => QUERIER_POOL,
        13 => Kind::Keyexpr as usize,
        14 => Kind::Encoding as usize,
        15 => GET_POOL,
        16 => LIVELINESS_GET_POOL,
        18 => DECL_WATCH_POOL,
        19 => EVENTS_LISTENER_POOLS[0],
        20 => ADVANCED_POOLS[0],
        21 => ADVANCED_POOLS[1],
        22 => EVENTS_LISTENER_POOLS[1],
        // The pools of payload blocks follow the kinds, by the class their counts are stated in.
        23 => payload_pool(0),
        24 => payload_pool(1),
        25 => payload_pool(2),
        _ => return Err(KindNotReported::NoSuchKind),
    };
    kept(pool).ok_or(KindNotReported::NotKept)
}

/// The pool of the kind `number` names ([`pool_of_kind`]) alone; with none reserved, the size of
/// its slots alone.
#[cfg(feature = "object-pool")]
pub(crate) fn kind_report(number: usize) -> Result<ClassReport, KindNotReported> {
    let pool = pool_of_kind(number)?;
    Ok(RESERVED.with(|reserved| match &reserved.pools {
        Some(pools) => pools.pool_report(pool),
        None => ClassReport {
            slot_bytes: Plan::SIZES.get(pool).copied().unwrap_or(0),
            ..Default::default()
        },
    }))
}

/// Give the pools up, and on the cooperative engine the count of sessions they were reserved with,
/// unless they hold an object or a session is open: `false` then, and both are kept. A session of
/// the cooperative engine holds a row of its engine's table and no slot of the pools, so its row is
/// asked (`wz_capi_coop::RowClaim::let_go_of_count`), as the tokio engine's handle's slot is.
#[cfg(feature = "object-pool")]
pub(crate) fn release() -> bool {
    let (released, kept) = RESERVED.with(|reserved| {
        let holds = reserved
            .pools
            .as_ref()
            .is_some_and(|pools| pools.held() > 0);
        #[cfg(not(feature = "engine-tokio"))]
        let holds =
            holds || (reserved.pools.is_some() && !wz_capi_coop::RowClaim::let_go_of_count());
        if holds {
            (None, true)
        } else {
            (reserved.pools.take(), false)
        }
    });
    // Freed after the lock, as nothing let go under it may take it again.
    drop(released);
    !kept
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// The test binary reserves the build's counts once for each test its runner runs at once,
    /// every count scaled and none left out, so the tests that each hold what a program may hold,
    /// a config while their open reads it among them, find room beside one another. Turned red by
    /// a first plan of the test binary that is the build's alone (on a runner of more than one
    /// thread), or a scaling that leaves a count as it was.
    #[test]
    fn the_test_binary_reserves_the_builds_counts_for_each_test_at_once() {
        let programs = crate::test_heap::uncounted(test_runner::threads);
        assert!(programs >= 1, "a runner runs one test at least");
        let built = BUILT_PLAN.expect("the build's counts make pools");
        for kind in [Kind::Config, Kind::Sample, Kind::Keyexpr, Kind::Encoding] {
            let first = first_plan().expect("the test binary's counts make pools");
            assert_eq!(
                first.slots[kind as usize],
                built.slots[kind as usize].saturating_mul(programs),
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
            queriers: 12,
            keyexprs: 13,
            payload_blocks: [14, 15, 16],
            encodings: 17,
            gets: 18,
            liveliness_gets: 19,
            decl_watches: 21,
            transport_events_listeners: 22,
            advanced_publishers: 23,
            advanced_subscribers: 24,
            link_events_listeners: 25,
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
                queriers: 36,
                keyexprs: 39,
                payload_blocks: [42, 45, 48],
                encodings: 51,
                gets: 54,
                liveliness_gets: 57,
                decl_watches: 63,
                transport_events_listeners: 66,
                advanced_publishers: 69,
                advanced_subscribers: 72,
                link_events_listeners: 75,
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
        assert_eq!(PAYLOAD_BLOCKS[PAYLOAD_CLASSES - 1], LARGEST_BLOCK);
        assert_eq!(larger(3, 5), 5);
        assert_eq!(larger(5, 3), 5);
    }

    /// The pools of payload blocks are laid smallest first whatever order their sizes are stated
    /// in, each size keeping its own count. Turned red by a sort that loses a pool or swaps a count
    /// away from its size.
    #[test]
    fn the_payload_pools_are_ordered_by_their_blocks() {
        let sorted = [(64, 1), (1040, 2), (4112, 3)];
        for stated in [
            [(64, 1), (1040, 2), (4112, 3)],
            [(64, 1), (4112, 3), (1040, 2)],
            [(1040, 2), (64, 1), (4112, 3)],
            [(1040, 2), (4112, 3), (64, 1)],
            [(4112, 3), (64, 1), (1040, 2)],
            [(4112, 3), (1040, 2), (64, 1)],
        ] {
            assert_eq!(ascending(stated), sorted, "{stated:?}");
        }
        let plan = plan_of(&[]).with_payloads(&[4, 5, 6]);
        let mut laid: alloc::vec::Vec<(usize, usize)> = plan.sizes[KINDS..]
            .iter()
            .copied()
            .zip(plan.slots[KINDS..].iter().copied())
            .collect();
        assert!(laid.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        laid.sort_unstable();
        let mut stated: alloc::vec::Vec<(usize, usize)> =
            PAYLOAD_BLOCKS.iter().copied().zip([4, 5, 6]).collect();
        stated.sort_unstable();
        assert_eq!(laid, stated);
        assert_eq!(plan.slots[..KINDS], [0; KINDS], "no kind's pool is touched");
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
            slots: [0; POOLS],
            sizes: [0; POOLS],
        };
        for &(kind, slots, size) in kinds {
            plan.slots[kind as usize] = slots;
            plan.sizes[kind as usize] = size;
        }
        plan
    }

    const BOUNDED: Bounds = Bounds {
        queriers: Some(6),
        keyexprs: Some(7),
        gets: Some(8),
        liveliness_gets: Some(9),
        decl_watches: Some(11),
        transport_events_listeners: Some(12),
        advanced_publishers: Some(10),
        advanced_subscribers: Some(11),
        link_events_listeners: Some(13),
    };

    const UNBOUNDED: Bounds = Bounds {
        queriers: None,
        keyexprs: None,
        gets: None,
        liveliness_gets: None,
        decl_watches: None,
        transport_events_listeners: None,
        advanced_publishers: None,
        advanced_subscribers: None,
        link_events_listeners: None,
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
            queriers: 0,
            keyexprs: 9,
            gets: 2,
            ..counts()
        };
        let objects = resolve(&stated, &BOUNDED).expect("every count is bounded");
        assert_eq!(objects.sessions, 2);
        assert_eq!(
            objects.keyexprs, 14,
            "nine held to the bound, seven, per session"
        );
        if cfg!(feature = "query") {
            assert_eq!(objects.queriers, 12, "the bound, six, per session");
        } else {
            assert_eq!(objects.queriers, 0, "a build that asks nothing holds none");
        }
        if cfg!(feature = "query") {
            assert_eq!(objects.gets, 4, "two under the bound, per session");
        } else {
            assert_eq!(objects.gets, 0, "a build that asks nothing holds none");
        }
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
            queriers: 1,
            keyexprs: 1,
            payload_blocks: [11, 13, 14],
            encodings: 12,
            gets: 1,
            liveliness_gets: 1,
            decl_watches: 1,
            transport_events_listeners: 1,
            advanced_publishers: 1,
            advanced_subscribers: 1,
            link_events_listeners: 1,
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
        assert_eq!(objects.payload_blocks, [11, 13, 14]);
        assert_eq!(objects.encodings, 12);
    }

    /// A bounded count left at zero whose limit holds no bound is refused; with no session no
    /// entity is asked for, so nothing is refused.
    #[test]
    fn a_count_left_at_zero_whose_limit_holds_no_bound_is_refused() {
        let stated = Counts {
            sessions: 1,
            ..counts()
        };
        assert_eq!(resolve(&stated, &UNBOUNDED), Err(Unplanned::Unbounded));
        let no_session = Counts {
            configs: 1,
            ..counts()
        };
        let objects = resolve(&no_session, &UNBOUNDED).expect("no entity is asked for");
        assert_eq!(objects.keyexprs, 0);
    }

    /// Counts past the address space are refused.
    #[test]
    fn counts_past_the_address_space_are_refused() {
        let stated = Counts {
            sessions: usize::MAX,
            keyexprs: 2,
            ..counts()
        };
        assert_eq!(resolve(&stated, &BOUNDED), Err(Unplanned::TooLarge));
        let plan = plan_of(&[(Kind::Config, usize::MAX, slot_bytes(CLASSES - 1))]);
        assert_eq!(plan.bytes(), Err(Unplanned::TooLarge));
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
            ..counts()
        };
        let plan = Plan::of(&objects).expect("three samples and two configs");
        let sample_size = slot_size::<crate::pubsub::KeptSample>();
        let config_size = slot_size::<crate::config::ConfigState>();
        assert_eq!(plan.slots[Kind::Sample as usize], 3);
        assert_eq!(plan.sizes[Kind::Sample as usize], sample_size);
        assert_eq!(plan.slots[Kind::Config as usize], 2);
        assert_eq!(plan.sizes[Kind::Config as usize], config_size);
        assert_eq!(plan.slots.iter().sum::<usize>(), 5);
        assert_eq!(plan.bytes(), Ok(3 * sample_size + 2 * config_size));
    }

    /// Two kinds whose objects share a size keep the counts stated for each: a full pool of one
    /// refuses its object while the other's has a free slot of the same size.
    #[test]
    fn a_kind_never_takes_a_slot_of_another_kind_of_the_same_size() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Sample, 1, 16), (Kind::Config, 1, 16)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, Origin::Program) };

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

    /// A place goes back to the pool it lies in, found by where the pools end: past a pool of no
    /// slots, to the next one. Turned red by a search that stops at the empty pool or the one
    /// before it.
    #[test]
    fn a_place_goes_back_to_the_pool_it_lies_in_past_an_empty_one() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Config, 2, 16), (Kind::Sample, 1, 64)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, Origin::Program) };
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
    /// counts it; a slot given back is the next one taken; a place outside is not the pools'.
    #[test]
    fn a_full_pool_refuses_and_a_slot_given_back_is_taken_again() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Config, 2, 16), (Kind::Sample, 3, 64)]);
        let bytes = plan.bytes().expect("small");
        assert_eq!(bytes, 2 * 16 + 3 * 64);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, Origin::Program) };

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
        let outside = NonNull::new(memory.0[bytes..].as_mut_ptr()).expect("an array");
        assert!(!pools.give_back(outside), "past the pools' memory");
        let mut elsewhere = 0u128;
        assert!(!pools.give_back(NonNull::from(&mut elsewhere).cast()));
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
        let pools = unsafe { Pools::over(base, &plan, Origin::Program) };
        let report = pools.report(count_of(48));
        assert_eq!(count_of(48), count_of(64), "one class holds both");
        assert_eq!(
            (report.slot_bytes, report.slots, report.bytes),
            (64, 3, 2 * 48 + 64)
        );
        assert_eq!(plan.slot_bytes(), Ok(report.bytes));
    }

    /// A class past the last the pools count reports no slot and nothing held, its slot size
    /// alone.
    #[test]
    fn a_class_past_the_counted_ones_reports_nothing_held() {
        let mut memory = Memory([0; 512]);
        let plan = plan_of(&[(Kind::Sample, 2, 48)]);
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, Origin::Program) };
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

    /// Laying the pools writes nothing into their slots; a pool hands out its untouched slots lowest
    /// first, a slot given back before any untouched one, and refuses, counted, once all are held.
    #[test]
    fn a_pool_hands_out_untouched_slots_in_order_and_lays_none() {
        let mut memory = Memory([0xA5; 512]);
        let plan = plan_of(&[(Kind::Config, 3, 16)]);
        let bytes = plan.bytes().expect("small");
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        let mut pools = unsafe { Pools::over(base, &plan, Origin::Program) };
        // SAFETY: the pools' memory, read through the pointer they were laid over.
        let laid = unsafe { core::slice::from_raw_parts(base.as_ptr(), bytes) };
        assert!(
            laid.iter().all(|&byte| byte == 0xA5),
            "laying the pools writes into no slot"
        );
        let slot = |index: usize| {
            // SAFETY: the slots lie within the memory.
            NonNull::new(unsafe { base.as_ptr().add(index * 16) }).expect("in the array")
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
        // SAFETY: the allocation is this layout's, as long as the plan; the pools free it.
        let mut pools = unsafe { Pools::over(base, &plan, Origin::Heap(layout)) };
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
    }

    /// What each kind's slots hold and what they leave unused, printed for reading: each kind's
    /// object size, its slot as the size classes give it, the slots the build's plan lays and the
    /// bytes left in them; and what a slot of the object's own size, rounded to a slot's alignment,
    /// would leave. Run with `cargo test -p wz-capi-pico --lib slot_bytes_each_kind_leaves --
    /// --ignored --nocapture`, under the environment of the build to read.
    #[test]
    #[ignore = "a measurement printed for reading, not a check"]
    fn the_slot_bytes_each_kind_leaves() {
        let plan = BUILT_PLAN.expect("the build's counts make pools");
        let (mut laid, mut left, mut left_exact) = (0usize, 0usize, 0usize);
        let mut row = |name: &str, kind: Kind, size: usize| {
            let count = plan.slots[kind as usize];
            let slot = plan.sizes[kind as usize];
            let exact = size.next_multiple_of(SLOT_ALIGN);
            let unused = slot.saturating_sub(size).saturating_mul(count);
            let unused_exact = exact.saturating_sub(size).saturating_mul(count);
            laid += slot.saturating_mul(count);
            left += unused;
            left_exact += unused_exact;
            std::println!(
                "slot-row: {name:<22} size_of={size:>6} slot_bytes={slot:>6} exact={exact:>6} \
                 count={count:>4} unused={unused:>7} unused_exact={unused_exact:>7}"
            );
        };
        #[cfg(feature = "engine-tokio")]
        row(
            "session",
            Kind::Session,
            core::mem::size_of::<crate::session::SessionPlace>(),
        );
        row(
            "sample",
            Kind::Sample,
            core::mem::size_of::<crate::pubsub::KeptSample>(),
        );
        #[cfg(feature = "query")]
        row(
            "reply",
            Kind::Reply,
            core::mem::size_of::<crate::get::ReplyMarshal>(),
        );
        #[cfg(feature = "queryable")]
        row(
            "query",
            Kind::Query,
            core::mem::size_of::<crate::query::QueryMarshal>(),
        );
        row(
            "config",
            Kind::Config,
            core::mem::size_of::<crate::config::ConfigState>(),
        );
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        row(
            "hello",
            Kind::Hello,
            core::mem::size_of::<crate::scout::KeptHello>(),
        );
        #[cfg(feature = "query")]
        row(
            "querier",
            Kind::Querier,
            core::mem::size_of::<crate::object_slot::Answering<crate::querier::QuerierState>>(),
        );
        row(
            "keyexpr",
            Kind::Keyexpr,
            core::mem::size_of::<crate::keyexpr::DeclaredKeyexpr>(),
        );
        row(
            "encoding",
            Kind::Encoding,
            core::mem::size_of::<crate::encoding::HeldEncoding>(),
        );
        #[cfg(all(feature = "engine-tokio", feature = "query"))]
        row(
            "get",
            Kind::Get,
            core::mem::size_of::<crate::get_row::GetRecord>(),
        );
        #[cfg(all(feature = "engine-tokio", feature = "liveliness-get"))]
        row(
            "liveliness_get",
            Kind::LivelinessGet,
            core::mem::size_of::<crate::get_row::GetRecord>(),
        );
        #[cfg(all(
            feature = "engine-tokio",
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            )
        ))]
        row(
            "decl_watch",
            Kind::DeclWatch,
            core::mem::size_of::<crate::decl_watch::WatchPlace>(),
        );
        #[cfg(all(feature = "engine-tokio", feature = "connectivity"))]
        row(
            "transport_events_listener",
            Kind::TransportEventsListener,
            core::mem::size_of::<crate::connectivity::ListenerPlace>(),
        );
        #[cfg(all(feature = "engine-tokio", feature = "advanced"))]
        row(
            "advanced_publisher",
            Kind::AdvancedPublisher,
            core::mem::size_of::<crate::advanced::AdvPubPlace>(),
        );
        #[cfg(all(feature = "engine-tokio", feature = "advanced"))]
        row(
            "advanced_subscriber",
            Kind::AdvancedSubscriber,
            core::mem::size_of::<crate::advanced::AdvSubPlace>(),
        );
        #[cfg(all(feature = "engine-tokio", feature = "connectivity"))]
        row(
            "link_events_listener",
            Kind::LinkEventsListener,
            core::mem::size_of::<crate::connectivity::ListenerPlace>(),
        );
        // What a config is made of, the largest object: its entries' rows and text, and the
        // statements of wz's own doors beside them.
        let config = crate::config::ConfigState::default();
        std::println!(
            "config-part: whole={} entries={} policies={} config_entries={} config_text_bytes={}",
            core::mem::size_of_val(&config),
            core::mem::size_of_val(&config.entries),
            core::mem::size_of_val(&config.policies),
            caps::CONFIG_ENTRIES,
            caps::CONFIG_TEXT_BYTES,
        );
        let payloads: usize = plan.slots[KINDS..]
            .iter()
            .zip(plan.sizes[KINDS..].iter())
            .map(|(slots, size)| slots * size)
            .sum();
        std::println!(
            "slot-total: slots={laid} unused={left} unused_exact={left_exact} payloads={payloads} \
             reserved={:?}",
            plan.bytes()
        );
    }

    /// The region is laid where the reservation holds it as a reservation of the same plan laid
    /// aside lays it, every pool of the plan in it, and once: the next asking finds the same
    /// region. Turned red by a region laid again for each asking, one that leaves a pool of the
    /// plan unlaid, or one of a plan other than the first object's.
    #[test]
    fn the_region_is_laid_where_it_is_held_whole_and_once() {
        let plan = first_plan().expect("the test binary's counts make pools");
        let mut aside = Pools::unlaid(NonNull::dangling(), Origin::Program);
        // SAFETY: laid out for its table alone; nothing is taken from it.
        unsafe { aside.lay(plan) };
        let mut reserved = Reserved::NONE;
        let pools = reserved.region().expect("the test's heap has the memory");
        let base = pools.base;
        assert_eq!(pools.bytes, aside.bytes);
        assert_eq!(pools.ends, aside.ends);
        let laid = pools.pools.iter().zip(aside.pools.iter()).zip(plan.slots);
        for ((laid, kept), slots) in laid {
            assert_eq!(
                (laid.start, laid.slots, laid.size, laid.fresh, laid.free),
                (kept.start, kept.slots, kept.size, kept.fresh, kept.free)
            );
            assert_eq!(
                laid.slots, slots,
                "every pool of the plan lies in the region"
            );
        }
        assert_eq!(pools.held(), 0);
        assert_eq!(reserved.region().map(|pools| pools.base), Some(base));
    }

    /// The build's default pools hold what a pico program holds when the largest channel zenoh-pico's
    /// examples and API tests open for a kind is full: its sixteen elements
    /// (`vendor/zenoh-pico/examples/unix/c11/z_querier.c` @
    /// `z_fifo_channel_reply_new(&closure, &handler, 16);`), the one handed to it while it is full
    /// and the one the program took. A build that states its own count is held to its own measure.
    #[test]
    fn the_default_pools_hold_a_full_channel_of_sixteen_and_two_more() {
        const HELD_BY_A_FULL_CHANNEL: usize = 16 + 1 + 1;
        let plan = BUILT_PLAN.expect("the build's counts make pools");
        let mut pools = reserve_from_heap(&plan).expect("the test's heap has the memory");
        let mut check = |kind: Kind, stated: Option<&str>| {
            if stated.is_some() {
                return;
            }
            let size = plan.sizes[kind as usize];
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
            built_counts().and_then(|objects| Plan::of(&objects))
        );
        assert!(BUILT_PLAN.is_ok(), "the build's counts make pools");
    }

    /// A slot's bytes are its pool's whatever the counts, so a plan takes them whole from the
    /// build's: the plan of no object, of the build's counts and of one sample and one key each
    /// lists the same sizes, and laying it is listing it. Turned red by a pool whose slot's bytes
    /// hang on its count, or a laid plan whose sizes are not the listing's.
    #[test]
    fn a_plans_slot_sizes_are_the_builds_whatever_its_counts() {
        let built = built_counts().expect("the build's counts make pools");
        let ones = Counts {
            samples: 1,
            keyexprs: 1,
            ..Counts::NONE
        };
        for objects in [Counts::NONE, built, ones] {
            let listed = Plan::listed(&objects);
            assert_eq!(listed.sizes, Plan::SIZES, "{objects:?}");
            assert_eq!(Plan::laid(&objects), listed, "{objects:?}");
        }
    }

    /// The plan an open lays is the one every entity's count makes: reading only the limits of
    /// the pools the build lays changes what an open reads, not what it lays. Under the limits a
    /// session opens with and the build's, each held value at the build's, none or one, and an
    /// entity limit lowered, wherever the full counts make pools. Turned red by a pool
    /// `open_plan` sizes from a count other than its own, or one it leaves out.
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
            for held in [Held::BUILD, Held([0; HELD]), Held([1; HELD])] {
                let Ok(objects) = counts_of(limits, &held) else {
                    continue;
                };
                assert_eq!(
                    open_plan(limits, &held),
                    Ok(Plan::laid(&objects)),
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
                caps::HELD_SAMPLES,
                caps::HELD_REPLIES,
                caps::HELD_QUERIES,
                caps::HELD_CONFIGS
            )
        );
        let scouts = cfg!(any(feature = "scout", feature = "scout-mcu"));
        assert_eq!(objects.hellos, if scouts { caps::HELD_HELLOS } else { 0 });
        assert_eq!(
            objects.payload_blocks,
            [
                caps::HELD_SMALL_PAYLOAD_BLOCKS,
                caps::HELD_MEDIUM_PAYLOAD_BLOCKS,
                caps::HELD_LARGE_PAYLOAD_BLOCKS
            ]
        );
        assert_eq!(objects.encodings, caps::HELD_ENCODINGS);
    }

    /// Each pool of the build's plan takes as many objects as its count and refuses, counted, the
    /// one past it; every slot given back, the pools hold nothing.
    #[test]
    fn each_pool_of_the_build_takes_its_count_and_refuses_one_more() {
        let plan = Plan::of(&built_counts().expect("the build's counts"))
            .expect("the build's counts make pools");
        let mut pools = reserve_from_heap(&plan).expect("the test's heap has the memory");
        let mut check = |kind: Kind| {
            let count = plan.slots[kind as usize];
            let size = plan.sizes[kind as usize];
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
        #[cfg(feature = "engine-tokio")]
        check(Kind::Session);
        check(Kind::Sample);
        #[cfg(feature = "query")]
        check(Kind::Reply);
        #[cfg(feature = "queryable")]
        check(Kind::Query);
        check(Kind::Config);
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        check(Kind::Hello);
        #[cfg(all(feature = "engine-tokio", feature = "query"))]
        check(Kind::Querier);
        check(Kind::Keyexpr);
        check(Kind::Encoding);
        #[cfg(all(feature = "engine-tokio", feature = "query"))]
        check(Kind::Get);
        #[cfg(all(feature = "engine-tokio", feature = "liveliness-get"))]
        check(Kind::LivelinessGet);
        #[cfg(all(
            feature = "engine-tokio",
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            )
        ))]
        check(Kind::DeclWatch);
        #[cfg(all(feature = "engine-tokio", feature = "connectivity"))]
        check(Kind::TransportEventsListener);
        #[cfg(all(feature = "engine-tokio", feature = "advanced"))]
        check(Kind::AdvancedPublisher);
        #[cfg(all(feature = "engine-tokio", feature = "advanced"))]
        check(Kind::AdvancedSubscriber);
        #[cfg(all(feature = "engine-tokio", feature = "connectivity"))]
        check(Kind::LinkEventsListener);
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
            bounds.queriers,
            bound_within(limits.max_queriers(), caps::MAX_QUERIERS)
        );
        assert_eq!(
            bounds.keyexprs,
            bound_within(limits.max_declared_keyexprs(), caps::MAX_DECLARED_KEYEXPRS)
        );
        assert_eq!(
            bounds.gets,
            bound_within(limits.max_pending_queries(), caps::MAX_PENDING_QUERIES)
        );
        assert_eq!(
            bounds.liveliness_gets,
            bound_within(
                limits.max_pending_liveliness_gets(),
                caps::MAX_PENDING_LIVELINESS_GETS
            )
        );
        assert_eq!(
            bounds.decl_watches,
            bound_within(limits.max_decl_watches(), caps::MAX_DECL_WATCHES)
        );
        assert_eq!(
            bounds.transport_events_listeners,
            bound_within(
                limits.max_transport_events_listeners(),
                caps::MAX_TRANSPORT_EVENTS_LISTENERS
            )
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
        assert_eq!(
            bounds.link_events_listeners,
            bound_within(
                limits.max_link_events_listeners(),
                caps::MAX_LINK_EVENTS_LISTENERS
            )
        );
    }

    /// Pools over `memory` with `kinds` and payload pools of `payloads`, each a block's bytes and
    /// its count, laid in the order given.
    fn payload_pools(
        memory: &mut Memory,
        kinds: &[(Kind, usize, usize)],
        payloads: [(usize, usize); PAYLOAD_CLASSES],
    ) -> Pools {
        let mut plan = plan_of(kinds);
        for (at, (size, slots)) in payloads.into_iter().enumerate() {
            plan.sizes[KINDS + at] = size;
            plan.slots[KINDS + at] = slots;
        }
        assert!(plan.bytes().expect("small") <= memory.0.len());
        let base = NonNull::new(memory.0.as_mut_ptr()).expect("an array");
        // SAFETY: the memory is aligned, long enough and used by nothing else.
        unsafe { Pools::over(base, &plan, Origin::Program) }
    }

    /// A payload takes a block of the smallest pool whose blocks hold it, and of a larger one only
    /// when that pool has none free; a block lies after every kind's slots and goes back to its
    /// own pool by its address. Turned red by a payload that takes a larger block while a smaller
    /// one that holds it is free, or by a block given back to another pool.
    #[test]
    fn a_payload_takes_the_smallest_free_block_that_holds_it() {
        let mut memory = Memory([0; 512]);
        let mut pools = payload_pools(
            &mut memory,
            &[(Kind::Sample, 2, 32)],
            [(32, 2), (64, 1), (128, 1)],
        );
        let (small, bytes) = pools.take_payload(20).expect("a small block");
        assert_eq!(bytes, 32);
        assert!(pools.lies_in_payloads(small));
        assert!(
            small.as_ptr() as usize - pools.base.as_ptr() as usize >= 2 * 32,
            "after the kinds' slots"
        );
        let (_, bytes) = pools.take_payload(32).expect("the second small block");
        assert_eq!(bytes, 32);
        let (middle, bytes) = pools
            .take_payload(1)
            .expect("a larger block once the small ones are held");
        assert_eq!(bytes, 64);
        let (_, bytes) = pools
            .take_payload(33)
            .expect("the largest holds what the middle would");
        assert_eq!(bytes, 128);
        assert!(pools.give_back(middle), "the block goes back to its pool");
        let (again, bytes) = pools.take_payload(64).expect("the middle block again");
        assert_eq!((again, bytes), (middle, 64));
        assert!(pools.give_back(small));
        let (first, bytes) = pools.take_payload(1).expect("the small block given back");
        assert_eq!((first, bytes), (small, 32));
        assert_eq!(pools.held(), 4);
    }

    /// A payload no free block of a pool that holds it takes is refused, and the refusal is
    /// counted in the class of the smallest pool that holds it; one larger than every block is
    /// refused and counted in its own class. Turned red by a refusal left uncounted, counted in
    /// another class, or by a payload that takes a block too small for it.
    #[test]
    fn a_payload_no_free_block_holds_is_refused_and_counted() {
        let mut memory = Memory([0; 512]);
        let mut pools = payload_pools(&mut memory, &[], [(32, 1), (64, 1), (128, 0)]);
        let (small, _) = pools.take_payload(32).expect("the small block");
        let (middle, _) = pools.take_payload(32).expect("the middle block");
        assert_eq!(
            pools.take_payload(16),
            None,
            "every block that holds it is held"
        );
        let small_class = class_of(32, 1).expect("a class");
        assert_eq!(pools.report(small_class).refused, 1);
        assert_eq!(
            pools.take_payload(100),
            None,
            "the largest pool has no block"
        );
        let largest_class = class_of(128, 1).expect("a class");
        assert_eq!(pools.report(largest_class).refused, 1);
        assert_eq!(pools.take_payload(129), None, "no pool's blocks hold it");
        let own_class = class_of(129, 1).expect("a class");
        assert_eq!(pools.report(own_class).refused, 1);
        let middle_class = class_of(64, 1).expect("a class");
        assert_eq!(pools.report(middle_class).in_use, 1);
        assert!(pools.give_back(small) && pools.give_back(middle));
        assert_eq!(pools.held(), 0);
        assert_eq!(pools.report(small_class).high_water, 1);
    }

    /// A payload pool is reported in the class of its blocks, with the kinds' pools of that class.
    /// Turned red by a report that leaves the payload pools out.
    #[test]
    fn a_payload_pool_is_reported_in_the_class_of_its_blocks() {
        let mut memory = Memory([0; 512]);
        let pools = payload_pools(
            &mut memory,
            &[(Kind::Sample, 1, 64)],
            [(32, 2), (64, 3), (128, 1)],
        );
        let report = pools.report(class_of(64, 1).expect("a class"));
        assert_eq!((report.slots, report.bytes), (1 + 3, 64 + 3 * 64));
        let report = pools.report(class_of(128, 1).expect("a class"));
        assert_eq!((report.slots, report.bytes), (1, 128));
    }

    /// The payload pools lie after the kinds' slots, and a plan's bytes are every pool's slots;
    /// payload blocks alone are a plan. Turned red by a plan that leaves the payload pools out
    /// of its bytes, or refuses a plan of payload blocks alone.
    #[test]
    fn the_payload_pools_lie_after_the_slots() {
        let plan = plan_of(&[(Kind::Sample, 2, 64)]).with_payloads(&[1, 0, 0]);
        assert_eq!(
            plan.bytes(),
            Ok(2 * 64 + PAYLOAD_BLOCKS[0]),
            "the kinds' slots and one small block"
        );
        assert_eq!(Plan::of(&Counts::default()), Err(Unplanned::Empty));
        let payloads_only = Counts {
            payload_blocks: [0, 1, 0],
            ..Counts::default()
        };
        assert!(
            Plan::of(&payloads_only).is_ok(),
            "payload blocks alone are a plan"
        );
        let too_many = Counts {
            payload_blocks: [0, 0, usize::MAX],
            ..Counts::default()
        };
        assert_eq!(Plan::of(&too_many), Err(Unplanned::TooLarge));
    }

    /// Once the region is reserved nothing more is: with every allocation refused, the region is
    /// found again where it was, an open of the build's held values is admitted, and a config, a
    /// sample and a payload block are taken from the one region and given back. Turned red by a
    /// pool left to be reserved at its first take, or an open that reserves.
    #[test]
    fn the_region_is_reserved_once() {
        let mut reserved = Reserved::NONE;
        let base = reserved
            .region()
            .expect("the test's heap has the memory")
            .base;
        crate::test_heap::refused(|| {
            assert_eq!(reserved.admit_open(&Held::BUILD), Ok(()));
            let pools = reserved.region().expect("the region is held");
            assert_eq!(pools.base, base, "and not reserved again");
            for kind in [Kind::Config, Kind::Sample] {
                let pool = pools.pools[kind as usize];
                if pool.slots > 0 {
                    let slot = pools.take(kind, pool.size).expect("a slot of the region");
                    assert!(pools.lies_in(slot));
                    assert!(pools.give_back(slot));
                }
            }
            if pools.pools.iter().skip(KINDS).any(|pool| pool.slots > 0) {
                let (block, _) = pools.take_payload(1).expect("a block of the region");
                assert!(pools.lies_in(block));
                assert!(pools.give_back(block));
            }
        });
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
        let mut reserved = Reserved::NONE;
        let (base, slots, class) = {
            let pools = reserved.region().expect("the test's heap has the memory");
            let pool = pools.pools[Kind::Sample as usize];
            (pools.base, pool.slots, count_of(pool.size))
        };
        let refused = |reserved: &Reserved| {
            reserved
                .pools
                .as_ref()
                .map(|pools| pools.counts[class].refused)
        };
        let mut as_many = Held::BUILD;
        as_many.0[0] = slots;
        assert_eq!(reserved.admit_open(&as_many), Ok(()));
        assert_eq!(
            refused(&reserved),
            Some(0),
            "an admitted open counts nothing"
        );
        let mut past = Held::BUILD;
        past.0[0] = slots + 1;
        assert_eq!(reserved.admit_open(&past), Err(OpenRefusal::PastCounts));
        assert_eq!(OpenRefusal::PastCounts.code(), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(
            refused(&reserved),
            Some(1),
            "counted in the class of its pool"
        );
        let pools = reserved.pools.as_ref().expect("the region stays");
        assert_eq!(
            (pools.base, pools.held()),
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
        let mut reserved = Reserved::NONE;
        assert_eq!(
            Reserved::admitted(reserved.region_from(|_| None), &Held::BUILD),
            Err(OpenRefusal::NoMemory)
        );
        assert_eq!(OpenRefusal::NoMemory.code(), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(reserved.pools.is_none(), "nothing is held");
        assert_eq!(reserved.admit_open(&Held::BUILD), Ok(()));
        assert!(reserved.pools.is_some(), "the open reserved the region");
    }

    /// An open whose config states fewer of a held value than the region holds is admitted and
    /// sizes nothing: the region keeps its count, and a take past the open's statement is made.
    /// Turned red by an open that cuts the pools to its own statement.
    #[test]
    fn an_open_that_states_fewer_leaves_the_region_as_it_is() {
        let mut reserved = Reserved::NONE;
        let mut none = Held::BUILD;
        none.0[0] = 0;
        assert_eq!(reserved.admit_open(&none), Ok(()));
        let pools = reserved
            .pools
            .as_mut()
            .expect("the open reserved the region");
        let pool = pools.pools[Kind::Sample as usize];
        if pool.slots == 0 {
            return;
        }
        let slot = pools
            .take(Kind::Sample, pool.size)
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
                wz_session_core::limits::CAPACITY_LIMITS.contains(&id),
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
        for (row, count) in HELD_ROWS.iter().zip(Held::BUILD.0) {
            assert_eq!(count, row.build, "{}", row.id);
        }
        let of = |objects: &Counts, id: &str| match id {
            "HELD_SAMPLES" => objects.samples,
            "HELD_REPLIES" => objects.replies,
            "HELD_QUERIES" => objects.queries,
            "HELD_ENCODINGS" => objects.encodings,
            "HELD_HELLOS" => objects.hellos,
            "HELD_SMALL_PAYLOAD_BLOCKS" => objects.payload_blocks[0],
            "HELD_MEDIUM_PAYLOAD_BLOCKS" => objects.payload_blocks[1],
            "HELD_LARGE_PAYLOAD_BLOCKS" => objects.payload_blocks[2],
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
    /// names none: one of it stated makes one slot there and nowhere else. Turned red by a row
    /// that names another kind's pool, or a payload class out of the order the blocks are laid in.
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
                .filter(|pool| plan.slots[*pool] != none.slots[*pool])
                .collect();
            if row.pool >= POOLS {
                assert!(changed.is_empty(), "{}: {changed:?}", row.id);
            } else {
                assert_eq!(changed, [row.pool], "{}", row.id);
                assert_eq!(plan.slots[row.pool], 1, "{}", row.id);
                assert!(plan.sizes[row.pool] > 0, "{}", row.id);
            }
        }
    }

    /// No memory is asked for pools of no byte, nor for more bytes than a layout admits, and what
    /// is asked is aligned to a slot. Turned red by an allocation of zero bytes.
    #[test]
    fn no_memory_is_asked_for_no_byte_or_past_a_layout() {
        assert!(heap_memory(0).is_none());
        assert!(heap_memory(usize::MAX).is_none());
        #[cfg(not(feature = "engine-tokio"))]
        {
            let memory = &wz_capi_coop::arena::AllocatorMemory;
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
        let mut pools = Pools::unlaid(NonNull::dangling(), Origin::Program);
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
    #[cfg(all(not(feature = "engine-tokio"), feature = "os-host", any(unix, windows)))]
    #[test]
    fn the_builds_region_on_a_host_takes_nothing_from_the_heap() {
        let plan = first_plan().expect("the test binary's counts make pools");
        let mut reserved = Reserved::NONE;
        let origin = crate::test_heap::refused(|| reserved.region().map(|pools| pools.origin));
        let Some(Origin::Memory(memory, layout)) = origin else {
            panic!("the region is reserved from the arena's memory, not the heap");
        };
        assert!(memory.reserves_zeroed(), "the system's fresh pages");
        assert_eq!(Ok(layout.size()), plan.bytes());
    }

    /// A region reserved from a memory is given back to it, whole and once, when its pools are let
    /// go, as `release` and a refused `install` let them go. Turned red by an origin that gives
    /// nothing back, or gives back another size than it reserved.
    #[cfg(not(feature = "engine-tokio"))]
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
        let mut reserved = Reserved::NONE;
        let bytes = reserved
            .region_from(|bytes| arena_memory(&COUNTED, bytes))
            .expect("the test's heap has the memory")
            .bytes;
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
        let mut pools = unsafe { Pools::over(base, &plan, Origin::Program) };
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
        let mut pools = Pools::unlaid(NonNull::dangling(), Origin::Program);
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

    /// A payload no free block takes is a refusal of the smallest pool whose blocks hold it, and
    /// one no pool's blocks hold is a refusal of none. Turned red by a refusal counted in the pool
    /// the search ended at, or in a pool whose blocks are too small.
    #[test]
    fn a_payload_refused_is_counted_in_the_smallest_pool_that_holds_it() {
        let mut memory = Memory([0; 512]);
        let mut pools = payload_pools(&mut memory, &[], [(32, 1), (64, 1), (128, 0)]);
        let (small, _) = pools.take_payload(32).expect("the small block");
        let (middle, _) = pools.take_payload(32).expect("the middle block");
        assert_eq!(pools.pool_report(KINDS).in_use, 1);
        assert_eq!(pools.pool_report(KINDS + 1).in_use, 1);
        assert_eq!(pools.take_payload(16), None);
        assert_eq!(pools.pool_report(KINDS).refused, 1);
        assert_eq!(pools.pool_report(KINDS + 1).refused, 0);
        assert_eq!(pools.take_payload(100), None);
        assert_eq!(pools.pool_report(KINDS + 2).refused, 1);
        assert_eq!(pools.take_payload(129), None, "no pool's blocks hold it");
        let refused: usize = (0..POOLS).map(|pool| pools.pool_report(pool).refused).sum();
        assert_eq!(refused, 2, "the third refusal is no pool's");
        assert!(pools.give_back(small) && pools.give_back(middle));
        assert_eq!(pools.pool_report(KINDS).in_use, 0);
        assert_eq!(pools.pool_report(KINDS + 1).in_use, 0);
    }

    /// The door's numbers name the kinds' own pools and, after them, the pools of payload blocks
    /// by the class their counts are stated in; a gap and a number past the last name none. Turned
    /// red by a number moved off its kind, or a gap read as a kind.
    #[test]
    fn the_doors_numbers_name_each_kinds_own_pool() {
        assert_eq!(pool_of_kind(6), Ok(Kind::Sample as usize));
        assert_eq!(pool_of_kind(10), Ok(Kind::Config as usize));
        assert_eq!(pool_of_kind(13), Ok(Kind::Keyexpr as usize));
        assert_eq!(pool_of_kind(14), Ok(Kind::Encoding as usize));
        for class in 0..PAYLOAD_CLASSES {
            assert_eq!(pool_of_kind(KINDS + class), Ok(payload_pool(class)));
        }
        for gap in [1, 2, 3, 4, 5, 9, 17, KIND_NUMBERS, usize::MAX] {
            assert_eq!(pool_of_kind(gap), Err(KindNotReported::NoSuchKind), "{gap}");
        }
        #[cfg(not(feature = "engine-tokio"))]
        assert_eq!(pool_of_kind(0), Err(KindNotReported::NotKept));
        #[cfg(feature = "engine-tokio")]
        assert_eq!(pool_of_kind(0), Ok(Kind::Session as usize));
        // A querier lies in a pool on the tokio engine only; on the cooperative engine it lies in
        // its session's arena, and a build without queries has none.
        #[cfg(all(feature = "engine-tokio", feature = "query"))]
        assert_eq!(pool_of_kind(12), Ok(Kind::Querier as usize));
        #[cfg(not(all(feature = "engine-tokio", feature = "query")))]
        assert_eq!(pool_of_kind(12), Err(KindNotReported::NotKept));
        #[cfg(feature = "query")]
        assert_eq!(pool_of_kind(7), Ok(Kind::Reply as usize));
    }
}
