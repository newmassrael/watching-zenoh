// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_object_pool_*`: the doors through which a program reserves the process pools itself, and
//! reads what they hold (`crate::process_pool`, where the pools and their counts are described).
//!
//! Doors wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `object-pool` capability implies `unstable-api`. The pools
//! themselves are not the doors': a library without the tokio engine has them whether or not it has
//! the doors, reserved by its first object from the build's limits, so a build without the unstable
//! surface makes no allocation for its objects either.
//!
//! # Reserving
//!
//! A program that states its own counts reserves the pools before its first object: from the heap
//! in one allocation (`zext_object_pool_reserve`) or, with the `object-pool-region` capability,
//! over memory it hands over (`zext_object_pool_place`), whose size `zext_object_pool_storage_size`
//! answers. The block holds the library's context at its head, the pools after it, so a program
//! that hands its memory over holds every byte the library keeps for the process outside a
//! session. A reservation is all or nothing: a refused one leaves no pool and touches no memory.
//! The counts are read as the pools' module says: the entity counts per session, bounded by the
//! limits a session opens under; every other count as stated, zero being none, so a program that
//! reserves its own pools states the configs it makes, the hellos it keeps and the bytes its
//! payloads carry as well.
//!
//! The counts carry their own size (`struct_size`), because a count is added at the end of the
//! struct as the library learns to pool another object: a program compiled before it hands a
//! shorter struct, whose bytes past its size are not the library's to read. A count past
//! `struct_size` is read as zero, which for an entity is its limit's bound, as it was before the
//! count was added.
//!
//! # Reading
//!
//! The pools are reported by size class (`zext_object_pool_get_class`), the kinds' pools whose
//! slots a class holds together: the class's largest slot, their slots and the bytes those take (a
//! slot is its object's own size, so the slots of one class differ), those in use, the most in use
//! at once and the objects refused for want of a free slot, an open whose config states more of a
//! held value than its pool holds among them. A pool whose slots are larger than the largest class
//! is reported by none.
//!
//! # The payload arena
//!
//! The bytes the payloads, strings and slices a program holds carry lie in one arena of the
//! `payload_bytes` the program states, its allocator's control among them, each payload in a block
//! of its own bytes, refused only when no free block of the arena holds it; none for zero. The
//! arena is reported in bytes by its own kind (`ZEXT_OBJECT_POOL_KIND_PAYLOAD`) and by no size
//! class: the bytes it holds, the bytes its blocks hold now and at most, the takes it refused and
//! its largest free block.
//!
//! # Releasing
//!
//! `zext_object_pool_release` gives the pools up when no object is held in them, no session is
//! open, and no sink is set on the library's log their block's head holds (`log-sink`): the
//! memory the library reserved is given back where it came from (the heap's, or the build's pools'
//! own, a host's pages) and the program's is the program's again, and the count of sessions they
//! were reserved with bounds the opens no more. The next object reserves the build's
//! pools again, unless the program reserves its own first.

use crate::lent::Lent;
use core::alloc::Layout;
#[cfg(feature = "object-pool-region")]
use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use core::ptr;

use crate::ffi::guarded;
use crate::process_pool::{self, Counts, KindNotReported, Plan, Refused, Unplanned};
use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::sized::Out;

/// How many size classes the pools are reported by, the largest slot of the smallest 16 bytes and
/// each one's twice the one before's, up to 16 KiB.
pub const ZEXT_OBJECT_POOL_CLASSES: usize = process_pool::CLASSES;

/// The numbers `zext_object_pool_get_kind` reports the pools by, as `zext.h` names them: each kind's
/// own number, which it keeps in every build, and after the kinds the payload arena, the last
/// number. A gap is a kind whose objects take no slot any longer.
pub const ZEXT_OBJECT_POOL_KIND_SESSION: usize = 0;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_SAMPLE: usize = 6;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_REPLY: usize = 7;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_QUERY: usize = 8;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_CONFIG: usize = 10;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_HELLO: usize = 11;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_KEYEXPR: usize = 13;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_ENCODING: usize = 14;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_GET: usize = 15;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_LIVELINESS_GET: usize = 16;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_ADVANCED_PUBLISHER: usize = 20;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_ADVANCED_SUBSCRIBER: usize = 21;
/// See [`ZEXT_OBJECT_POOL_KIND_SESSION`].
pub const ZEXT_OBJECT_POOL_KIND_WRITER: usize = 23;
/// The payload arena, reported in bytes: see [`ZEXT_OBJECT_POOL_KIND_SESSION`]. A kind added later
/// takes a number past it.
pub const ZEXT_OBJECT_POOL_KIND_PAYLOAD: usize = 24;
/// How many numbers the kinds and the payload arena take, which a kind added later raises.
pub const ZEXT_OBJECT_POOL_KINDS: usize = process_pool::KIND_NUMBERS;

/// How many of each object the program holds at once, as it states them to reserve the pools.
///
/// The count of `gets` is per session; the rest are for all sessions
/// together, but for `publishers`, `subscribers`, `queryables`, `liveliness_tokens`,
/// `liveliness_subscribers`, `queriers`, `keyexprs`, `matching_listeners`, `decl_watches`,
/// `transport_events_listeners`, `link_events_listeners`, `bytes` and `writers`, which are of no
/// effect.
/// Zero is read as the module says: the bound of the session's limit where one bounds
/// the object, none where none does. Every field is a `usize`, so the struct has no padding and a
/// count lies whole before `struct_size` or past it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_object_pool_counts_t {
    /// The bytes of the struct the program was compiled with, `sizeof` of it: the counts past them
    /// are read as zero, and a size short of the counts up to `encodings` is refused.
    pub struct_size: usize,
    /// Sessions open at once: an open past them is refused as out of memory, before it dials. On
    /// the cooperative engine they are rows of its table of engines and take no slot of the pools.
    pub sessions: usize,
    /// Accepted with any value and of no effect: a publisher takes no slot of the pools, its
    /// handle being its engine and its write filter, whose row in its session's table, which its
    /// `MAX_PUBLISHERS` bounds, keeps the rest of it. Kept so that a program's struct keeps its
    /// layout and a program that states it is not refused.
    pub publishers: usize,
    /// Accepted with any value and of no effect: a subscriber takes no slot of the pools, its
    /// handle being its row in its session's table, which its `MAX_SUBSCRIPTIONS` bounds. Kept so
    /// that a program's struct keeps its layout and a program that states it is not refused.
    pub subscribers: usize,
    /// Accepted with any value and of no effect: a queryable takes no slot of the pools, its handle
    /// being its row in its session's table, which its `MAX_QUERYABLES` bounds. Kept so that a
    /// program's struct keeps its layout and a program that states it is not refused.
    pub queryables: usize,
    /// Accepted with any value and of no effect: a liveliness token takes no slot of the pools,
    /// its handle being its row in its session's table, which its `MAX_LOCAL_TOKENS` bounds. Kept
    /// so that a program's struct keeps its layout and a program that states it is not refused.
    pub liveliness_tokens: usize,
    /// Accepted with any value and of no effect: a liveliness subscriber takes no slot of the
    /// pools, its handle being its row in its session's table, which its
    /// `MAX_LIVELINESS_SUBSCRIPTIONS` bounds. Kept so that a program's struct keeps its layout and
    /// a program that states it is not refused.
    pub liveliness_subscribers: usize,
    /// Owned samples: taken out of a callback, cloned, or held in a channel.
    pub samples: usize,
    /// Owned replies and reply errors.
    pub replies: usize,
    /// Owned queries, each holding its query open until it is dropped.
    pub queries: usize,
    /// Accepted with any value and of no effect: an owned payload (`z_owned_bytes_t`) lies in its
    /// own value and takes no slot of the pools, only a payload block for its bytes. Kept so that a
    /// program's struct keeps its layout and a program that states it is not refused.
    pub bytes: usize,
    /// Configs (`z_owned_config_t`), each from `z_config_default` or `z_config_clone` to its
    /// move into an open or a scout, or its drop.
    pub configs: usize,
    /// Hellos the program keeps (`z_hello_clone`).
    pub hellos: usize,
    /// The bytes of the payload arena the bytes of payloads, strings and slices lie in, its
    /// allocator's control among them; zero for none, which refuses every payload copied.
    pub payload_bytes: usize,
    /// Accepted with any value and of no effect: a querier takes no slot of the pools, its handle
    /// being its engine and its write filter, whose row its `MAX_QUERIERS` bounds. Kept so that a
    /// program's struct keeps its layout and a program that states it is not refused.
    pub queriers: usize,
    /// Accepted with any value and of no effect: a declared key expression takes no slot of the
    /// pools, being the words of the program's own `z_owned_keyexpr_t`, its text in its session's
    /// key arena, and its declaration a row of its session's table, which `MAX_DECLARED_KEYEXPRS`
    /// bounds. Kept so that a program's struct keeps its layout and a program that states it is
    /// not refused.
    pub keyexprs: usize,
    /// Encodings (`z_owned_encoding_t`), each with room for a schema of
    /// `MAX_ENCODING_SCHEMA_BYTES`, from `z_encoding_from_str` or `z_encoding_clone` to its move
    /// into the call it describes or its drop; a declared publisher keeps the one it was given.
    pub encodings: usize,
    /// Gets each session holds pending, its queriers' among them; with [`Self::liveliness_gets`] at
    /// most its `MAX_PENDING_QUERIES`. The first count read only when `struct_size` holds it.
    pub gets: usize,
    /// Liveliness gets each session holds pending, more of [`Self::gets`]: one limit bounds the two
    /// together, and either left zero takes its bound for both. Not read in a build without them.
    pub liveliness_gets: usize,
    /// Accepted with any value and of no effect: a matching listener takes no slot of the pools,
    /// its handle being its engine and its row, which its `MAX_MATCHING_LISTENERS` bounds. Kept so
    /// that a program's struct keeps its layout and a program that states it is not refused.
    pub matching_listeners: usize,
    /// Accepted with any value and of no effect: a declaration watch takes no slot of the pools,
    /// its handle being its engine and its row, which its `MAX_DECL_WATCHES` bounds. Kept so that
    /// a program's struct keeps its layout and a program that states it is not refused.
    pub decl_watches: usize,
    /// Accepted with any value and of no effect: a transport events listener takes no slot of the
    /// pools, its handle being its engine and its id on its session's face plane, whose row, which
    /// its `MAX_TRANSPORT_EVENTS_LISTENERS` bounds, keeps the rest of it. Kept so that a program's
    /// struct keeps its layout and a program that states it is not refused.
    pub transport_events_listeners: usize,
    /// Accepted with any value and of no effect: a link events listener takes no slot of the pools,
    /// its handle being a transport events listener's, whose row its `MAX_LINK_EVENTS_LISTENERS`
    /// bounds. Kept so that a program's struct keeps its layout and a program that states it is
    /// not refused.
    pub link_events_listeners: usize,
    /// Accepted with any value and of no effect: a bytes writer or a serializer takes no slot of
    /// the pools, being the words of the program's own `z_owned_bytes_writer_t` or
    /// `ze_owned_serializer_t`, the bytes it writes in the payload arena. Kept so that a program's
    /// struct keeps its layout and a program that states it is not refused.
    pub writers: usize,
    /// Cancellation tokens (`z_cancellation_token_new`), for all sessions together, each from its
    /// new to the drop of its last handle and of the last get it was handed to; zero for none. A
    /// program whose `struct_size` ends before it holds one for each get its sessions hold
    /// pending, `gets` and `liveliness_gets` as they are read.
    pub cancellation_tokens: usize,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: no count
// stated.
crate::sized_in::sized_in!(unsafe zext_object_pool_counts_t);

/// The bytes of one count of the struct: a word of the host.
const WORD_BYTES: usize = size_of::<usize>();

impl Default for zext_object_pool_counts_t {
    /// No count stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: size_of::<Self>(),
            sessions: 0,
            publishers: 0,
            subscribers: 0,
            queryables: 0,
            liveliness_tokens: 0,
            liveliness_subscribers: 0,
            samples: 0,
            replies: 0,
            queries: 0,
            bytes: 0,
            configs: 0,
            hellos: 0,
            payload_bytes: 0,
            queriers: 0,
            keyexprs: 0,
            encodings: 0,
            gets: 0,
            liveliness_gets: 0,
            matching_listeners: 0,
            decl_watches: 0,
            transport_events_listeners: 0,
            link_events_listeners: 0,
            writers: 0,
            cancellation_tokens: 0,
        }
    }
}

impl zext_object_pool_counts_t {
    /// The counts as the pools read them.
    fn counts(&self) -> Counts {
        Counts {
            sessions: self.sessions,
            samples: self.samples,
            replies: self.replies,
            queries: self.queries,
            configs: self.configs,
            hellos: self.hellos,
            payload_bytes: self.payload_bytes,
            encodings: self.encodings,
            gets: match (self.gets, self.liveliness_gets) {
                (gets, _) if !cfg!(feature = "liveliness-get") => gets,
                // Zero is the bound of their one limit, which nothing is added past.
                (0, _) | (_, 0) => 0,
                (gets, liveliness_gets) => gets.saturating_add(liveliness_gets),
            },
            // At the bound of the session's `MAX_ADVANCED_PUBLISHERS` and
            // `MAX_ADVANCED_SUBSCRIBERS`, which the program states no count of.
            advanced_publishers: 0,
            advanced_subscribers: 0,
            cancellation_tokens: (self.struct_size
                >= offset_of!(Self, cancellation_tokens).saturating_add(WORD_BYTES))
            .then_some(self.cancellation_tokens),
        }
    }
}

/// The pools of one size class, the kinds whose slots it holds together, as
/// `zext_object_pool_get_class` reports them, into a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_object_pool_class_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The class's largest slot: each slot it reports holds an object of at most this many bytes.
    pub slot_bytes: usize,
    /// Its slots; zero while no pool is reserved.
    pub slots: usize,
    /// The slots holding an object now.
    pub in_use: usize,
    /// The most slots that held an object at once since the reservation.
    pub high_water: usize,
    /// The objects it refused for want of a free slot since the reservation, and the opens refused
    /// for stating more of a held value than the slots of its pool here.
    pub refused: usize,
    /// The bytes its slots take, each slot its object's own size; zero while no pool is reserved.
    pub bytes: usize,
    /// The bytes of them committed: less than `bytes` only in a library that commits a pool's slots
    /// as they are first taken (`commit-rows`, and every library on Windows).
    pub committed_bytes: usize,
}

impl Default for zext_object_pool_class_t {
    /// Nothing reported, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            slot_bytes: 0,
            slots: 0,
            in_use: 0,
            high_water: 0,
            refused: 0,
            bytes: 0,
            committed_bytes: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_object_pool_class_t);

/// The pool of one kind of object, or the payload arena in bytes, alone, as
/// `zext_object_pool_get_kind` reports it, into a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_object_pool_kind_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The bytes of one slot of the pool: its object's own size, rounded up to 16 bytes; one for
    /// the payload arena, whose counts are bytes.
    pub slot_bytes: usize,
    /// Its slots, the payload arena's bytes; zero while no pool is reserved.
    pub slots: usize,
    /// The slots holding an object now; the bytes the payload arena's blocks hold.
    pub in_use: usize,
    /// The most slots that held an object at once since the reservation; the most bytes the
    /// payload arena's blocks held at once.
    pub high_water: usize,
    /// The objects it refused for want of a free slot since the reservation, the payloads the
    /// arena refused, and the opens refused for stating more of a held value than it holds.
    pub refused: usize,
    /// The bytes its slots take; zero while no pool is reserved.
    pub bytes: usize,
    /// The bytes of them committed: less than `bytes` only in a library that commits a pool's slots
    /// as they are first taken (`commit-rows`, and every library on Windows).
    pub committed_bytes: usize,
    /// The bytes of the payload arena's largest free block, which a payload of no more is handed;
    /// zero for every other kind. Written only when `struct_size` holds it.
    pub largest_free_bytes: usize,
}

impl Default for zext_object_pool_kind_t {
    /// Nothing reported, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            slot_bytes: 0,
            slots: 0,
            in_use: 0,
            high_water: 0,
            refused: 0,
            bytes: 0,
            committed_bytes: 0,
            largest_free_bytes: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_object_pool_kind_t);

/// The code a door answers for counts that make no pools.
fn code_of(unplanned: Unplanned) -> ZResult {
    match unplanned {
        Unplanned::Unbounded | Unplanned::Empty => Z_ERR_CONFIG_INVALID_VALUE,
        Unplanned::TooLarge => Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// The code a door answers for a reservation it did not make.
fn refused_code(refused: Refused) -> ZResult {
    match refused {
        Refused::Reserved => Z_EINVAL,
        Refused::NoMemory => Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// The bytes a program is told to hand over for the pools of `plan`, wherever they start;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for more than the address space holds.
fn told(plan: &Plan) -> Result<usize, ZResult> {
    let bytes = process_pool::region_bytes(plan, process_pool::Tail::held()).map_err(code_of)?;
    let laid = Layout::from_size_align(bytes, process_pool::SLOT_ALIGN);
    laid.map_or(Err(Z_ERR_SYSTEM_OUT_OF_MEMORY), |laid| Ok(Lent::told(laid)))
}

/// The counts the program states at `counts`, read as every sized struct is
/// (`crate::sized_in::read_in`) but for one the struct holds only in part, which is zero.
///
/// # Safety
/// `counts` is null or points at a struct of at least `struct_size` readable bytes, `struct_size`
/// its first field.
unsafe fn stated(
    counts: *const zext_object_pool_counts_t,
) -> Result<zext_object_pool_counts_t, ZResult> {
    let mut read = crate::sized_in::read_in(counts)?;
    // The bytes of the whole words the struct holds, a word's bytes being a power of two.
    let whole = read.struct_size & !(WORD_BYTES - 1);
    if whole < size_of::<zext_object_pool_counts_t>() {
        // SAFETY: `whole` is a word's boundary inside `read`, whose words any bytes are values of.
        ptr::addr_of_mut!(read)
            .cast::<u8>()
            .add(whole)
            .write_bytes(0, WORD_BYTES);
    }
    Ok(read)
}

/// The pools `counts` make, and the sessions they state open at once, which on the cooperative
/// engine no pool holds (`process_pool::reserve`).
///
/// # Safety
/// As [`stated`].
unsafe fn planned(counts: *const zext_object_pool_counts_t) -> Result<(Plan, usize), ZResult> {
    let stated = stated(counts)?;
    let plan = process_pool::plan_of(&stated.counts()).map_err(code_of)?;
    Ok((plan, stated.sessions))
}

/// The bytes the pools of `counts` take with the library's context at their head, wherever the memory
/// starts, in `out` (zero on every error): what memory a program hands `zext_object_pool_place`.
/// With the event log (`event-ring`) or the clock registry
/// (`clock-source`) the region holds, after the pools, the slots of the process's event log and the
/// places of its registry as many as the process's runtime limits lend them now
/// (`EVENT_RING_SLOTS`, `CLOCK_SOURCES`, which `zext_runtime_limits_apply_document` states before
/// the first object), and the bytes count them. `Z_OK`; `Z_ERR_NULL` for a NULL argument;
/// `_Z_ERR_CONFIG_INVALID_VALUE` for counts that make no pool (a count left at zero whose limit
/// holds no bound, or no slot at all); `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for more than the address
/// space holds; `Z_EINVAL` for a `struct_size` short of the counts up to `encodings`;
/// `ZEXT_ERR_UNSUPPORTED` for a longer struct with a byte set past this build's.
#[no_mangle]
pub unsafe extern "C" fn zext_object_pool_storage_size(
    counts: *const zext_object_pool_counts_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        *out = 0;
        match planned(counts).and_then(|(plan, _)| told(&plan)) {
            Ok(bytes) => {
                *out = bytes;
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// Reserve the pools of `counts` from the heap, in one allocation. `Z_OK`; `Z_ERR_NULL` for a
/// NULL `counts`; `_Z_ERR_CONFIG_INVALID_VALUE` for counts that make no pool;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has not the memory; `Z_EINVAL` when pools are
/// reserved already, or for a `struct_size` short of the counts up to `encodings`. Every refusal
/// leaves the heap as it was.
#[no_mangle]
pub unsafe extern "C" fn zext_object_pool_reserve(
    counts: *const zext_object_pool_counts_t,
) -> ZResult {
    guarded(|| match planned(counts) {
        Ok((plan, sessions)) => {
            process_pool::reserve(&plan, sessions).map_or_else(refused_code, |()| Z_OK)
        }
        Err(code) => code,
    })
}

/// Reserve the pools of `counts` over the `len` bytes the program hands over at `base`, any address,
/// which the library uses until `zext_object_pool_release` and the program must not touch meanwhile.
/// `Z_OK`; `Z_ERR_NULL` for a NULL argument; `_Z_ERR_CONFIG_INVALID_VALUE` for counts that make
/// no pool; `Z_EINVAL` when pools are reserved already, for a `struct_size` short of the counts up to
/// `encodings`, or for a `len` under what `zext_object_pool_storage_size` answers;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for pools past the address space, or when the heap has no room for the
/// table of the sessions stated. A refused call writes nothing at `base`.
#[cfg(feature = "object-pool-region")]
#[no_mangle]
pub unsafe extern "C" fn zext_object_pool_place(
    base: *mut c_void,
    len: usize,
    counts: *const zext_object_pool_counts_t,
) -> ZResult {
    guarded(|| {
        let Some(lent) = Lent::new(base, len) else {
            return Z_ERR_NULL;
        };
        let (plan, sessions) = match planned(counts) {
            Ok(planned) => planned,
            Err(code) => return code,
        };
        let need = match told(&plan) {
            Ok(need) => need,
            Err(code) => return code,
        };
        let region = lent.aligned(process_pool::SLOT_ALIGN);
        let Some(region) = region.filter(|_| need <= len) else {
            return crate::ffi::short_storage(need, len);
        };
        let (base, len) = (region.span().cast(), region.span().len());
        // SAFETY: the program hands the bytes over, aligned here, for the region alone.
        process_pool::place(base, len, &plan, sessions).map_or_else(refused_code, |()| Z_OK)
    })
}

/// The pools of size class `class` together (`0` to `ZEXT_OBJECT_POOL_CLASSES - 1`, the largest
/// slot of each twice the one before's), in `out`: its largest slot, and while pools are reserved
/// their slots and the bytes those take, those in use, the most in use at once and the objects they
/// refused. `Z_OK`;
/// `Z_ERR_NULL` for a NULL `out`; `Z_EINVAL` for a `class` past the last, or for a `struct_size`
/// short of the base, nothing written then.
#[no_mangle]
pub unsafe extern "C" fn zext_object_pool_get_class(
    class: usize,
    out: *mut zext_object_pool_class_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        if class >= ZEXT_OBJECT_POOL_CLASSES {
            return Z_EINVAL;
        }
        let report = process_pool::report(class);
        out.put(&zext_object_pool_class_t {
            struct_size: 0,
            slot_bytes: report.slot_bytes,
            slots: report.slots,
            in_use: report.in_use,
            high_water: report.high_water,
            refused: report.refused,
            bytes: report.bytes,
            committed_bytes: report.committed,
        });
        Z_OK
    })
}

/// The pool of the kind `kind` names (a `ZEXT_OBJECT_POOL_KIND_*`) alone, in `out`: the bytes of
/// one of its slots, and while pools are reserved its slots and their bytes, those in use, the
/// most in use at once and the objects it refused; the payload arena's in bytes, with its largest
/// free block. `Z_OK`; `Z_ERR_NULL` for a NULL `out`;
/// `Z_EINVAL` for a `struct_size` short of the base, or a number no kind has (past the last,
/// or a gap), nothing written then; `ZEXT_ERR_UNSUPPORTED` for a kind this build keeps no pool
/// of, nothing written.
#[no_mangle]
pub unsafe extern "C" fn zext_object_pool_get_kind(
    kind: usize,
    out: *mut zext_object_pool_kind_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let report = match process_pool::kind_report(kind) {
            Ok(report) => report,
            Err(KindNotReported::NoSuchKind) => return Z_EINVAL,
            Err(KindNotReported::NotKept) => return ZEXT_ERR_UNSUPPORTED,
        };
        out.put(&zext_object_pool_kind_t {
            struct_size: 0,
            slot_bytes: report.slot_bytes,
            slots: report.slots,
            in_use: report.in_use,
            high_water: report.high_water,
            refused: report.refused,
            bytes: report.bytes,
            committed_bytes: report.committed,
            largest_free_bytes: report.largest_free,
        });
        Z_OK
    })
}

/// Give the pools up, so that the next object reserves the build's again: the memory the library
/// reserved is given back where it came from (the heap's, or the build's pools' own, a host's
/// pages), a program's is the program's again, and the count of sessions they were reserved with
/// no longer bounds the opens. `Z_OK`, also when none are reserved; `Z_EINVAL` while an object is
/// held in them or a session is open, or while a sink is set on the library's log their block's
/// head holds or while that sink's `write` or `drop` runs (`log-sink`), which keeps them. A
/// thread writing a record into the log is waited for, and the block goes once it is done.
#[no_mangle]
pub extern "C" fn zext_object_pool_release() -> ZResult {
    guarded(|| {
        if process_pool::release() {
            Z_OK
        } else {
            Z_EINVAL
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes of the counts every program states, `struct_size` to `encodings`.
    const COUNTS_BASE_BYTES: usize = crate::struct_bases::zext_object_pool_counts_t;

    /// Each count a program states is read into the count of the same object, and the counts of
    /// payloads, publishers, subscribers, queryables, liveliness tokens, liveliness subscribers,
    /// queriers, matching listeners, declaration watches and transport and link events listeners,
    /// which take no slot, into none.
    #[test]
    fn every_count_the_program_states_is_read() {
        let stated = zext_object_pool_counts_t {
            struct_size: size_of::<zext_object_pool_counts_t>(),
            sessions: 1,
            publishers: 2,
            subscribers: 3,
            queryables: 4,
            liveliness_tokens: 5,
            liveliness_subscribers: 6,
            samples: 7,
            replies: 8,
            queries: 9,
            bytes: 10,
            configs: 11,
            hellos: 12,
            payload_bytes: 13,
            queriers: 14,
            keyexprs: 15,
            encodings: 16,
            gets: 17,
            liveliness_gets: 18,
            matching_listeners: 19,
            decl_watches: 20,
            transport_events_listeners: 21,
            link_events_listeners: 22,
            writers: 23,
            cancellation_tokens: 24,
        };
        assert_eq!(
            stated.counts(),
            Counts {
                sessions: 1,
                samples: 7,
                replies: 8,
                queries: 9,
                configs: 11,
                hellos: 12,
                payload_bytes: 13,
                encodings: 16,
                gets: if cfg!(feature = "liveliness-get") {
                    17 + 18
                } else {
                    17
                },
                advanced_publishers: 0,
                advanced_subscribers: 0,
                cancellation_tokens: Some(24),
            }
        );
    }

    /// The two counts of gets are one: their sum, or zero, the bound of their limit, where either is
    /// zero. Turned red by a count of liveliness gets read as nothing, or by a zero read as none.
    #[test]
    fn the_counts_of_gets_add_up_and_either_left_zero_takes_the_bound() {
        let both = |gets, liveliness_gets| {
            zext_object_pool_counts_t {
                gets,
                liveliness_gets,
                ..zext_object_pool_counts_t::default()
            }
            .counts()
            .gets
        };
        let with_liveliness = [both(4, 1), both(4, 0), both(0, 1), both(usize::MAX, 1)];
        assert_eq!(
            with_liveliness,
            if cfg!(feature = "liveliness-get") {
                [5, 0, 0, usize::MAX]
            } else {
                [4, 4, 0, usize::MAX]
            }
        );
    }

    /// The counts of payloads, publishers, subscribers, queryables, liveliness tokens, liveliness
    /// subscribers, queriers, declared key expressions, matching listeners, declaration watches and
    /// transport and link events listeners, writers and serializers are accepted whatever they are
    /// and change nothing the counts make: none of those takes a slot. The CONTROL is the count of
    /// encodings, which does. Turned red by a `counts` that reads any of the thirteen into a count.
    #[test]
    fn the_counts_of_objects_that_take_no_slot_change_nothing() {
        let none = zext_object_pool_counts_t {
            bytes: 0,
            publishers: 0,
            subscribers: 0,
            queryables: 0,
            liveliness_tokens: 0,
            liveliness_subscribers: 0,
            queriers: 0,
            keyexprs: 0,
            matching_listeners: 0,
            decl_watches: 0,
            transport_events_listeners: 0,
            link_events_listeners: 0,
            writers: 0,
            ..every_count(size_of::<zext_object_pool_counts_t>())
        };
        let most = zext_object_pool_counts_t {
            bytes: usize::MAX,
            publishers: usize::MAX,
            subscribers: usize::MAX,
            queryables: usize::MAX,
            liveliness_tokens: usize::MAX,
            liveliness_subscribers: usize::MAX,
            queriers: usize::MAX,
            keyexprs: usize::MAX,
            matching_listeners: usize::MAX,
            decl_watches: usize::MAX,
            transport_events_listeners: usize::MAX,
            link_events_listeners: usize::MAX,
            writers: usize::MAX,
            ..none
        };
        assert_eq!(most.counts(), none.counts());
        let more_encodings = zext_object_pool_counts_t {
            encodings: none.encodings + 1,
            ..none
        };
        assert_ne!(
            more_encodings.counts(),
            none.counts(),
            "CONTROL: a count of an object that takes a slot is read"
        );
    }

    /// Counts with every field stated and a nonzero sentinel in each, as a program compiled with
    /// this build's struct would hand them; `struct_size` set by the caller.
    fn every_count(struct_size: usize) -> zext_object_pool_counts_t {
        zext_object_pool_counts_t {
            struct_size,
            sessions: 1,
            publishers: 2,
            subscribers: 3,
            queryables: 4,
            liveliness_tokens: 5,
            liveliness_subscribers: 6,
            samples: 7,
            replies: 8,
            queries: 9,
            bytes: 10,
            configs: 11,
            hellos: 12,
            payload_bytes: 13,
            queriers: 14,
            keyexprs: 15,
            encodings: 16,
            gets: 17,
            liveliness_gets: 18,
            matching_listeners: 19,
            decl_watches: 20,
            transport_events_listeners: 21,
            link_events_listeners: 22,
            writers: 23,
            cancellation_tokens: 24,
        }
    }

    /// The base is the struct up to `encodings`, the counts every program states.
    #[test]
    fn the_base_ends_where_the_counts_added_later_begin() {
        assert_eq!(COUNTS_BASE_BYTES, 17 * size_of::<usize>());
        assert_eq!(
            size_of::<zext_object_pool_counts_t>(),
            COUNTS_BASE_BYTES + size_of::<[usize; 8]>()
        );
        assert_eq!(
            zext_object_pool_counts_t::default().struct_size,
            size_of::<zext_object_pool_counts_t>()
        );
    }

    /// A program compiled before `gets` was added hands a struct that ends at `encodings`: its
    /// counts are read, and the bytes past its size, which are not its struct's, are not, so the
    /// eight later counts read as zero (their limits' bounds, and no writers and no stated tokens).
    #[test]
    fn an_older_struct_has_only_its_own_counts_read() {
        let older = every_count(COUNTS_BASE_BYTES);
        // SAFETY: `older` is a live, aligned struct of at least its `struct_size`.
        let read = unsafe { stated(&older) }.expect("a struct of the base size is read");
        assert_eq!(
            read,
            zext_object_pool_counts_t {
                gets: 0,
                liveliness_gets: 0,
                matching_listeners: 0,
                decl_watches: 0,
                transport_events_listeners: 0,
                link_events_listeners: 0,
                writers: 0,
                cancellation_tokens: 0,
                ..every_count(COUNTS_BASE_BYTES)
            }
        );
        assert_eq!(
            read.counts().cancellation_tokens,
            None,
            "a token for each pending get, not none"
        );
        let with_writers = offset_of!(zext_object_pool_counts_t, cancellation_tokens);
        // SAFETY: as above.
        let read = unsafe { stated(&every_count(with_writers)) }.expect("read");
        assert_eq!(
            read.counts().cancellation_tokens,
            None,
            "ends at the writers"
        );
        // SAFETY: as above.
        let read =
            unsafe { stated(&every_count(with_writers + size_of::<usize>())) }.expect("read");
        assert_eq!(
            read.counts().cancellation_tokens,
            Some(24),
            "holds the tokens"
        );
        // One count past the base: `gets` is the program's, the counts after it are not.
        let one_more = COUNTS_BASE_BYTES + size_of::<usize>();
        // SAFETY: as above.
        let read = unsafe { stated(&every_count(one_more)) }.expect("read");
        assert_eq!((read.gets, read.liveliness_gets), (17, 0));
        // A size that holds part of a count does not have that count read.
        let part = COUNTS_BASE_BYTES + size_of::<usize>() / 2;
        // SAFETY: as above.
        let read = unsafe { stated(&every_count(part)) }.expect("read");
        assert_eq!(read.gets, 0);
    }

    /// A struct of this build's size, or of a later build's larger one whose later counts are zero,
    /// has every count this build knows read; one with a later count set is refused.
    #[test]
    fn a_struct_of_this_size_or_larger_has_every_count_read() {
        let full = size_of::<zext_object_pool_counts_t>();
        // SAFETY: `every_count` is a live struct of this build's size.
        let read = unsafe { stated(&every_count(full)) }.expect("read");
        assert_eq!(read, every_count(full));

        #[repr(C)]
        struct Later {
            counts: zext_object_pool_counts_t,
            added: usize,
        }
        let later = |added| {
            let later = Later {
                counts: every_count(full + size_of::<usize>()),
                added,
            };
            assert_eq!(later.added, added);
            // SAFETY: `later` holds `struct_size` bytes from its first field on.
            unsafe { stated(ptr::addr_of!(later).cast()) }
        };
        let read = later(0).expect("read");
        assert_eq!(read, every_count(full + size_of::<usize>()));
        assert_eq!(read.counts(), every_count(full).counts());
        assert_eq!(
            later(99),
            Err(ZEXT_ERR_UNSUPPORTED),
            "a count this build does not have"
        );
    }

    /// The counts are read by the one rule of a sized struct. Turned red by a door that passes over a
    /// count this build does not have.
    #[test]
    fn the_counts_hold_the_size_rule() {
        let full = every_count(size_of::<zext_object_pool_counts_t>());
        crate::sized_in::the_size_rule_holds(&full, Z_OK, |at| {
            let mut bytes = 0usize;
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { zext_object_pool_storage_size(at, &mut bytes) }
        });
    }

    /// A `struct_size` short of the base, zero among them, is refused by every door that reads
    /// counts, which sizes and reserves nothing; a null struct is refused as null.
    #[test]
    fn a_struct_short_of_the_base_is_refused() {
        for short in [
            0,
            1,
            COUNTS_BASE_BYTES - size_of::<usize>(),
            COUNTS_BASE_BYTES - 1,
        ] {
            let counts = every_count(short);
            // SAFETY: `counts` is a live struct, longer than the size it states.
            assert_eq!(unsafe { stated(&counts) }, Err(Z_EINVAL), "{short}");
            let mut bytes = 7usize;
            // SAFETY: both arguments are live locals.
            let code = unsafe { zext_object_pool_storage_size(&counts, &mut bytes) };
            assert_eq!((code, bytes), (Z_EINVAL, 0), "{short}");
        }
        // SAFETY: a null pointer is the case under test.
        assert_eq!(unsafe { stated(ptr::null()) }, Err(Z_ERR_NULL));
    }

    /// The report of a class is refused, untouched, to a struct a byte short of the base.
    /// Turned red by a write before the size is read.
    #[test]
    fn a_class_report_short_of_the_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_object_pool_class_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size.
                unsafe { zext_object_pool_get_class(0, out) }
            },
            Z_EINVAL,
        );
    }

    /// Counts that make no pool answer an invalid value, and counts past the address space no
    /// memory; a reservation refused for pools held already answers `Z_EINVAL`.
    #[test]
    fn each_refusal_answers_its_code() {
        assert_eq!(code_of(Unplanned::Unbounded), Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(code_of(Unplanned::Empty), Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(code_of(Unplanned::TooLarge), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(refused_code(Refused::Reserved), Z_EINVAL);
        assert_eq!(refused_code(Refused::NoMemory), Z_ERR_SYSTEM_OUT_OF_MEMORY);
    }

    /// The payload bytes a program states are the arena's, read into the plan whole: the region
    /// grows by them, an arena of none is planned, and bytes past the address space beside the
    /// other pools are refused for want of memory. Turned red by a door that refuses the bytes, or
    /// reads them as anything but bytes.
    #[test]
    fn the_payload_bytes_stated_are_the_arenas() {
        let full = size_of::<zext_object_pool_counts_t>();
        let none = zext_object_pool_counts_t {
            payload_bytes: 0,
            ..every_count(full)
        };
        let arena = zext_object_pool_counts_t {
            payload_bytes: 4096,
            ..none
        };
        // SAFETY: live locals.
        let (with, _) = unsafe { planned(&arena) }.expect("planned");
        // SAFETY: live locals.
        let (without, _) = unsafe { planned(&none) }.expect("an arena of none is planned");
        assert_eq!(with.arena_bytes(), 4096);
        assert_eq!(
            with.bytes().expect("bytes") - without.bytes().expect("bytes"),
            4096
        );
        let past = zext_object_pool_counts_t {
            payload_bytes: usize::MAX,
            ..none
        };
        let mut bytes = 7usize;
        // SAFETY: both arguments are live locals.
        let code = unsafe { zext_object_pool_storage_size(&past, &mut bytes) };
        assert_eq!((code, bytes), (Z_ERR_SYSTEM_OUT_OF_MEMORY, 0));
    }

    /// Counts of nothing are refused by the door that sizes them, which writes zero.
    #[test]
    fn counts_of_nothing_are_refused_and_size_nothing() {
        let nothing = zext_object_pool_counts_t::default();
        let mut bytes = 7usize;
        // SAFETY: both arguments are live locals.
        let code = unsafe { zext_object_pool_storage_size(&nothing, &mut bytes) };
        assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(bytes, 0);
    }

    /// A short struct is refused untouched, before the kind is read. Turned red by a door that
    /// writes a struct shorter than its own.
    #[test]
    fn a_short_kind_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_object_pool_kind_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size.
                unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_CONFIG, out) }
            },
            Z_EINVAL,
        );
    }

    /// A NULL struct, a gap and a number past the last are refused, the struct left as it was; a
    /// kind this build keeps no pool of answers unsupported. Turned red by a gap read as a kind,
    /// or a struct written for a refused number.
    #[test]
    fn a_number_no_kept_kind_has_is_refused() {
        // SAFETY: null is the case the door handles itself.
        assert_eq!(
            unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_SAMPLE, ptr::null_mut()) },
            Z_ERR_NULL
        );
        for gap in [1, 5, 9, 17, 25, 26, ZEXT_OBJECT_POOL_KINDS, usize::MAX] {
            let mut out = zext_object_pool_kind_t {
                in_use: 7,
                ..Default::default()
            };
            // SAFETY: `out` is a live struct of this build's size.
            assert_eq!(
                unsafe { zext_object_pool_get_kind(gap, &mut out) },
                Z_EINVAL,
                "{gap}"
            );
            assert_eq!(out.in_use, 7, "nothing written for {gap}");
        }
        {
            let mut out = zext_object_pool_kind_t::default();
            // SAFETY: `out` is a live struct of this build's size.
            let code =
                unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_SESSION, &mut out) };
            assert_eq!(
                code, ZEXT_ERR_UNSUPPORTED,
                "a session of the cooperative engine lies in its own arena"
            );
        }
    }

    /// A kept kind is reported in a struct of the door's size, its slot the size of its object.
    /// Turned red by a report of another pool's slot.
    #[test]
    fn a_kept_kind_reports_its_own_slot() {
        let mut out = zext_object_pool_kind_t {
            struct_size: size_of::<zext_object_pool_kind_t>(),
            ..Default::default()
        };
        // SAFETY: `out` is a live struct of this build's size.
        let code = unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_CONFIG, &mut out) };
        assert_eq!(code, Z_OK);
        assert_eq!(out.struct_size, size_of::<zext_object_pool_kind_t>());
        assert_eq!(
            out.slot_bytes,
            size_of::<crate::config::ConfigState>().next_multiple_of(process_pool::SLOT_ALIGN)
        );
        assert_eq!(out.bytes, out.slots * out.slot_bytes);
        assert_eq!(
            out.largest_free_bytes, 0,
            "a pool of slots has no free block"
        );
    }

    /// The payload arena is reported by its own kind in bytes: one byte a slot, its bytes reserved
    /// and committed alike, its largest free block within them, written only into a struct that
    /// holds it. Turned red by an arena reported in blocks, or a struct written past its size.
    #[test]
    fn the_payload_kind_is_reported_in_bytes() {
        let mut out = zext_object_pool_kind_t {
            largest_free_bytes: usize::MAX,
            ..Default::default()
        };
        // SAFETY: `out` is a live struct of this build's size.
        let code = unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_PAYLOAD, &mut out) };
        assert_eq!(code, Z_OK);
        assert_eq!(out.slot_bytes, 1);
        assert_eq!((out.bytes, out.committed_bytes), (out.slots, out.slots));
        assert!(out.largest_free_bytes <= out.slots);
        let older = offset_of!(zext_object_pool_kind_t, largest_free_bytes);
        let mut short = zext_object_pool_kind_t {
            struct_size: older,
            largest_free_bytes: 7,
            ..Default::default()
        };
        // SAFETY: `short` is a live struct of this build's size, longer than it states.
        let code = unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_PAYLOAD, &mut short) };
        assert_eq!((code, short.struct_size), (Z_OK, older));
        assert_eq!(
            short.largest_free_bytes, 7,
            "not the older struct's to write"
        );
    }

    /// Each number the header names is the kind's own, and the payload arena's is 24; a kind whose
    /// objects lie in its session's arena (every entity of the cooperative engine) is no pool's. Turned red by a constant moved off its kind.
    #[test]
    fn the_kind_numbers_are_the_kinds_own() {
        use crate::object_slot::Kind;
        let pool = |number| process_pool::pool_of_kind(number);
        assert_eq!(
            pool(ZEXT_OBJECT_POOL_KIND_SAMPLE),
            Ok(Kind::Sample as usize)
        );
        assert_eq!(
            pool(ZEXT_OBJECT_POOL_KIND_CONFIG),
            Ok(Kind::Config as usize)
        );
        assert_eq!(
            pool(ZEXT_OBJECT_POOL_KIND_KEYEXPR),
            Err(KindNotReported::NotKept),
            "a declared key lies in the program's own struct"
        );
        assert_eq!(
            pool(ZEXT_OBJECT_POOL_KIND_ENCODING),
            Ok(Kind::Encoding as usize)
        );
        #[cfg(feature = "query")]
        assert_eq!(pool(ZEXT_OBJECT_POOL_KIND_REPLY), Ok(Kind::Reply as usize));
        #[cfg(feature = "queryable")]
        assert_eq!(pool(ZEXT_OBJECT_POOL_KIND_QUERY), Ok(Kind::Query as usize));
        for in_arena in [
            ZEXT_OBJECT_POOL_KIND_SESSION,
            ZEXT_OBJECT_POOL_KIND_GET,
            ZEXT_OBJECT_POOL_KIND_LIVELINESS_GET,
            ZEXT_OBJECT_POOL_KIND_ADVANCED_PUBLISHER,
            ZEXT_OBJECT_POOL_KIND_ADVANCED_SUBSCRIBER,
        ] {
            assert_eq!(pool(in_arena), Err(KindNotReported::NotKept), "{in_arena}");
        }
        assert_eq!(
            ZEXT_OBJECT_POOL_KIND_PAYLOAD, 24,
            "the payload arena's number stays, whatever kinds come after it"
        );
        assert_eq!(ZEXT_OBJECT_POOL_KINDS, 25, "the numbers the header knows");
        assert_eq!(
            pool(ZEXT_OBJECT_POOL_KIND_WRITER),
            Err(KindNotReported::NotKept),
            "a writer lies in the program's own struct"
        );
        assert!(pool(ZEXT_OBJECT_POOL_KIND_PAYLOAD).is_ok());
        assert!(matches!(
            pool(ZEXT_OBJECT_POOL_KIND_HELLO),
            Ok(_) | Err(KindNotReported::NotKept)
        ));
        // A kind whose objects take no slot any longer leaves its number a gap: a querier's, whose
        // handle is its engine and its write filter, a matching listener's and a declaration
        // watch's, whose handles are their engine and their row, and a transport and a link
        // events listener's, whose handles are their engine and their id on their session's face
        // plane.
        for gap in [12, 17, 18, 19, 22] {
            assert_eq!(pool(gap), Err(KindNotReported::NoSuchKind), "{gap}");
        }
    }
}
