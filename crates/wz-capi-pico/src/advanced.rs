// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ze_advanced_*` — the ADVANCED pub/sub plane (§5.25 at the C ABI).
//!
//! The `ze_` prefix marks zenoh's "extension" surface (zenoh-ext in the Rust
//! tree, `Z_FEATURE_ADVANCED_PUBLICATION` / `_SUBSCRIPTION` in pico). Both are
//! **1** in the pinned pico CMake config, so upstream's `z_advanced_pub.c` /
//! `z_advanced_sub.c` compile their advanced half unconditionally — a drop-in
//! that omitted this module would fail to link two of the 32 upstream
//! programs, which is exactly how this plane was measured as missing.
//!
//! Nothing here is new protocol. wz already owns the mechanism, in the neutral
//! `wz-ext-pubsub` (the publisher's composite, the subscriber's rules and the host that runs
//! them over an engine's port; graded against zenoh-ext); this module is the C binding. It
//! names no engine: the publisher's plane and the subscriber's host both go through the port,
//! so the tokio engine and the cooperative one run the same plane, and the per-face fan-out
//! every declaration in this crate applies is the engine's. That is load-bearing for the
//! advanced plane rather than uniform: an advanced publisher declares its OWN `@adv` cache
//! queryable and `@adv` liveliness token on the session it binds to, so a per-face declaration
//! is the only shape in which a subscriber's recovery GET can reach the cache at all.
//!
//! ## What the option structs carry, and what wz reads
//!
//! pico's option structs are wider than wz's, and the difference is stated per
//! field on each `default` function rather than left implicit. The load-bearing
//! mappings are: `cache.is_enabled` / `cache.max_samples` become
//! [`CacheConfig`]; `sample_miss_detection.is_enabled` selects sequence-number
//! sequencing and its `heartbeat_mode` / `heartbeat_period_ms` become the
//! beacon; `publisher_detection` becomes the `@adv` liveliness token;
//! `history` / `recovery` become [`HistoryConfig`] / [`RecoveryConfig`].
//!
//! ## The miss listeners are declared AFTER the subscriber
//!
//! Upstream's own `z_advanced_sub.c` declares the subscriber first and
//! `ze_advanced_subscriber_declare_sample_miss_listener` second, and any number
//! of listeners may follow. Each C listener is a row of the session's extension listener rows
//! (`wz_session_core::ext_listeners`) whose owner is the subscriber, and the subscriber's one miss
//! callback walks its rows.
//!
//! R2814 — the listeners replaced a single slot a listener "installed into": a
//! second listener replaced the first, and dropping the first then silenced
//! the second. The slot existed because the wz subscriber took exactly one miss
//! callback at declare; wz's subscriber now has a registry of its own, and this
//! ABI's fan-in is a set of rows for the same reason.

use core::ffi::c_void;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;

use wz_capi_port::{EntityOrder, EntityRow};
use wz_ext_pubsub::advanced_cache::{CacheConfig, RepliesConfig};
use wz_ext_pubsub::advanced_publisher::Sequencing;
use wz_ext_pubsub::advanced_subscriber::{
    AdvancedSubscriberOptions, Callbacks, Declarer, Delivery, EngineSubscriber, EntityRole,
    HistoryConfig, HoldBack, HostError, LentCore, OnSample, PeriodicJobs, RecoveryConfig,
    SubscriberCore, SubscriberDetection,
};
use wz_session_core::ext_listeners::{ExtCallFn, ExtListener, ExtListenerRows, ExtRow};
use wz_session_core::link_restriction::{LinkRestriction, RowLinks};
use wz_session_core::publish_options::PublishError;
use wz_session_core::WhatAmI;

use crate::abi::{handle_ref, z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::advanced_block::{AdvPubKept, Block, BlockOptions};
use crate::entity::z_entity_global_id_t;
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::{declared_of, joined_wire_key_of, keyexpr_str, wire_key_on, DeclaredKeyexpr};
use crate::option_defaults::{preset, write_defaults, Defaults, Preset};
use crate::pubsub::{
    z_closure_drop_callback_t, z_moved_closure_sample_t, z_owned_closure_sample_t,
    z_owned_subscriber_t, CClosure,
};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY,
    Z_ERR_TIMESTAMP_GENERATION_FAILED, Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::session::{engine_held, session_handle, z_loaned_session_t, EngineHold};
use crate::write_filter::PicoSession;
// The cooperative engine is its own type, so its operations are the trait's methods in scope; the
// tokio engine is a trait object, whose methods need no import.
#[cfg(not(feature = "engine-tokio"))]
use wz_capi_port::SessionEngine as _;

// ---------------------------------------------------------------------------
// the miss closure + ze_miss_t
// ---------------------------------------------------------------------------

/// pico `ze_miss_t` (`api/types.h:568-570`), 24 B / align 4 measured.
#[repr(C)]
pub struct ze_miss_t {
    pub source: z_entity_global_id_t,
    pub nb: u32,
}

/// pico `ze_closure_miss_callback_t`: `void call(const ze_miss_t*, void*)`.
pub type ze_closure_miss_callback_t = Option<unsafe extern "C" fn(*const ze_miss_t, *mut c_void)>;

/// Owned miss closure (pico `ze_owned_closure_miss_t`, 24 B — the same
/// `{ context, call, drop }` shape every closure family in this crate uses).
#[repr(C)]
pub struct ze_owned_closure_miss_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: ze_closure_miss_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned miss closure, same layout.
#[repr(C)]
pub struct ze_loaned_closure_miss_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: ze_closure_miss_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved miss closure (pico `ze_moved_closure_miss_t`).
#[repr(C)]
pub struct ze_moved_closure_miss_t {
    pub(crate) _this: ze_owned_closure_miss_t,
}

impl ze_owned_closure_miss_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

/// Zero an owned miss closure (pico `ze_internal_closure_miss_null`).
#[no_mangle]
pub unsafe extern "C" fn ze_internal_closure_miss_null(closure: *mut ze_owned_closure_miss_t) {
    crate::abi::obj_null(closure.cast(), &crate::abi::CLOSURE);
}

/// `true` iff the owned miss closure carries a callback (pico
/// `ze_internal_closure_miss_check`).
#[no_mangle]
pub unsafe extern "C" fn ze_internal_closure_miss_check(
    closure: *const ze_owned_closure_miss_t,
) -> bool {
    crate::abi::closure_check(closure.cast())
}

/// Build an owned miss closure (pico `ze_closure_miss`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss(
    closure: *mut ze_owned_closure_miss_t,
    call: ze_closure_miss_callback_t,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        if closure.is_null() {
            return Z_ERR_NULL;
        }
        *closure = ze_owned_closure_miss_t {
            context,
            call,
            drop,
        };
        Z_OK
    })
}

/// Borrow a miss closure (pico `ze_closure_miss_loan`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_loan(
    closure: *const ze_owned_closure_miss_t,
) -> *const ze_loaned_closure_miss_t {
    closure as *const ze_loaned_closure_miss_t
}

/// Move-cast a miss closure (pico `ze_closure_miss_move`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_move(
    closure: *mut ze_owned_closure_miss_t,
) -> *mut ze_moved_closure_miss_t {
    closure as *mut ze_moved_closure_miss_t
}

/// Take a moved miss closure (pico `ze_closure_miss_take`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_take(
    dst: *mut ze_owned_closure_miss_t,
    src: *mut ze_moved_closure_miss_t,
) {
    crate::abi::obj_move(dst.cast(), src.cast(), &crate::abi::CLOSURE);
}

/// Drop a moved miss closure (pico `ze_closure_miss_drop`), running its C
/// `drop(context)` exactly once.
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_drop(closure: *mut ze_moved_closure_miss_t) {
    let _ = crate::abi::closure_drop(closure.cast());
}

/// Invoke a miss closure directly (pico `ze_closure_miss_call`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_call(
    closure: *const ze_loaned_closure_miss_t,
    miss: *const ze_miss_t,
) {
    let _ = guarded(|| {
        if closure.is_null() {
            return Z_OK;
        }
        if let Some(call) = (*closure).call {
            call(miss, (*closure).context);
        }
        Z_OK
    });
}

// The miss closure's null, check, take and drop are every closure's bodies, which read its words
// where the block lays them.
crate::abi::closure_shares_the_block!(ze_owned_closure_miss_t);

// ---------------------------------------------------------------------------
// advanced publisher
// ---------------------------------------------------------------------------

/// pico `ze_advanced_publisher_heartbeat_mode_t` — a plain C enum, as wide as the target's C ABI
/// makes it (`crate::c_enum`).
pub type ze_advanced_publisher_heartbeat_mode_t = crate::c_enum::PicoEnum;
/// `ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE` = 0, also the DEFAULT.
pub const ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE: ze_advanced_publisher_heartbeat_mode_t = 0;
/// `ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC` = 1.
pub const ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC: ze_advanced_publisher_heartbeat_mode_t = 1;
/// `ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC` = 2.
pub const ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC: ze_advanced_publisher_heartbeat_mode_t = 2;

/// pico `ze_advanced_publisher_cache_options_t`
/// (`collections/advanced_cache.h:40-47`), 32 B measured.
#[repr(C)]
pub struct ze_advanced_publisher_cache_options_t {
    pub is_enabled: bool,
    pub max_samples: usize,
    pub congestion_control: crate::qos::z_congestion_control_t,
    pub priority: crate::qos::z_priority_t,
    pub is_express: bool,
    /// pico's own private field, carried for layout. Named `_liveliness`
    /// upstream and documented there as "not yet exposed in Zenoh".
    pub _liveliness: bool,
}

/// pico `ze_advanced_publisher_sample_miss_detection_options_t`, 16 B measured.
#[repr(C)]
pub struct ze_advanced_publisher_sample_miss_detection_options_t {
    pub is_enabled: bool,
    pub heartbeat_mode: ze_advanced_publisher_heartbeat_mode_t,
    pub heartbeat_period_ms: u64,
}

/// pico `ze_advanced_publisher_options_t` (`api/advanced_publisher.h:124-130`),
/// 88 B measured with `publisher_options@0 / cache@24 / sample_miss_detection@56
/// / publisher_detection@72 / publisher_detection_metadata@80`. With
/// `local-subscriber` the embedded options are 32 B, so 96 B with every later
/// field 8 B on.
///
/// `publisher_options` is the PLAIN publisher's own options type, not a second
/// spelling of its five fields: pico embeds a `z_publisher_options_t` and hands
/// it to `z_declare_publisher` (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `_Z_RETURN_IF_ERR(z_declare_publisher(zs, &pub->_val._publisher, keyexpr, &opt.publisher_options));`),
/// so the declaration that reads it is one function and the layout is one.
#[repr(C)]
pub struct ze_advanced_publisher_options_t {
    pub publisher_options: crate::pubsub::z_publisher_options_t,
    pub cache: ze_advanced_publisher_cache_options_t,
    pub sample_miss_detection: ze_advanced_publisher_sample_miss_detection_options_t,
    pub publisher_detection: bool,
    pub publisher_detection_metadata: *const z_loaned_keyexpr_t,
}

/// pico `ze_advanced_publisher_put_options_t`, 32 B measured (one embedded
/// `z_publisher_put_options_t`).
///
/// The embedded type is the plain publisher's own, not a second spelling of its
/// four fields. This struct used to list them itself, and in the wrong order:
/// `attachment` ahead of `timestamp`, where the header has `encoding`,
/// `timestamp`, `attachment`, `source_info`. A program that set the attachment
/// wrote it into the slot this side read as the timestamp, so the attachment was
/// never taken, and a program that set a timestamp had it read as an attachment.
/// Nothing saw it because nothing set either (upstream's example passes the
/// defaults), and the size assertion below holds for both orders. Embedding the
/// type is what makes the two layouts one.
#[repr(C)]
pub struct ze_advanced_publisher_put_options_t {
    pub put_options: crate::pubsub::z_publisher_put_options_t,
}

/// pico `ze_advanced_publisher_delete_options_t`, 16 B measured.
#[repr(C)]
pub struct ze_advanced_publisher_delete_options_t {
    pub timestamp: *mut c_void,
    pub source_info: *mut c_void,
}

/// What `ze_advanced_publisher_cache_options_t` holds at its default beside zeroes: enabled, one sample, the push side's levels
/// (`z_internal_congestion_control_default_push()`, DROP, not the request side's BLOCK).
const CACHE_SET: &[Preset] = &[
    preset!(ze_advanced_publisher_cache_options_t, is_enabled: bool = true),
    preset!(ze_advanced_publisher_cache_options_t, max_samples: usize = 1),
    preset!(ze_advanced_publisher_cache_options_t, congestion_control: crate::qos::z_congestion_control_t = crate::qos::Z_CONGESTION_CONTROL_DROP),
    preset!(ze_advanced_publisher_cache_options_t, priority: crate::qos::z_priority_t = crate::qos::Z_PRIORITY_DEFAULT),
];

/// The defaults [`ze_advanced_publisher_cache_options_default`] writes.
static CACHE_DEFAULTS: Defaults = Defaults::of::<ze_advanced_publisher_cache_options_t>(CACHE_SET);

/// Fill default cache options (pico `ze_advanced_publisher_cache_options_default`,
/// `src/api/advanced_publisher.c:101-108`). Note `is_enabled = true` HERE and
/// `false` in [`ze_advanced_publisher_options_default`] — upstream calls this
/// one and then overrides the flag, and a program that calls this directly
/// (upstream's `z_advanced_pub.c` does) gets the enabled form.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_cache_options_default(
    options: *mut ze_advanced_publisher_cache_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &CACHE_DEFAULTS) };
}

/// What `ze_advanced_publisher_sample_miss_detection_options_t` holds at its default beside zeroes: enabled, no heartbeat.
const SAMPLE_MISS_SET: &[Preset] = &[
    preset!(ze_advanced_publisher_sample_miss_detection_options_t, is_enabled: bool = true),
    preset!(ze_advanced_publisher_sample_miss_detection_options_t, heartbeat_mode: ze_advanced_publisher_heartbeat_mode_t = ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE),
];

/// The defaults [`ze_advanced_publisher_sample_miss_detection_options_default`] writes.
static SAMPLE_MISS_DEFAULTS: Defaults =
    Defaults::of::<ze_advanced_publisher_sample_miss_detection_options_t>(SAMPLE_MISS_SET);

/// Fill default sample-miss-detection options
/// (pico `..._sample_miss_detection_options_default`, `advanced_publisher.c:110-115`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_sample_miss_detection_options_default(
    options: *mut ze_advanced_publisher_sample_miss_detection_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &SAMPLE_MISS_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_options_default`] writes: each embedded block as its own
/// default writes it, then both sub-option blocks disabled.
static PUBLISHER_DEFAULTS: Defaults = Defaults {
    within: &[
        (
            core::mem::offset_of!(ze_advanced_publisher_options_t, publisher_options),
            crate::pubsub::PUBLISHER_SET,
        ),
        (
            core::mem::offset_of!(ze_advanced_publisher_options_t, cache),
            CACHE_SET,
        ),
        (
            core::mem::offset_of!(ze_advanced_publisher_options_t, sample_miss_detection),
            SAMPLE_MISS_SET,
        ),
    ],
    ..Defaults::of::<ze_advanced_publisher_options_t>(&[
        preset!(ze_advanced_publisher_options_t, cache.is_enabled: bool = false),
        preset!(ze_advanced_publisher_options_t, sample_miss_detection.is_enabled: bool = false),
    ])
};

/// Fill default advanced-publisher options
/// (pico `ze_advanced_publisher_options_default`, `advanced_publisher.c:117-125`).
///
/// Both sub-option blocks are filled by their own default and then have
/// `is_enabled` cleared — upstream's exact sequence, and the reason the two
/// defaults disagree with each other.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_options_default(
    options: *mut ze_advanced_publisher_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &PUBLISHER_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_put_options_default`] writes: its put options as their
/// own default writes them.
static PUT_DEFAULTS: Defaults = Defaults {
    within: &[(
        core::mem::offset_of!(ze_advanced_publisher_put_options_t, put_options),
        crate::pubsub::PUBLISHER_PUT_SET,
    )],
    ..Defaults::of::<ze_advanced_publisher_put_options_t>(&[])
};

/// Fill default advanced-publisher put options.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_put_options_default(
    options: *mut ze_advanced_publisher_put_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &PUT_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_delete_options_default`] writes: null stamps.
static DELETE_DEFAULTS: Defaults = Defaults::of::<ze_advanced_publisher_delete_options_t>(&[]);

/// Fill default advanced-publisher delete options.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete_options_default(
    options: *mut ze_advanced_publisher_delete_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &DELETE_DEFAULTS) };
}

/// The padding after the handle of an advanced publisher: to pico's 224 B on a 64-bit host, none
/// on a 32-bit one (`crate::abi::element_bytes`).
const PUBLISHER_PAD: usize = crate::abi::element_bytes(224) - core::mem::size_of::<*mut c_void>();

/// Owned advanced publisher (pico `ze_owned_advanced_publisher_t`, 224 B
/// measured on a 64-bit host). Handle in slot 0, zero-padded to pico's size.
#[repr(C)]
pub struct ze_owned_advanced_publisher_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [u8; PUBLISHER_PAD],
}

/// Loaned advanced publisher, same layout.
#[repr(C)]
pub struct ze_loaned_advanced_publisher_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [u8; PUBLISHER_PAD],
}

/// Moved advanced publisher.
#[repr(C)]
pub struct ze_moved_advanced_publisher_t {
    pub(crate) _this: ze_owned_advanced_publisher_t,
}

impl ze_owned_advanced_publisher_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [0u8; PUBLISHER_PAD],
        }
    }
}

/// Behind a `ze_owned_advanced_publisher_t` handle: a plain publisher and the option block beside
/// it ([`Block`]), as pico's advanced publisher is its plain publisher plus options. It lies in a
/// place of its session's ([`AdvPubPlace`]), which keeps past it what its cache's queryable reads,
/// and whose lender holds the session's engine
/// (`crate::object_slot::entity_engine`), which every door hands the block; its undeclare
/// retracts the block's parts in pico's order ([`free_advanced_publisher`]), so an implicit
/// `z_drop` and an explicit `ze_undeclare_advanced_publisher` take the identical path.
pub(crate) struct AdvPubState {
    /// The session's engine on the tokio engine, whose places are its pools' and hold none.
    #[cfg(feature = "engine-tokio")]
    shared: EngineHold,
    publisher: crate::pubsub::PlainPublisher,
    block: Block,
}

impl AdvPubState {
    /// The publisher and its block, for a test that declared them as the door does.
    #[cfg(all(test, feature = "engine-tokio"))]
    pub(crate) fn parts(&self) -> (&crate::pubsub::PlainPublisher, &Block) {
        (&self.publisher, &self.block)
    }
}

/// An advanced publisher's place: its state, which its owner lets go of, and what its cache's
/// queryable reads past it ([`AdvPubKept`]); the last of the owner and the queryable's keep gives
/// the place back.
pub(crate) type AdvPubPlace = crate::object_slot::Answering<AdvPubState, AdvPubKept>;

/// An advanced publisher reaches its session's engine through its place, whose lender keeps the one
/// count.
impl crate::object_slot::SessionEntity for AdvPubState {
    #[cfg(not(feature = "engine-tokio"))]
    type Placed = AdvPubPlace;

    #[cfg(feature = "engine-tokio")]
    fn kept_engine(&self) -> &EngineHold {
        &self.shared
    }
}

/// Retract the advanced publisher at `state` in pico's order and let go of its place, which goes
/// back now, or with its cache's queryable when a query of it is under way.
///
/// # Safety
/// `state` is a live state handle, let go of once.
pub(crate) unsafe fn free_advanced_publisher(state: *mut AdvPubState) {
    // SAFETY: the caller's.
    let engine = unsafe { crate::object_slot::entity_engine(state) };
    // SAFETY: the caller's: the block and the publisher are fields of their own, apart from the
    // engine's count.
    unsafe {
        (*core::ptr::addr_of_mut!((*state).block))
            .retract(&*core::ptr::addr_of!((*state).publisher), engine);
        crate::object_slot::retire_entity::<AdvPubState, AdvPubKept>(state);
    }
}

/// The block one C `ze_advanced_publisher_options_t` asks for.
///
/// `sample_miss_detection.is_enabled` selects the SEQUENCING mode, which is the
/// one mapping worth stating: pico adds sequence numbers only when miss
/// detection is on, and without them a subscriber has no way to notice a gap —
/// so enabling detection and leaving the sequencing at timestamp would build a
/// publisher whose subscribers can never miss anything.
unsafe fn advanced_publisher_options<'a>(
    options: *const ze_advanced_publisher_options_t,
) -> BlockOptions<'a> {
    // pico's own default has cache + miss detection + detection all OFF.
    let mut out = BlockOptions {
        sequencing: Sequencing::None,
        cache: None,
        detection: false,
        heartbeat: None,
        metadata: None,
        // The options state no set; the door gives the one its session's config gives the key.
        links: wz_session_core::link_restriction::LinkRestriction::Any,
        // The options state no reading; the door gives the one its session's policy gives.
        time_grammar: false,
        // The options state no gate; the door gives the one its session holds.
        key_gate: wz_session_core::session_init_params::OutboundKeyGate::AsHeld,
    };
    // R2485 — NONE is what a publisher with neither switch gets, and pico spells
    // that rule in one place: `vendor/zenoh-pico/src/api/advanced_publisher.c` @
    // `pub->_val._sequencing = _ZE_ADVANCED_PUBLISHER_SEQUENCING_NONE;` is the
    // else of a miss-detection / cache / else chain. wz seeded `Timestamp` here,
    // which nothing could observe until R2485 gave `Timestamp` a declare-time
    // precondition -- both values render the `uhlc` discriminator and mint no
    // seqnum, so the divergence was real and inert at the same time.
    if options.is_null() {
        return out;
    }
    if (*options).cache.is_enabled {
        // R2596 — the three reply-QoS fields are READ now, through PICO's own
        // converters: its `Z_CONGESTION_CONTROL_BLOCK` is 1 where zenoh-c's is
        // 0, so the sibling ABI's mapping would invert the meaning. pico
        // applies these per reply itself
        // (`vendor/zenoh-pico/src/collections/advanced_cache.c`), and until now
        // wz read none of them.
        out.cache = Some(CacheConfig {
            max_samples: (*options).cache.max_samples.max(1),
            replies_config: RepliesConfig {
                priority: crate::qos::priority_from_pico((*options).cache.priority),
                congestion_control: crate::qos::congestion_from_pico(
                    (*options).cache.congestion_control,
                ),
                is_express: (*options).cache.is_express,
            },
        });
    }
    if (*options).sample_miss_detection.is_enabled {
        out.sequencing = Sequencing::SequenceNumber;
        let period_ms = (*options).sample_miss_detection.heartbeat_period_ms;
        if period_ms > 0 {
            out.heartbeat = match (*options).sample_miss_detection.heartbeat_mode {
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC => Some((period_ms, false)),
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC => Some((period_ms, true)),
                _ => None,
            };
        }
    } else if (*options).cache.is_enabled {
        // R2485 — the middle arm of pico's chain: a cache without miss detection
        // selects Timestamp. `else if` and not a second `if`, because pico's own
        // chain lets miss detection win.
        out.sequencing = Sequencing::Timestamp;
    }
    out.detection = (*options).publisher_detection;
    // The metadata pico appends to the detection token's key in place of the `_`
    // chunk (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    // `// suffix = KE_ADV_PREFIX / KE_PUB / ZID / [ EID | KE_UHLC ] / [ meta | KE_EMPTY]`).
    // A NULL key is none, which `keyexpr_str` reports as `None`.
    out.metadata = keyexpr_str((*options).publisher_detection_metadata);
    out
}

/// Declare an advanced publisher of `options` on `keyexpr` in the place `slot` holds, as zenoh-pico
/// declares one: what can be refused without a declaration first; then the publisher, declared
/// before the place is written, so a refused declaration leaves the place unwritten and the slot
/// gives it back (refused: an `@adv` key no peer could take is the caller's key,
/// `Z_EINVAL` where the session's outbound key gate judges keys; a ring of cached samples with no
/// room for a record, the full room's code, `Z_ERR_SYSTEM_OUT_OF_MEMORY`; a declaration refused, `Z_ERR_GENERIC`); then the rest of the
/// block where it lies, as its cache's queryable and its heartbeat's job keep the place. Refused
/// part way, what stood is retracted and the place let go of. Answers the state, bound where it
/// lies.
///
/// # Safety
/// `slot` is a place of `session`'s, which the caller holds for the call.
// Out of line: one sequence over the options, apart from the door's checks of its arguments.
#[inline(never)]
pub(crate) unsafe fn declare_advanced_in(
    slot: crate::object_slot::Slot<AdvPubPlace>,
    session: PicoSession<'_>,
    keyexpr: &str,
    declared: crate::pubsub::PublisherQos,
    options: &BlockOptions<'_>,
    clocks: crate::advanced_block::SessionClocks,
    storage: Option<crate::history_storage::HistoryStorage>,
) -> Result<*mut AdvPubState, ZResult> {
    let mut adv_keyexpr = crate::advanced_block::AdvKey::new();
    let (publisher, block, cache) = Block::begin(
        session,
        keyexpr,
        declared,
        options,
        clocks,
        storage,
        &mut adv_keyexpr,
    )?;
    let write_state = |at: NonNull<AdvPubState>| {
        // SAFETY: the place `write_at` hands is valid for writes of the state and holds none.
        unsafe {
            at.as_ptr().write(AdvPubState {
                #[cfg(feature = "engine-tokio")]
                shared: EngineHold::clone(session.engine),
                publisher,
                block,
            })
        }
    };
    let write_kept = |at: NonNull<AdvPubKept>| {
        // SAFETY: as above, for what the place keeps past the state.
        unsafe { at.as_ptr().write(AdvPubKept::default()) }
    };
    // SAFETY: the slot hands a place valid for writes of an `AdvPubPlace`, holding none; the two
    // writers write its state and what it keeps whole.
    let state = unsafe {
        slot.fill_in_place(|at| {
            crate::object_slot::Answering::write_at(at, write_state, write_kept)
        })
    }
    .cast::<AdvPubState>();
    // SAFETY: `state` was filled just above and its owner holds it; the block and the publisher
    // are fields of their own.
    let rest = unsafe {
        (*core::ptr::addr_of_mut!((*state).block)).declare_rest(
            session,
            &*core::ptr::addr_of!((*state).publisher),
            adv_keyexpr.prefix(),
            cache,
            options,
            state,
        )
    };
    if let Err(code) = rest {
        // SAFETY: the state is live, and let go of once, here.
        unsafe { free_advanced_publisher(state) };
        return Err(code);
    }
    Ok(state)
}

/// Declare an advanced publisher (pico `ze_declare_advanced_publisher`).
#[no_mangle]
pub unsafe extern "C" fn ze_declare_advanced_publisher(
    zs: *const z_loaned_session_t,
    pub_: *mut ze_owned_advanced_publisher_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *const ze_advanced_publisher_options_t,
) -> ZResult {
    guarded(|| declare_advanced_publisher(zs, pub_, keyexpr, options, None))
}

/// The body of every door that declares an advanced publisher: pico's, and the one whose cache
/// keeps its samples in bytes the program lends (`storage`, given back on every refusal and once
/// the publisher is undeclared; refused with `Z_EINVAL` when the options ask for no cache).
///
/// # Safety
/// The doors' arguments, as `ze_declare_advanced_publisher` takes them.
pub(crate) unsafe fn declare_advanced_publisher(
    zs: *const z_loaned_session_t,
    pub_: *mut ze_owned_advanced_publisher_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *const ze_advanced_publisher_options_t,
    storage: Option<crate::history_storage::HistoryStorage>,
) -> ZResult {
    {
        if pub_.is_null() {
            return Z_ERR_NULL;
        }
        *pub_ = ze_owned_advanced_publisher_t::null_value();
        let Some(handle) = session_handle(zs) else {
            return Z_ERR_NULL;
        };
        let Some(ke) = keyexpr_str(keyexpr) else {
            return Z_EINVAL;
        };
        // pico validates this before declaring anything, and so must wz: a
        // heartbeat mode with a zero period is a publisher that would beacon in
        // a tight loop (`advanced_publisher.c:234-238`).
        if !options.is_null()
            && (*options).sample_miss_detection.is_enabled
            && (*options).sample_miss_detection.heartbeat_mode
                != ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE
            && (*options).sample_miss_detection.heartbeat_period_ms == 0
        {
            return Z_EINVAL;
        }
        // What the publisher inside is declared with: the embedded plain
        // options, read by the one function that reads them for a plain
        // publisher, and consumed at the point pico's `z_declare_publisher`
        // consumes them (after the validation above, before anything can fail).
        let declared = crate::pubsub::PublisherQos::declared_by(if options.is_null() {
            core::ptr::null()
        } else {
            &(*options).publisher_options
        });
        // The same outbound gate every declare in this crate hoists, so a key
        // no peer could take is refused with the code a plain publisher gives
        // it before anything is declared.
        if let Err(code) = crate::keyexpr::outbound_key(ke, handle.ext.key_gate()) {
            return code;
        }
        let session = PicoSession::of(handle);
        // The publisher lies in a place of its session's, taken before anything is declared, so a
        // session with every place held refuses it and declares nothing, as pico answers a
        // publisher its heap cannot hold.
        let Some(slot) = crate::object_slot::Slot::<AdvPubPlace>::take_entity(
            session.engine,
            crate::object_slot::Kind::AdvancedPublisher,
        ) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        // The cache reads a query's `_time` as its session's policy says.
        let block_options = BlockOptions {
            time_grammar: handle.ext.time_grammar,
            key_gate: handle.ext.key_gate(),
            ..advanced_publisher_options(options)
        };
        // The set its session's config gives the publisher's key, which every part of it takes.
        #[cfg(feature = "entity-link-table")]
        let block_options = BlockOptions {
            links: handle
                .ext
                .entity_links
                .entity_set(ke, wz_session_core::link_restriction::LinkRestriction::Any),
            ..block_options
        };
        match declare_advanced_in(
            slot,
            session,
            ke,
            declared,
            &block_options,
            crate::advanced_block::SessionClocks {
                clock: handle.ext.clock.clone(),
                time: handle.ext.time.clone(),
            },
            storage,
        ) {
            Ok(state) => {
                (*pub_).handle = state.cast::<c_void>();
                Z_OK
            }
            Err(code) => code,
        }
    }
}

/// What lets go of a live advanced publisher's handle, its family's drop
/// ([`free_advanced_publisher`]).
///
/// # Safety
/// `handle` is a live advanced publisher's state, let go of once.
unsafe fn drop_advanced_publisher(handle: *mut c_void) {
    free_advanced_publisher(handle.cast::<AdvPubState>());
}

crate::abi::impl_handle_ownership7!(
    ze_owned_advanced_publisher_t,
    ze_loaned_advanced_publisher_t,
    ze_moved_advanced_publisher_t,
    drop_advanced_publisher,
    ze_internal_advanced_publisher_null,
    ze_internal_advanced_publisher_check,
    ze_advanced_publisher_loan,
    ze_advanced_publisher_loan_mut,
    ze_advanced_publisher_move,
    ze_advanced_publisher_take,
    ze_advanced_publisher_drop
);

crate::abi::retire_doors! {
    /// Retract an advanced publisher (pico `ze_undeclare_advanced_publisher`): its family's drop,
    /// answering `Z_OK` for a live one and `Z_ERR_ENTITY_UNKNOWN` for a gravestone as pico's does
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `if (pub == NULL || !_ze_advanced_publisher_check(pub)) {`).
    ze_undeclare_advanced_publisher(ze_moved_advanced_publisher_t => ze_owned_advanced_publisher_t)
        -> ZResult;
}

/// Publish through an advanced publisher (pico `ze_advanced_publisher_put`).
/// Consumes the moved payload on EVERY path, as pico does.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_put(
    pub_: *const ze_loaned_advanced_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *mut ze_advanced_publisher_put_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved payload, attachment and encoding FIRST, so every
        // early return below still honours the C side's ownership transfer.
        let buf = crate::pubsub::take_moved_bytes(payload);
        // The moved attachment and encoding are held here for as long as the put reads them and
        // lent to it, as a plain put's are: the put copies them only into its cache's record.
        let mut attachment = None;
        let mut encoding = None;
        if !options.is_null() {
            let embedded = &(*options).put_options;
            attachment = crate::pubsub::read_moved_bytes(embedded.attachment);
            encoding = crate::encoding::take_moved_encoding(embedded.encoding);
            // The timestamp and the source info are NOT read: pico overwrites
            // both with the publisher's own sequencing before it sends
            // (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
            // `opt.put_options.timestamp = &timestamp;`), so a caller's value
            // never reaches the wire there and must not here.
        }
        let buf = match buf {
            Ok(Some(buf)) => buf,
            Ok(None) => return Z_ERR_NULL,
            Err(no_room) => return no_room.code(),
        };
        let Some(state) =
            crate::abi::handle_at::<ze_loaned_advanced_publisher_t, AdvPubState>(pub_)
        else {
            return Z_ERR_NULL;
        };
        // A live loaned publisher names a live state in its place, whose lender holds the engine.
        let engine = crate::object_slot::entity_engine(state);
        let state = &*state;
        advanced_publish_code(state.block.publish(
            &state.publisher,
            engine,
            &buf,
            encoding.as_ref().map(|encoding| encoding.view()),
            attachment.as_ref().map(|attachment| attachment.as_slice()),
            wz_session_core::sample::SampleKind::Put,
        ))
    })
}

/// What an advanced put or delete answers for what the publisher did with the sample.
///
/// `Z_OK` when the write filter held the sample back as well as when it went out: the publisher
/// answers for the put, not for a recipient. A sample refused for want of a time answers
/// `Z_ERR_TIMESTAMP_GENERATION_FAILED`, the code pico's put returns when its `z_timestamp_new`
/// fails (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(z_timestamp_new(timestamp, &sess_rc), _z_session_rc_drop(&sess_rc));`):
/// a session with no time left, and the `trusted-only` policy withholding an untrusted clock's
/// stamp, which pico has no policy for and whose sample is as unmade. A sample the queue profile
/// dropped behind a held conduit answers pico's failed send, as a plain put does, and so does one
/// whose link took nothing within its deadline on a session that was kept. A sample whose
/// record is longer than the session's ring of cached samples answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY`,
/// as every fixed room of this ABI does when it is full: pico's cache would have copied it to the
/// heap, and the ring has no room for it.
fn advanced_publish_code(sent: Result<(), PublishError>) -> ZResult {
    match sent {
        Ok(()) => Z_OK,
        Err(PublishError::TimestampExhausted | PublishError::ClockUntrusted) => {
            Z_ERR_TIMESTAMP_GENERATION_FAILED
        }
        Err(PublishError::HeldConduit | PublishError::Expired) => Z_ERR_TRANSPORT_TX_FAILED,
        Err(PublishError::ExceedsCacheRoom) => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        Err(_) => Z_ERR_GENERIC,
    }
}

// ---------------------------------------------------------------------------
// advanced subscriber
// ---------------------------------------------------------------------------

/// pico `ze_advanced_subscriber_history_options_t`, 24 B measured.
#[repr(C)]
pub struct ze_advanced_subscriber_history_options_t {
    pub is_enabled: bool,
    pub detect_late_publishers: bool,
    pub max_samples: usize,
    pub max_age_ms: u64,
}

/// pico `ze_advanced_subscriber_last_sample_miss_detection_options_t`, 16 B.
#[repr(C)]
pub struct ze_advanced_subscriber_last_sample_miss_detection_options_t {
    pub is_enabled: bool,
    pub periodic_queries_period_ms: u64,
}

/// pico `ze_advanced_subscriber_recovery_options_t`, 24 B measured.
#[repr(C)]
pub struct ze_advanced_subscriber_recovery_options_t {
    pub is_enabled: bool,
    pub last_sample_miss_detection: ze_advanced_subscriber_last_sample_miss_detection_options_t,
}

/// pico `ze_advanced_subscriber_options_t` (`api/advanced_subscriber.h:247-254`),
/// 80 B measured with `subscriber_options@0 / history@8 / recovery@32 /
/// query_timeout_ms@56 / subscriber_detection@64 / metadata@72`.
#[repr(C)]
pub struct ze_advanced_subscriber_options_t {
    /// `z_subscriber_options_t` is `{ uint8_t __dummy; }` in a default pico
    /// build — 1 byte, then padding to the next field's alignment.
    pub subscriber_options: u8,
    pub history: ze_advanced_subscriber_history_options_t,
    pub recovery: ze_advanced_subscriber_recovery_options_t,
    pub query_timeout_ms: u64,
    pub subscriber_detection: bool,
    pub subscriber_detection_metadata: *const z_loaned_keyexpr_t,
}

/// What `ze_advanced_subscriber_history_options_t` holds at its default beside zeroes: enabled.
const HISTORY_SET: &[Preset] =
    &[preset!(ze_advanced_subscriber_history_options_t, is_enabled: bool = true)];

/// The defaults [`ze_advanced_subscriber_history_options_default`] writes.
static HISTORY_DEFAULTS: Defaults =
    Defaults::of::<ze_advanced_subscriber_history_options_t>(HISTORY_SET);

/// Fill default history options (pico
/// `ze_advanced_subscriber_history_options_default`, `advanced_subscriber.c:1956`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_history_options_default(
    options: *mut ze_advanced_subscriber_history_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &HISTORY_DEFAULTS) };
}

/// What `ze_advanced_subscriber_last_sample_miss_detection_options_t` holds at its default beside zeroes: enabled.
const LAST_SAMPLE_MISS_SET: &[Preset] = &[
    preset!(ze_advanced_subscriber_last_sample_miss_detection_options_t, is_enabled: bool = true),
];

/// The defaults [`ze_advanced_subscriber_last_sample_miss_detection_options_default`] writes.
static LAST_SAMPLE_MISS_DEFAULTS: Defaults = Defaults::of::<
    ze_advanced_subscriber_last_sample_miss_detection_options_t,
>(LAST_SAMPLE_MISS_SET);

/// Fill default last-sample-miss-detection options
/// (`advanced_subscriber.c:1963-1966`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_last_sample_miss_detection_options_default(
    options: *mut ze_advanced_subscriber_last_sample_miss_detection_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &LAST_SAMPLE_MISS_DEFAULTS) };
}

/// What `ze_advanced_subscriber_recovery_options_t` holds at its default over its last-sample block's own default: enabled, and
/// the last-sample block disabled.
const RECOVERY_SET: &[Preset] = &[
    preset!(ze_advanced_subscriber_recovery_options_t, is_enabled: bool = true),
    preset!(ze_advanced_subscriber_recovery_options_t, last_sample_miss_detection.is_enabled: bool = false),
];

/// The defaults [`ze_advanced_subscriber_recovery_options_default`] writes.
static RECOVERY_DEFAULTS: Defaults = Defaults {
    within: &[(
        core::mem::offset_of!(
            ze_advanced_subscriber_recovery_options_t,
            last_sample_miss_detection
        ),
        LAST_SAMPLE_MISS_SET,
    )],
    ..Defaults::of::<ze_advanced_subscriber_recovery_options_t>(RECOVERY_SET)
};

/// Fill default recovery options (`advanced_subscriber.c:1968-1972`). Note the
/// same fill-then-clear shape the publisher options use: the nested
/// last-sample block is defaulted ENABLED and then cleared.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_recovery_options_default(
    options: *mut ze_advanced_subscriber_recovery_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &RECOVERY_DEFAULTS) };
}

/// The defaults [`ze_advanced_subscriber_options_default`] writes: each embedded block as its own
/// default writes it, then the history and the recovery disabled.
static SUBSCRIBER_DEFAULTS: Defaults = Defaults {
    within: &[
        (
            core::mem::offset_of!(ze_advanced_subscriber_options_t, history),
            HISTORY_SET,
        ),
        (
            core::mem::offset_of!(
                ze_advanced_subscriber_options_t,
                recovery.last_sample_miss_detection
            ),
            LAST_SAMPLE_MISS_SET,
        ),
        (
            core::mem::offset_of!(ze_advanced_subscriber_options_t, recovery),
            RECOVERY_SET,
        ),
    ],
    ..Defaults::of::<ze_advanced_subscriber_options_t>(&[
        preset!(ze_advanced_subscriber_options_t, history.is_enabled: bool = false),
        preset!(ze_advanced_subscriber_options_t, recovery.is_enabled: bool = false),
    ])
};

/// Fill default advanced-subscriber options (`advanced_subscriber.c:1975-1987`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_options_default(
    options: *mut ze_advanced_subscriber_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &SUBSCRIBER_DEFAULTS) };
}

#[cfg(test)]
mod option_default_tests {
    use super::*;
    use crate::option_defaults::defaulted;
    use crate::option_fields::zeroed_with;
    use crate::qos::{Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DEFAULT};

    /// Each advanced door's default is written by its own row through the one writer, as pico's
    /// doors write it: an embedded block as its own default, then what the outer struct clears
    /// over it. Turned red by a default door that writes its struct itself or by another door's
    /// row, an embedded set laid at another block's offset, or an outer set laid before it.
    #[test]
    fn each_advanced_default_is_written_by_its_row() {
        let cache = |want: &mut ze_advanced_publisher_cache_options_t| {
            want.is_enabled = true;
            want.max_samples = 1;
            want.congestion_control = Z_CONGESTION_CONTROL_DROP;
            want.priority = Z_PRIORITY_DEFAULT;
        };
        let miss = |want: &mut ze_advanced_publisher_sample_miss_detection_options_t| {
            want.is_enabled = true;
            want.heartbeat_mode = ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE;
        };
        let history = |want: &mut ze_advanced_subscriber_history_options_t| {
            want.is_enabled = true;
        };
        let last = |want: &mut ze_advanced_subscriber_last_sample_miss_detection_options_t| {
            want.is_enabled = true;
        };
        let recovery = |want: &mut ze_advanced_subscriber_recovery_options_t| {
            want.is_enabled = true;
        };
        // SAFETY: each door fills a struct of its own type; each expected value is a zeroed
        // struct given pico's defaults by name.
        unsafe {
            let got = defaulted(&CACHE_DEFAULTS, |at| {
                ze_advanced_publisher_cache_options_default(at.cast());
            });
            assert_eq!(got, zeroed_with(cache), "an enabled cache of one sample");

            let got = defaulted(&SAMPLE_MISS_DEFAULTS, |at| {
                ze_advanced_publisher_sample_miss_detection_options_default(at.cast());
            });
            assert_eq!(
                got,
                zeroed_with(miss),
                "an enabled detection with no heartbeat"
            );

            let want = zeroed_with(|want: &mut ze_advanced_publisher_options_t| {
                want.publisher_options.congestion_control = Z_CONGESTION_CONTROL_DROP;
                want.publisher_options.priority = Z_PRIORITY_DEFAULT;
                #[cfg(feature = "unstable-api")]
                {
                    want.publisher_options.reliability = crate::pubsub::Z_RELIABILITY_RELIABLE;
                }
                #[cfg(feature = "local-subscriber")]
                {
                    want.publisher_options.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
                cache(&mut want.cache);
                want.cache.is_enabled = false;
                miss(&mut want.sample_miss_detection);
                want.sample_miss_detection.is_enabled = false;
            });
            let got = defaulted(&PUBLISHER_DEFAULTS, |at| {
                ze_advanced_publisher_options_default(at.cast());
            });
            assert_eq!(got, want, "the blocks as their defaults, disabled");

            let zero = |bytes: std::vec::Vec<u8>| bytes.iter().all(|byte| *byte == 0);
            assert!(zero(defaulted(&PUT_DEFAULTS, |at| {
                ze_advanced_publisher_put_options_default(at.cast());
            })));
            assert!(zero(defaulted(&DELETE_DEFAULTS, |at| {
                ze_advanced_publisher_delete_options_default(at.cast());
            })));

            let got = defaulted(&HISTORY_DEFAULTS, |at| {
                ze_advanced_subscriber_history_options_default(at.cast());
            });
            assert_eq!(got, zeroed_with(history), "an enabled history");

            let got = defaulted(&LAST_SAMPLE_MISS_DEFAULTS, |at| {
                ze_advanced_subscriber_last_sample_miss_detection_options_default(at.cast());
            });
            assert_eq!(got, zeroed_with(last), "an enabled last-sample detection");

            let got = defaulted(&RECOVERY_DEFAULTS, |at| {
                ze_advanced_subscriber_recovery_options_default(at.cast());
            });
            assert_eq!(
                got,
                zeroed_with(recovery),
                "enabled, its last-sample block cleared"
            );

            let want = zeroed_with(|want: &mut ze_advanced_subscriber_options_t| {
                history(&mut want.history);
                want.history.is_enabled = false;
                recovery(&mut want.recovery);
                want.recovery.is_enabled = false;
            });
            let got = defaulted(&SUBSCRIBER_DEFAULTS, |at| {
                ze_advanced_subscriber_options_default(at.cast());
            });
            assert_eq!(got, want, "every block disabled");
        }
    }
}

/// The padding after the handle of an advanced subscriber: to pico's 152 B on a 64-bit host, none
/// on a 32-bit one (`crate::abi::element_bytes`).
const SUBSCRIBER_PAD: usize = crate::abi::element_bytes(152) - core::mem::size_of::<*mut c_void>();

/// Owned advanced subscriber (pico `ze_owned_advanced_subscriber_t`, 152 B
/// measured on a 64-bit host).
#[repr(C)]
pub struct ze_owned_advanced_subscriber_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [u8; SUBSCRIBER_PAD],
}

/// Loaned advanced subscriber, same layout.
#[repr(C)]
pub struct ze_loaned_advanced_subscriber_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [u8; SUBSCRIBER_PAD],
}

/// Moved advanced subscriber.
#[repr(C)]
pub struct ze_moved_advanced_subscriber_t {
    pub(crate) _this: ze_owned_advanced_subscriber_t,
}

impl ze_owned_advanced_subscriber_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [0u8; SUBSCRIBER_PAD],
        }
    }
}

/// Behind a `ze_owned_advanced_subscriber_t` handle, in a place of its session's
/// ([`AdvSubPlace`]).
pub(crate) struct AdvSubState {
    /// The subscriber the engine hosts, declared in this place ([`EngineSubscriber::declare_in`])
    /// and written for every state a handle names: a state whose declaration is refused is retired
    /// before any handle names it. Its owner's release drops it, which retracts everything it
    /// declared in the order the runtime's own subscriber does; a background subscriber is read
    /// out to run on with its entities standing. Hosted on the engine as the build names it, so a
    /// build of one engine makes no table of the session's operations for it.
    subscriber: core::mem::MaybeUninit<EngineSubscriber<EngineHold>>,
    /// R311y559 — as `AdvPubState`, for `ze_advanced_subscriber_keyexpr`: a borrow of the key the
    /// subscriber keeps, which no copy of this state's doubles.
    loaned_keyexpr: crate::abi::z_loaned_keyexpr_t,
    /// The count of the session the subscriber was declared on, which a background detection
    /// holds open as a background subscriber's closure does; read only while the session is open.
    /// `None` for a state made with no session (a face-less test subscriber).
    session: Option<crate::ffi::CountIn>,
}

/// An advanced subscriber's place: its state, which its owner lets go of, and what the host reads
/// past it ([`AdvSubKept`]); the last of the owner and the hold of the host's part
/// gives the place back (`crate::object_slot::Answering`).
pub(crate) type AdvSubPlace = crate::object_slot::Answering<AdvSubState, AdvSubKept>;

/// The C sample closure an advanced subscriber's host calls where its place keeps it, and for a
/// background subscriber a hold on its session's count, so the session's close waits for the
/// closure as pico's does (`_z_sync_group_wait`). Let go of in that order, when the host lets go
/// of the sample callback ([`let_go_adv_sample`]).
pub(crate) struct SampleKept {
    closure: CClosure,
    // Held for its drop, which lets the session's count go after the closure; never read.
    _session: Option<crate::ffi::HeldIn>,
}

impl SampleKept {
    /// `closure`, kept with `session`, the hold of a background subscriber's session.
    fn new(closure: CClosure, session: Option<crate::ffi::HeldIn>) -> Self {
        Self {
            closure,
            _session: session,
        }
    }
}

/// What an advanced subscriber's place keeps past its state for the host: the C sample closure
/// the host calls, with the hold on a background subscriber's session, taken out when the host
/// lets go of it; and the part the host's callbacks, gets and jobs share, made here and the
/// engine's from the subscription's column on, with the one hold of the place it takes, which the
/// engine's let-go of the column gives back ([`give_back_core`]).
///
/// The session the place lies in holds the miss listeners' rows, which the host's listener and each
/// owned listener's handle reach after the owner let go, each holding the place while it does (the
/// host's part its hold, a handle a keep): on the cooperative engine through the one count the
/// place's lender keeps ([`place_engine`]); on the tokio engine, whose places are its pools' and
/// keep no engine, through a count kept here, written with the part and ended with the place
/// ([`end_kept`]).
// `repr(C)`, the core last: the core is the subscriber's part, which holds the room of its key,
// so every field before it lies at the same offset whatever the build's capacities (R4800).
#[repr(C)]
pub(crate) struct AdvSubKept {
    sample: SampleKept,
    /// The hold of the place the part made in `core` takes, written before the part is made and
    /// let go of as the part's place goes back ([`give_back_core`]).
    core_hold: core::mem::MaybeUninit<crate::ffi::HeldIn>,
    /// What gives back the bytes the program lent the part to hold samples back in
    /// (`zext_declare_advanced_subscriber`), run as the part's place goes back, before its hold
    /// ([`give_back_core`]); none for a part that holds them in its own span.
    storage: Option<crate::history_storage::GiveBack>,
    /// The samples the subscriber lost that no miss listener could be told of, which its part
    /// counts here and `zext_advanced_subscriber_get_losses` reads: kept with the place, so it is read
    /// through the loaned subscriber whatever the engine does with the part.
    losses: AtomicU64,
    #[cfg(feature = "engine-tokio")]
    engine: EngineHold,
    core: SubscriberCore<EngineHold>,
}

impl AdvSubKept {
    /// `sample` kept with `engine`, with nothing lodged and no hold for it, written in `at`, where
    /// it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for it, and holds none.
    unsafe fn write_in(
        at: NonNull<Self>,
        sample: SampleKept,
        #[cfg(feature = "engine-tokio")] engine: EngineHold,
    ) {
        let at = at.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // it is inside the place.
        unsafe {
            core::ptr::addr_of_mut!((*at).sample).write(sample);
            core::ptr::addr_of_mut!((*at).core).write(SubscriberCore::vacant());
            core::ptr::addr_of_mut!((*at).core_hold).write(core::mem::MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*at).storage).write(None);
            core::ptr::addr_of_mut!((*at).losses).write(AtomicU64::new(0));
            #[cfg(feature = "engine-tokio")]
            core::ptr::addr_of_mut!((*at).engine).write(engine);
        }
        // Every field is named here, so a field added and not written above fails to compile.
        let _every_field_written = |kept: &Self| {
            let Self {
                sample: _,
                core: _,
                core_hold: _,
                storage: _,
                losses: _,
                #[cfg(feature = "engine-tokio")]
                    engine: _,
            } = kept;
        };
    }
}

// The tokio engine's count is the one part its holders reach apart, none of them knowing it goes
// last; every other part is taken out by what holds it.
#[cfg(feature = "engine-tokio")]
impl crate::object_slot::KeptPast for AdvSubKept {
    const END: Option<unsafe fn(*mut Self)> = Some(end_kept);
}

// Every part is taken out by what holds it, and the engine is the lender's.
#[cfg(not(feature = "engine-tokio"))]
impl crate::object_slot::KeptPast for AdvSubKept {}

/// An advanced subscriber reaches its session's engine through its place, whose lender keeps the
/// one count, its owner's and every holder's after it alike.
#[cfg(not(feature = "engine-tokio"))]
impl crate::object_slot::SessionEntity for AdvSubState {
    type Placed = AdvSubPlace;
}

/// The engine of the session of the advanced subscriber whose place `state` begins, which stands
/// while the place does: the lender's on the cooperative engine.
///
/// # Safety
/// `state` begins an [`AdvSubPlace`], which stands for `'a`.
#[cfg(not(feature = "engine-tokio"))]
unsafe fn place_engine<'a>(state: *const AdvSubState) -> &'a EngineHold {
    // SAFETY: the caller's: the place's lender holds the engine until the place goes back.
    unsafe { crate::object_slot::entity_engine(state) }
}

/// The engine the kept part of the place keeps, on the tokio engine.
///
/// # Safety
/// As the cooperative form's.
#[cfg(feature = "engine-tokio")]
unsafe fn place_engine<'a>(state: *const AdvSubState) -> &'a EngineHold {
    // SAFETY: the caller's: the engine was written with the place's kept part and is let go of
    // only as the place goes back (`end_kept`); it is read through a shared borrow.
    unsafe {
        &*core::ptr::addr_of!(
            (*crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(state)).engine
        )
    }
}

/// The place of an advanced subscriber goes back: the engine its kept part holds is let go of
/// where it lies, after the subscriber's listener rows all went (its undeclare retracted every row
/// it owns, and each handle's undeclare found its row gone or retracted it).
///
/// # Safety
/// `kept` is the kept part of an advanced subscriber's place going back, which nothing reads
/// again; called once.
#[cfg(feature = "engine-tokio")]
unsafe fn end_kept(kept: *mut AdvSubKept) {
    // SAFETY: the caller's: the engine was written with the part (`AdvSubKept::write_in`) and is
    // dropped once, here, where it was written.
    unsafe { core::ptr::drop_in_place(core::ptr::addr_of_mut!((*kept).engine)) };
}

/// The listener rows of the session of the advanced subscriber whose place `state` begins, held
/// by the engine its place reaches ([`place_engine`]), so they are reached after the state's owner
/// let go, while the place stands. `None` from an engine that holds none, whose session declares no listener.
///
/// # Safety
/// `state` begins an [`AdvSubPlace`], which stands for `'a`: its owner holds it, or a hold or a
/// keep counted in it does.
unsafe fn listener_rows<'a>(state: *const AdvSubState) -> Option<&'a ExtListenerRows> {
    // SAFETY: the caller's.
    let engine = unsafe { place_engine(state) };
    wz_capi_port::SessionEngine::ext_listeners(EngineHold::as_ref(engine))
}

/// The word the listener rows name the advanced subscriber whose state is `state` by: its
/// subscription's, so the subscriber's hand-outs call them and its undeclare retracts them; none
/// once the subscription is retracted.
///
/// # Safety
/// `state` is a live advanced subscriber's state, whose subscriber its owner has not let go of.
unsafe fn owner_of(state: *const AdvSubState) -> Option<usize> {
    // SAFETY: the caller's.
    unsafe { (*state).subscriber() }.listener_owner()
}

/// How a C advanced subscriber's entities are declared: by the steps of this crate's plain doors,
/// as zenoh-pico declares its advanced subscriber out of its plain subscriber, liveliness subscriber
/// and token (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `z_result_t ze_declare_advanced_subscriber(const z_loaned_session_t *zs, ze_owned_advanced_subscriber_t *sub,`).
/// Each entity's key is declared as its plain entry point declares it, and the session's record of
/// the entity holds what names it from its declaration on, so nothing is kept for it here and a
/// refusal of any of them refuses the subscriber, as zenoh-pico's does.
struct PlainEntities {
    /// The caller's key: what the subscription is announced on, and what the heartbeat's key is
    /// joined to (`z_keyexpr_join`).
    caller: *const z_loaned_keyexpr_t,
    /// The session's role, which decides whether a subscription's retraction names its key.
    mode: WhatAmI,
    /// The links every entity of the subscriber is declared on: the set its session's config gives
    /// the subscriber's key, or every link. The entities are one subscriber's, so none is told
    /// where the subscription is not.
    links: LinkRestriction,
}

impl PlainEntities {
    /// The entities of a subscriber on the caller's key `caller` of a session whose role is
    /// `mode`, declared on the links of `links`.
    ///
    /// # Safety
    /// `caller` is null or a live loan for as long as these stand.
    unsafe fn new(
        caller: *const z_loaned_keyexpr_t,
        mode: WhatAmI,
        links: LinkRestriction,
    ) -> Self {
        Self {
            caller,
            mode,
            links,
        }
    }

    /// The caller's key when this crate keeps it, whose declaration an entity's key shares when it
    /// covers the same prefix.
    fn existing(&self) -> Option<&DeclaredKeyexpr> {
        // SAFETY: the caller's key is null or a live loan while this stands (`Self::new`).
        unsafe { declared_of(self.caller) }
    }
}

impl Declarer<EngineHold> for PlainEntities {
    fn entity(
        &self,
        engine: &EngineHold,
        keyexpr: &str,
        role: EntityRole,
        order: EntityOrder<crate::session::Callbacks>,
    ) -> Result<EntityRow, HostError> {
        let facts = facts_of(role);
        // The facts say whether the entity is announced on the caller's key; the role says which
        // key that is for this subscriber: the caller's own, or the heartbeat's joined to it.
        // The caller's key names the entity by its declaration only where that was told every link
        // the entity is told to.
        let announced_on = facts.announced_on(|| {
            let session = EngineHold::as_ref(engine);
            let told = RowLinks::keeping(self.links);
            match role {
                // SAFETY: the caller's key is null or a live loan while this stands (`Self::new`).
                EntityRole::Heartbeat => unsafe {
                    joined_wire_key_of(self.caller, keyexpr, session, told)
                },
                // SAFETY: as the heartbeat's.
                _ => unsafe { wire_key_on(self.caller, session, told) },
            }
        });
        crate::door::declare_by(
            facts,
            engine,
            Some(self.mode),
            keyexpr,
            self.existing(),
            announced_on,
            order,
            self.links,
        )
        .map(|declared| declared.id)
        .map_err(entity_refused)
    }
}

/// The facts of the plain kind each entity of an advanced subscriber is: its subscription and its
/// heartbeat subscription are subscribers, its late-publisher subscription a liveliness
/// subscriber, and its token a token, each declared as that kind's own door declares it.
fn facts_of(role: EntityRole) -> &'static crate::door::EntityFacts {
    match role {
        EntityRole::Subscriber | EntityRole::Heartbeat => &crate::pubsub::SUBSCRIBER_FACTS,
        EntityRole::LatePublishers => &crate::liveliness::LIVELINESS_SUBSCRIBER_FACTS,
        EntityRole::Token => &crate::liveliness::TOKEN_FACTS,
    }
}

/// What the subscriber's declaration answers when a plain declaration it is made of was refused:
/// the subscriber refused as a whole, as zenoh-pico's is when a plain declaration it is made of
/// fails.
fn entity_refused(_code: ZResult) -> HostError {
    HostError::Refused("the session refused a declaration the subscriber is made of")
}

/// The owner lets go of an advanced subscriber's state, its subscriber dropped or run in the
/// background: the place goes back with the last of the owner and what holds or keeps the place.
///
/// # Safety
/// `state` is a live handle [`declare_subscriber_state`] made, whose subscriber was dropped, read
/// out or never written; let go of once, here.
unsafe fn retire_state(state: *mut AdvSubState) {
    // SAFETY: the caller's.
    unsafe { crate::object_slot::retire_entity::<AdvSubState, AdvSubKept>(state) };
}

/// The sample callback the host keeps for an advanced subscriber, lent over the subscriber's
/// place: it reads the C closure where the place keeps it, so nothing is allocated for it.
///
/// # Safety
/// `context` is an advanced subscriber's state in its place, which the host's part holds, and whose
/// kept closure is not taken out yet ([`let_go_adv_sample`]).
unsafe fn hand_adv_sample(context: *mut c_void, sample: Delivery<'_>) {
    // SAFETY: the caller's: the part's hold keeps the place while the part keeps the callback.
    let kept = unsafe {
        &*crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(context.cast::<AdvSubState>())
    };
    crate::pubsub::hand_sample(&kept.sample.closure, &sample.view());
}

/// The host let go of the sample callback, after its last call: the C closure is taken out of the
/// place and dropped, the part's hold keeping the place until the part is gone.
///
/// # Safety
/// As [`hand_adv_sample`]'s, called once, after the last call.
unsafe fn let_go_adv_sample(context: *mut c_void) {
    // SAFETY: the caller's: the closure the place keeps is taken out once, here, and dropped.
    drop(unsafe {
        let kept =
            crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(context.cast::<AdvSubState>());
        core::ptr::addr_of!((*kept).sample).read()
    });
}

/// The scope the column's hand-outs call the program's miss callbacks in: inside one of the
/// program's callbacks, as each of zenoh-pico's is, for a question that names no session. Whether
/// a retraction made inside one waits is its session's to say (`retract_for`): the engine runs
/// the hand-out as one of its deliveries.
fn in_callback_scope(tell: &mut dyn FnMut()) {
    crate::ffi::InCallback::run(tell);
}

impl AdvSubState {
    /// Point the cached view at the key the subscriber keeps.
    fn bind(&mut self) {
        let keyexpr = self.keyexpr();
        self.loaned_keyexpr =
            crate::abi::z_loaned_keyexpr_t::borrowed(keyexpr.as_ptr(), keyexpr.len());
    }

    /// The subscriber, which every state a handle names holds.
    fn subscriber(&self) -> &EngineSubscriber<EngineHold> {
        // SAFETY: the field's: the subscriber is written before a handle names the state, and the
        // release that lets go of it is the handle's last use.
        unsafe { self.subscriber.assume_init_ref() }
    }

    /// The key the subscriber subscribes to.
    fn keyexpr(&self) -> &str {
        self.subscriber().keyexpr()
    }
}

/// Whether an advanced subscriber of a session under `policy` lets go of the sources that went
/// away (`advanced-source-retention`): upstream zenoh's sweep where the policy is on, and
/// otherwise zenoh-pico's subscriber, which keeps each source until it goes. A build without the
/// capability holds only off.
pub(crate) fn sweeps_sources(policy: &wz_session_core::policy::SessionPolicy) -> bool {
    cfg!(feature = "advanced-source-retention") && policy.advanced_source_retention()
}

/// The wz options one C `ze_advanced_subscriber_options_t` maps to.
unsafe fn advanced_subscriber_options(
    options: *const ze_advanced_subscriber_options_t,
) -> AdvancedSubscriberOptions {
    let mut out = AdvancedSubscriberOptions::default()
        .with_contract(wz_ext_pubsub::advanced_contract::AdvancedContract::ZenohPico)
        .with_periodic_jobs(if cfg!(feature = "advanced-periodic-at-declare") {
            PeriodicJobs::AtDeclare
        } else {
            PeriodicJobs::PerSource
        });
    if options.is_null() {
        return out;
    }
    let last = &(*options).recovery.last_sample_miss_detection;
    // The period is read whether or not the subscriber recovers, as zenoh-pico reads it
    // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    // `state->_has_period = options->recovery.last_sample_miss_detection.periodic_queries_period_ms != 0;`).
    if last.periodic_queries_period_ms > 0 {
        out = out.with_periodic_queries(Duration::from_millis(last.periodic_queries_period_ms));
    }
    if (*options).recovery.is_enabled {
        // R2617 — the C twin's rewrite, for the same reason: private fields plus
        // exclusive-by-type triggers, and the branch was already exclusive. A period is the
        // subscriber's, set above.
        let recovery = if !last.is_enabled || last.periodic_queries_period_ms > 0 {
            RecoveryConfig::new()
        } else {
            // pico: "If set to 0, the last sample(s) miss detection will be
            // performed based on publisher's heartbeat" — which is wz's
            // `heartbeat` trigger, not "no trigger at all".
            RecoveryConfig::new().with_heartbeat()
        };
        out.recovery = Some(recovery);
    }
    if (*options).history.is_enabled {
        let history = &(*options).history;
        // `HistoryConfig` is `#[non_exhaustive]`, so it is built from its
        // default and narrowed — the shape that survives upstream adding a
        // field, which is exactly why it carries the attribute.
        let mut cfg = HistoryConfig::default();
        cfg.sample_depth = (history.max_samples > 0).then_some(history.max_samples);
        // pico carries an age in MILLISECONDS, built into the `Duration` the
        // selector is written from without passing through seconds as `f64`.
        cfg.max_age =
            (history.max_age_ms > 0).then(|| core::time::Duration::from_millis(history.max_age_ms));
        cfg.detect_late_publishers = history.detect_late_publishers;
        out.history = Some(cfg);
    }
    if (*options).query_timeout_ms > 0 {
        out.query_timeout = Duration::from_millis((*options).query_timeout_ms);
    }
    // R2815 — honoured; see the zenoh-c twin. The fields were declared and
    // read by nothing, so `subscriber_detection = true` declared no token.
    if (*options).subscriber_detection {
        let mut detection = SubscriberDetection::new();
        if let Some(meta) = keyexpr_str((*options).subscriber_detection_metadata) {
            detection = detection.with_metadata(meta);
        }
        out.subscriber_detection = Some(detection);
    }
    out
}

/// Declare an advanced subscriber (pico `ze_declare_advanced_subscriber`).
/// Consumes the moved sample closure on every path.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_advanced_subscriber(
    zs: *const z_loaned_session_t,
    subscriber: *mut ze_owned_advanced_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
) -> ZResult {
    guarded(|| declare_advanced_subscriber(zs, subscriber, keyexpr, callback, options, None))
}

/// The body of every door that declares an owned advanced subscriber: pico's, and the one whose
/// subscriber holds samples back in bytes the program lends (`storage`, given back on every
/// refusal and once the subscriber's part is gone; refused with `Z_EINVAL` when shorter than
/// `zext_advanced_subscriber_storage_size(1, 0)`).
///
/// # Safety
/// The doors' arguments, as `ze_declare_advanced_subscriber` takes them.
pub(crate) unsafe fn declare_advanced_subscriber(
    zs: *const z_loaned_session_t,
    subscriber: *mut ze_owned_advanced_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
    storage: Option<crate::history_storage::HistoryStorage>,
) -> ZResult {
    if subscriber.is_null() || callback.is_null() {
        return Z_ERR_NULL;
    }
    *subscriber = ze_owned_advanced_subscriber_t::null_value();
    match declare_subscriber_state(zs, keyexpr, callback, options, false, storage) {
        Ok(state) => {
            (*subscriber).handle = state.cast::<c_void>();
            Z_OK
        }
        Err(code) => code,
    }
}

/// The C sample closure `callback` moves, taken out of it: the handle left null, the closure the
/// caller's to call or let go of.
///
/// # Safety
/// `callback` is a valid moved closure.
pub(crate) unsafe fn take_sample_closure(callback: *mut z_moved_closure_sample_t) -> CClosure {
    let owned = &mut (*callback)._this;
    let closure = CClosure::uncounted(owned.context, owned.call, owned.drop);
    *owned = z_owned_closure_sample_t::null_value();
    closure
}

/// What an advanced subscriber's two entry points, owned and background, both make: the
/// subscriber on the session's engine, and its state in a place of the session's, taken before
/// anything is declared, so a session with every place held refuses it and declares nothing. The
/// C sample closure is kept in the place, which the part's one hold keeps, and a `background` subscriber's keeps
/// its session's count open beside it, so the session's close waits for it. Consumes the moved
/// sample closure on every path; a refused declaration lets go of the closure and of the place.
///
/// Bytes the program lent (`storage`) are where the subscriber holds samples back, kept with the
/// place until the part that reads them is gone ([`give_back_core`]); a refusal gives them back
/// before it answers, `Z_EINVAL` for bytes too short for a hold-back of one record.
///
/// # Safety
/// As the doors': `zs` and `keyexpr` null or live loans, `callback` a valid moved closure,
/// `options` null or valid; `storage`'s bytes are the library's until their release.
unsafe fn declare_subscriber_state(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
    background: bool,
    storage: Option<crate::history_storage::HistoryStorage>,
) -> Result<*mut AdvSubState, ZResult> {
    // Consume the moved closure FIRST (consume-on-all-paths).
    let closure = take_sample_closure(callback);
    // The lent bytes are checked before anything is taken; a refusal drops their give-back, which
    // releases them.
    let lent = match storage {
        Some(storage) => {
            // SAFETY: the caller's: the bytes are the library's until their release, which runs
            // only once the part that reads them is gone (`give_back_core`).
            let hold_back = unsafe { HoldBack::lent(storage.span, storage.overflow) };
            Some((hold_back.ok_or(Z_EINVAL)?, storage.back))
        }
        None => None,
    };

    // A closed session takes no declaration; the closure consumed above runs its drop.
    let (handle, ke) =
        crate::session::declaration_prologue(zs, keyexpr, crate::session::OnClosed::Refuse)?;
    let engine = engine_held(handle);
    let slot = crate::object_slot::Slot::<AdvSubPlace>::take_entity(
        engine,
        crate::object_slot::Kind::AdvancedSubscriber,
    )
    .ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    let session = crate::session::session_count(zs);
    let write_state = |at: NonNull<AdvSubState>| {
        // SAFETY: the place `write_at` hands is valid for writes of the state and holds none.
        unsafe {
            at.as_ptr().write(AdvSubState {
                subscriber: core::mem::MaybeUninit::uninit(),
                loaned_keyexpr: crate::abi::z_loaned_keyexpr_t::borrowed(core::ptr::null(), 0),
                session: Some(session),
            })
        }
    };
    let write_kept = |at: NonNull<AdvSubKept>| {
        let sample = SampleKept::new(closure, background.then(|| session.hold()));
        // SAFETY: as above, for what the place keeps past the state.
        #[cfg(feature = "engine-tokio")]
        unsafe {
            AdvSubKept::write_in(at, sample, crate::session::EngineHold::clone(engine))
        };
        // SAFETY: as above.
        #[cfg(not(feature = "engine-tokio"))]
        unsafe {
            AdvSubKept::write_in(at, sample)
        };
    };
    let write = |at: *mut AdvSubPlace| {
        // SAFETY: the slot hands a place valid for writes of an `AdvSubPlace`, holding none; the
        // two writers write its state and what it keeps whole.
        unsafe { crate::object_slot::Answering::write_at(at, write_state, write_kept) }
    };
    // SAFETY: `write` leaves a whole `AdvSubPlace` in the place it is handed.
    let state = unsafe { slot.fill_in_place(write) }.cast::<AdvSubState>();
    // SAFETY: `state` was filled for an `AdvSubPlace` just above, and its owner holds it.
    let kept = unsafe { crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(state) };
    // The closure keeps no count of its own: the part holds the callback, and the part's hold of
    // the place, taken below, outlives it, so the place stands until the host lets go of it.
    // SAFETY: as above; nothing calls the callback before the part is made, the hold taken with it,
    // and a C sample closure is called from any thread (`CClosure` is `Sync` for it).
    let on_sample = unsafe {
        OnSample::lent(
            hand_adv_sample,
            state.cast::<c_void>(),
            Some(let_go_adv_sample),
        )
    };
    // Bytes the program lent go back with the part's place, before its hold (`give_back_core`).
    let (hold_back, lent_back) = lent.unzip();
    // The host's part is made in the place, which holds the place once for it, as a closure does:
    // the engine's let-go of the subscription's column gives the hold back, so the place goes back
    // after the part, and the close waits for it.
    // SAFETY: as above; the hold is written before the part is made, beside it in the place, which
    // it keeps standing until it is given back, once, by the part's let-go or the refusal.
    let core = unsafe {
        (*kept)
            .core_hold
            .write(crate::object_slot::count_in_place::<AdvSubState, AdvSubKept>(state).hold());
        (*kept).storage = lent_back;
        LentCore::new(
            core::ptr::NonNull::new_unchecked(core::ptr::addr_of_mut!((*kept).core)),
            give_back_core,
            kept.cast::<c_void>(),
        )
    };
    let core = match hold_back {
        Some(hold_back) => core.holding_back_in(hold_back),
        None => core,
    };
    // SAFETY: the count lies in the place beside the part, which stands until after the part and
    // every holder of it are gone, as the core does.
    let core = unsafe {
        core.counting_losses_in(NonNull::new_unchecked(core::ptr::addr_of_mut!(
            (*kept).losses
        )))
    };
    // The set its session's config gives the subscriber's key, which every entity of it takes.
    #[cfg(feature = "entity-link-table")]
    let links = handle.ext.entity_links.entity_set(ke, LinkRestriction::Any);
    #[cfg(not(feature = "entity-link-table"))]
    let links = LinkRestriction::Any;
    // pico builds this subscriber from plain entities, each declaring and naming its key the way
    // its own entry point does, derived from the caller's key.
    // SAFETY: the caller's key is a live loan for this call, past the declaration below.
    let entities =
        unsafe { PlainEntities::new(keyexpr, crate::write_filter::session_mode(handle), links) };
    let opts = advanced_subscriber_options(options).with_source_sweep(handle.ext.sweeps_sources);
    // The subscriber is declared in the state's place, which was filled with none.
    // SAFETY: as above; nothing else reaches the field until the state is handed out.
    let place = unsafe { &mut *core::ptr::addr_of_mut!((*state).subscriber) };
    let declared = EngineSubscriber::declare_in(
        place,
        engine,
        ke,
        &opts,
        &entities,
        Callbacks {
            on_sample,
            scope: Some(in_callback_scope),
        },
        core,
    );
    match declared {
        Ok(_) => {
            (*state).bind();
            Ok(state)
        }
        Err(refused) => {
            // The refusal dropped the sample callback, which let the closure go, and the host's
            // part, whose place goes back once nothing holds it; the owner lets go of the place
            // with the state.
            retire_state(state);
            Err(match refused {
                // A bound that asks for nothing is the caller's, as upstream's own builder
                // refuses it.
                HostError::HistoryBoundZero { .. } => Z_EINVAL,
                _ => Z_ERR_GENERIC,
            })
        }
    }
}

/// The place of an advanced subscriber's part given back: the bytes the program lent it to hold
/// samples back in released, as nothing reads them once the part is gone, and then the hold of the
/// place its declaration took for the part let go of, which gives the place back when it is the
/// last.
///
/// # Safety
/// `context` is the place's `AdvSubKept`, whose `core_hold` the declaration wrote, given back
/// once, here.
unsafe fn give_back_core(context: *mut c_void) {
    let kept = context.cast::<AdvSubKept>();
    // SAFETY: the caller's: the release runs before the hold goes, which may give back the place
    // the give-back lies in; the hold is read out once and dropped.
    unsafe {
        drop((*kept).storage.take());
        drop((*kept).core_hold.assume_init_read());
    }
}

/// Let go of an advanced subscriber: everything it declared is retracted, which lets the host let
/// go of its sample callback after the last call; every miss listener it owns, background and
/// handled, is retracted, as zenoh-pico clears its miss handlers at the undeclare; the release
/// waits for the closures still running (pico's `_z_sync_group_wait`) unless it is made from
/// inside a callback of the subscriber's own session, where without `advanced-miss-self-retract`
/// (the capability, or its policy on the session) it waits for the listener rows' lock as
/// zenoh-pico's waits for its subscriber's; and the place goes back with the last of the handle, the listeners' handles and
/// the closures. Answers what the undeclarations of its subscriptions found
/// (`EngineSubscriber::undeclare`).
///
/// # Safety
/// `state` is a live handle [`declare_subscriber_state`] made, let go of once.
unsafe fn free_advanced_subscriber(state: *mut AdvSubState) -> wz_capi_port::Retraction {
    // The listeners first, while their subscription names them, with this release's wait: the
    // subscriber's own retraction of them after waits for none.
    if let (Some(rows), Some(owner)) = (listener_rows(state), owner_of(state)) {
        rows.retract_owner_for(owner, EngineHold::as_ref(place_engine(state)));
    }
    // The undeclaration joins the engine's let-goes last, so the closures it let go of were
    // dropped when it returns.
    let found = (*state).subscriber.assume_init_read().undeclare();
    retire_state(state);
    found
}

/// What lets go of a live advanced subscriber's block, its family's drop and its undeclaration
/// ([`free_advanced_subscriber`]): the state its handle names let go of, answering as zenoh-pico's
/// undeclaration does, `Z_ERR_SESSION_CLOSED` for one its session's close had ended
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `z_result_t ret = z_undeclare_subscriber(z_subscriber_move(&sub->_subscriber));`).
///
/// # Safety
/// `block` is a live advanced subscriber's owned block, let go of once.
unsafe fn release_advanced_subscriber(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: the block's first word is a live state, read out once.
    let state = unsafe { block.cast::<*mut AdvSubState>().read() };
    crate::entity_handle::retraction_code(free_advanced_subscriber(state))
}

crate::abi::impl_handle_ownership7!(
    ze_owned_advanced_subscriber_t,
    ze_loaned_advanced_subscriber_t,
    ze_moved_advanced_subscriber_t,
    block release_advanced_subscriber,
    ze_internal_advanced_subscriber_null,
    ze_internal_advanced_subscriber_check,
    ze_advanced_subscriber_loan,
    ze_advanced_subscriber_loan_mut,
    ze_advanced_subscriber_move,
    ze_advanced_subscriber_take,
    ze_advanced_subscriber_drop
);

crate::abi::retire_doors! {
    /// Retract an advanced subscriber (pico `ze_undeclare_advanced_subscriber`): its family's
    /// drop, answering what its subscriptions' undeclarations found for a live one
    /// (`release_advanced_subscriber`) and `Z_ERR_ENTITY_UNKNOWN` for a gravestone as pico's
    /// does (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `if (sub == NULL || !_ze_advanced_subscriber_check(sub)) {`).
    ze_undeclare_advanced_subscriber(
        ze_moved_advanced_subscriber_t => ze_owned_advanced_subscriber_t
    ) -> ZResult;
}

// --- the sample-miss listener ----------------------------------------------

/// Owned sample-miss listener (pico `ze_owned_sample_miss_listener_t`, 24 B
/// measured).
#[repr(C)]
pub struct ze_owned_sample_miss_listener_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 2],
}

/// Loaned sample-miss listener, same layout.
#[repr(C)]
pub struct ze_loaned_sample_miss_listener_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 2],
}

/// Moved sample-miss listener.
#[repr(C)]
pub struct ze_moved_sample_miss_listener_t {
    pub(crate) _this: ze_owned_sample_miss_listener_t,
}

impl ze_owned_sample_miss_listener_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 2],
        }
    }
}

/// The word of an owned listener's handle that names its row of the session's listener rows
/// ([`ExtRow::word`]): a number, never read through.
fn row_word(row: ExtRow) -> *mut c_void {
    core::ptr::null_mut::<u8>()
        .wrapping_add(row.word())
        .cast::<c_void>()
}

/// The row [`row_word`] names.
fn row_of(word: *mut c_void) -> ExtRow {
    ExtRow::from_word(word as usize)
}

/// Install a sample-miss listener (pico
/// `ze_advanced_subscriber_declare_sample_miss_listener`). Consumes the moved
/// closure on every path.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_declare_sample_miss_listener(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    listener: *mut ze_owned_sample_miss_listener_t,
    callback: *mut ze_moved_closure_miss_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        // Consume the moved closure FIRST. Its row is what an undeclare waits on, so it is counted
        // in nothing.
        let parts = take_miss_listener(callback);

        if listener.is_null() {
            return Z_ERR_NULL;
        }
        *listener = ze_owned_sample_miss_listener_t::null_value();
        // The state as its place was filled, as the row and the keep are read past it.
        let Some(state) =
            crate::abi::handle_at::<ze_loaned_advanced_subscriber_t, AdvSubState>(subscriber)
        else {
            return Z_ERR_NULL;
        };
        let row = match declare_miss_row(state, parts) {
            Ok(row) => row,
            Err(code) => return code,
        };
        // The handle keeps the subscriber's place, whose kept part holds the engine of the rows, in
        // its one word, its row's name in the next; the subscriber's undeclare does not wait for it.
        (*listener).handle = crate::object_slot::keep_entity::<AdvSubState, AdvSubKept>(state)
            .into_place()
            .as_ptr();
        (*listener)._pad = [row_word(row), core::ptr::null_mut()];
        Z_OK
    })
}

/// Take the closure out of a moved miss closure, leaving the gravestone —
/// the consume-on-every-path step both listener forms open with — as the
/// callback of a listener row ([`miss_listener`]).
///
/// # Safety
/// `callback` must be non-null and point at a valid moved miss closure.
unsafe fn take_miss_listener(callback: *mut ze_moved_closure_miss_t) -> ExtListener {
    let owned = &mut (*callback)._this;
    let listener = miss_listener(owned.context, owned.call, owned.drop);
    *owned = ze_owned_closure_miss_t::null_value();
    listener
}

/// A row's function for a closure that holds no function: the listener is declared and never
/// calls the program, and its `drop(context)` runs as it goes.
unsafe extern "C" fn no_miss_call(_event: *const c_void, _context: *mut c_void) {}

/// A C miss closure as a listener row's callback: its function over a `ze_miss_t`, called with
/// the event the subscriber's hand-out hands it, laid out as a `ze_miss_t`
/// ([`wz_ext_pubsub::advanced_subscriber::MissEvent`]), its context, and its drop, run once by the row.
fn miss_listener(
    context: *mut c_void,
    call: ze_closure_miss_callback_t,
    on_drop: z_closure_drop_callback_t,
) -> ExtListener {
    let function: ExtCallFn = match call {
        // SAFETY: two `extern "C"` functions whose arguments differ only in the type a raw pointer
        // points at are called alike (pointers to sized types are ABI-compatible), and the row
        // calls this one with the `ze_miss_t` it reads alone.
        Some(call) => unsafe {
            core::mem::transmute::<unsafe extern "C" fn(*const ze_miss_t, *mut c_void), ExtCallFn>(
                call,
            )
        },
        None => no_miss_call,
    };
    // SAFETY: the C program's contract for a closure it hands the session: the function may be
    // called with the context from the session's threads, and the drop runs once, after the last
    // call, which the row holds to.
    unsafe { ExtListener::raw(function, context, on_drop) }
}

/// Declare `listener` as a row of the session's listener rows owned by the advanced subscriber
/// whose state is `state`: its name, or the code it is refused with, its closure let go of here,
/// unlocked, `Z_ERR_SYSTEM_OUT_OF_MEMORY` one past the subscriber's `MAX_SAMPLE_MISS_LISTENERS`
/// or past the rows, as zenoh-pico refuses what its heap cannot hold.
///
/// # Safety
/// `state` is a live advanced subscriber's state, whose owner holds its place.
unsafe fn declare_miss_row(
    state: *const AdvSubState,
    listener: ExtListener,
) -> Result<ExtRow, ZResult> {
    // SAFETY: the caller's: the owner holds the place and its subscriber.
    let (Some(rows), Some(owner)) = (unsafe { listener_rows(state) }, unsafe { owner_of(state) })
    else {
        drop(listener);
        return Err(Z_ERR_GENERIC);
    };
    rows.insert(
        owner,
        listener,
        wz_session_core::caps::MAX_SAMPLE_MISS_LISTENERS,
    )
    .map_err(|refused| {
        drop(refused);
        Z_ERR_SYSTEM_OUT_OF_MEMORY
    })
}

/// Zero an owned sample-miss listener.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_sample_miss_listener_null(
    listener: *mut ze_owned_sample_miss_listener_t,
) {
    if !listener.is_null() {
        *listener = ze_owned_sample_miss_listener_t::null_value();
    }
}

/// `true` iff the listener is live.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_sample_miss_listener_check(
    listener: *const ze_owned_sample_miss_listener_t,
) -> bool {
    guard_val(|| !listener.is_null() && !(*listener).handle.is_null())
}

/// Borrow a sample-miss listener.
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_loan(
    listener: *const ze_owned_sample_miss_listener_t,
) -> *const ze_loaned_sample_miss_listener_t {
    listener as *const ze_loaned_sample_miss_listener_t
}

/// Borrow a sample-miss listener mutably.
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_loan_mut(
    listener: *mut ze_owned_sample_miss_listener_t,
) -> *mut ze_loaned_sample_miss_listener_t {
    listener as *mut ze_loaned_sample_miss_listener_t
}

/// Move-cast a sample-miss listener.
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_move(
    listener: *mut ze_owned_sample_miss_listener_t,
) -> *mut ze_moved_sample_miss_listener_t {
    listener as *mut ze_moved_sample_miss_listener_t
}

/// Take a moved sample-miss listener.
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_take(
    dst: *mut ze_owned_sample_miss_listener_t,
    src: *mut ze_moved_sample_miss_listener_t,
) {
    if dst.is_null() || src.is_null() {
        return;
    }
    (*dst).handle = (*src)._this.handle;
    (*dst)._pad = (*src)._this._pad;
    (*src)._this = ze_owned_sample_miss_listener_t::null_value();
}

/// Retract a sample-miss listener (pico
/// `ze_undeclare_sample_miss_listener`).
#[no_mangle]
pub unsafe extern "C" fn ze_undeclare_sample_miss_listener(
    listener: *mut ze_moved_sample_miss_listener_t,
) -> ZResult {
    guarded(|| {
        if listener.is_null() {
            return Z_OK;
        }
        let handle = (*listener)._this.handle;
        if !handle.is_null() {
            let [row, _] = (*listener)._this._pad;
            let state = handle.cast::<AdvSubState>();
            // A live listener's handle is a keep of its subscriber's place parted into its word
            // (`KeptIn::into_place`), taken back once, here, and let go of after its row is
            // retracted: outside a callback of its session the retraction returns when no call
            // runs its closure and its `drop(context)` has run, so the engine of the rows stands
            // until then. A row its subscriber's undeclare retracted first is named by nothing
            // now, and nothing happens.
            let kept = crate::object_slot::adopt_keep::<AdvSubState, AdvSubKept>(state);
            if let Some(rows) = listener_rows(state) {
                rows.retract_for(row_of(row), EngineHold::as_ref(place_engine(state)));
            }
            drop(kept);
            (*listener)._this = ze_owned_sample_miss_listener_t::null_value();
        }
        Z_OK
    })
}

/// Drop a sample-miss listener (pico `ze_sample_miss_listener_drop`).
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_drop(
    listener: *mut ze_moved_sample_miss_listener_t,
) {
    let _ = ze_undeclare_sample_miss_listener(listener);
}

// --- losses no listener is told of -------------------------------------------

/// What an advanced subscriber lost that no miss listener could be told of, as
/// `zext_advanced_subscriber_get_losses` writes it. Sized by the program (`struct_size` first); the
/// whole struct is its base.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_advanced_subscriber_losses_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The samples of no source lost since the subscriber was declared: a hole is told to the
    /// miss listeners by its source, which these have none of. Saturates.
    pub unattributed: u64,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_advanced_subscriber_losses_t, unattributed) == 8);
    assert!(size_of::<zext_advanced_subscriber_losses_t>() == 16);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl crate::sized::SizedOut for zext_advanced_subscriber_losses_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The samples an advanced subscriber lost that no miss listener could be told of: a sample of no
/// source (a timestamped source's, or one with neither) that it had no room to hold back or that
/// the engine could no longer hand on. A sequenced source's loss is a hole told to the miss
/// listeners, and is not counted here. wz's own door, declared in `zext.h`.
///
/// `Z_OK` and the count; `Z_ERR_NULL` for a NULL `out` or subscriber; `Z_EINVAL` for a
/// `struct_size` short of the struct. A refusal writes nothing.
///
/// # Safety
/// `subscriber` must be null or a live loaned advanced subscriber; `out` null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_advanced_subscriber_get_losses(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    out: *mut zext_advanced_subscriber_losses_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's.
        let out = match unsafe { crate::sized::Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        // SAFETY: the caller's: a live loan, whose place stands while it is loaned.
        let Some(state) = (unsafe {
            crate::abi::handle_at::<ze_loaned_advanced_subscriber_t, AdvSubState>(subscriber)
        }) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the state was filled with what its place keeps, read through a shared borrow of
        // the count alone.
        let unattributed = unsafe {
            (*crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(state))
                .losses
                .load(Ordering::Acquire)
        };
        out.put(&zext_advanced_subscriber_losses_t {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: 0,
            unattributed,
        });
        Z_OK
    })
}

// --- publisher detection ----------------------------------------------------

/// Subscribe to the liveliness tokens of matching advanced PUBLISHERS (pico
/// `ze_advanced_subscriber_detect_publishers`).
///
/// The derived keyexpr is `<ke>/@adv/pub/**`, pico's
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `_Z_KEYEXPR_APPEND_STR_ARRAY(&keyexpr, _Z_KEYEXPR_ADV_PREFIX, _Z_KEYEXPR_PUB, _Z_KEYEXPR_STARSTAR),`),
/// written by `wz_ext_pubsub::advanced_ke::write_publisher_detection_ke`, the one
/// place every advanced subscriber of wz derives it.
///
/// The handle handed back is an ordinary `z_owned_subscriber_t`, as pico's is:
/// a C program drops it with the same `z_drop`.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_detect_publishers(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    liveliness_subscriber: *mut z_owned_subscriber_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut crate::liveliness::z_liveliness_subscriber_options_t,
) -> ZResult {
    detect_publishers_on(subscriber, Some(liveliness_subscriber), callback, options)
}

/// What both detection doors declare, the form as data: a liveliness subscriber on the
/// publisher-detection key of `subscriber`'s key, made as the plain liveliness subscriber is. `out`
/// is the handle the owned form writes; the background form has none, so it refuses a closed
/// session (the count it keeps is read only while the session is open), its closure holds the
/// session's count open until the row lets go of it. No place of the session's is taken for it.
/// Consumes the moved closure on every path.
///
/// R2959 — upstream builds this listener with the plain `z_liveliness_declare_subscriber`
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `z_liveliness_declare_subscriber(&sess_rc, liveliness_subscriber, z_keyexpr_loan(&keyexpr), callback, &opt);`),
/// so it gets that call's whole-key declaration and interest on it.
///
/// # Safety
/// As the doors': `subscriber` null or a live loaned advanced subscriber, `callback` null or a
/// valid moved closure, `options` null or valid, `out`'s handle null or writable.
unsafe fn detect_publishers_on(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    out: Option<*mut z_owned_subscriber_t>,
    callback: *mut z_moved_closure_sample_t,
    options: *mut crate::liveliness::z_liveliness_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        // Consume the moved closure FIRST.
        let owned = &mut (*callback)._this;
        let closure = CClosure::uncounted(owned.context, owned.call, owned.drop);
        *owned = z_owned_closure_sample_t::null_value();

        if out.is_some_and(|handle| handle.is_null()) {
            return Z_ERR_NULL;
        }
        let Some(state) = handle_ref::<ze_loaned_advanced_subscriber_t, AdvSubState>(subscriber)
        else {
            return Z_ERR_NULL;
        };
        if out.is_none() && state.subscriber().engine().is_closed() {
            return crate::result::Z_ERR_SESSION_CLOSED;
        }
        let mut key = wz_ext_pubsub::advanced_ke::AdvKey::new();
        let Some(ke) =
            wz_ext_pubsub::advanced_ke::publisher_detection_key(state.keyexpr(), &mut key)
        else {
            return Z_ERR_GENERIC;
        };
        let history = !options.is_null() && (*options).history;
        let engine = state.subscriber().engine().clone();
        // SAFETY: the count kept in the state is its session's, read only for the background
        // form, whose session was found open above.
        let session = match out {
            Some(_) => None,
            None => state
                .session
                .map(|count| unsafe { crate::session::session_hold_let_go(count) }),
        };
        // Its closure lies in its row, as a session's own liveliness subscriber's does, and its
        // handle is that one's ([`crate::entity_handle::EntityHandle`]); a background one keeps
        // none, its row letting the closure go.
        match crate::liveliness::declare_liveliness_subscriber_in(
            &engine, ke, None, closure, history, session,
        ) {
            Ok(declared) => {
                if let Some(handle) = out {
                    handle.cast::<crate::entity_handle::EntityHandle>().write(
                        crate::entity_handle::EntityHandle::declared(
                            &engine,
                            declared.id,
                            declared.key,
                        ),
                    );
                }
                Z_OK
            }
            Err(code) => code,
        }
    })
}

// Compile-time byte-compat guard. Every size here is MEASURED against the
// pinned pico headers with a real C compiler; a drift is a stack smash in the
// caller's frame, not a Rust error, so it is pinned at build time.
//
// The miss is a global id and a count, the same bytes on every host; the closure and the
// listener are three words on any host; the publisher and the subscriber are a handle padded to
// the 64-bit measurement, and the handle alone elsewhere (`crate::abi::element_bytes`).
const _: () = {
    use core::mem::size_of;
    const WORD: usize = size_of::<*mut c_void>();
    assert!(size_of::<ze_miss_t>() == 24);
    assert!(size_of::<ze_owned_closure_miss_t>() == 3 * WORD);
    assert!(size_of::<ze_owned_advanced_publisher_t>() == crate::abi::element_bytes(224));
    assert!(size_of::<ze_owned_advanced_subscriber_t>() == crate::abi::element_bytes(152));
    assert!(size_of::<ze_owned_sample_miss_listener_t>() == 3 * WORD);
};

// The option structs, as the 64-bit host lays them out. They mix pointers, `size_t`, `bool`,
// enums and `uint64_t`, whose alignment a 32-bit ABI decides (4 on 32-bit x86 Linux, 8 on
// Windows), so their 32-bit sizes are not these halved; the `repr(C)` mirrors of the header's
// fields take them from the target (the crate root says how a 32-bit build is held).
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::size_of;
    // The embedded `z_publisher_options_t` gains `allowed_destination` with
    // `local-subscriber` (24 -> 32 B), which moves everything after it.
    assert!(
        size_of::<ze_advanced_publisher_options_t>()
            == if cfg!(feature = "local-subscriber") {
                96
            } else {
                88
            }
    );
    assert!(size_of::<ze_advanced_publisher_cache_options_t>() == 32);
    assert!(size_of::<ze_advanced_publisher_sample_miss_detection_options_t>() == 16);
    assert!(size_of::<ze_advanced_publisher_put_options_t>() == 32);
    assert!(size_of::<ze_advanced_publisher_delete_options_t>() == 16);
    assert!(size_of::<ze_advanced_subscriber_options_t>() == 80);
    assert!(size_of::<ze_advanced_subscriber_history_options_t>() == 24);
    assert!(size_of::<ze_advanced_subscriber_recovery_options_t>() == 24);
    assert!(size_of::<ze_advanced_subscriber_last_sample_miss_detection_options_t>() == 16);
};

// --- R311y559: the advanced plane's remaining exports -----------------------

/// Publish a DELETE through an advanced publisher (pico
/// `ze_advanced_publisher_delete`).
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher; `options` must be
/// null or a valid delete-options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete(
    pub_: *const ze_loaned_advanced_publisher_t,
    options: *const ze_advanced_publisher_delete_options_t,
) -> ZResult {
    let _ = options;
    crate::ffi::guarded(|| {
        let Some(state) =
            crate::abi::handle_at::<ze_loaned_advanced_publisher_t, AdvPubState>(pub_)
        else {
            return Z_ERR_NULL;
        };
        let engine = crate::object_slot::entity_engine(state);
        let state = &*state;
        // The underlying send's result, as upstream returns it from BOTH entry
        // points (`src/api/advanced_publisher.c:407,423` — one
        // `_z_publisher_*_impl` call each). A delete with no peer to hear it is
        // `Z_OK`, as a put with none is: the write filter holds it back and the
        // send that follows is not an error.
        advanced_publish_code(state.block.publish(
            &state.publisher,
            engine,
            &[],
            None,
            None,
            wz_session_core::sample::SampleKind::Del,
        ))
    })
}

/// Whether any subscriber currently matches an advanced publisher (pico
/// `ze_advanced_publisher_get_matching_status`): the wrapped publisher's own status,
/// as pico answers it (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `return z_publisher_get_matching_status(z_publisher_loan(&pub->_publisher), matching_status);`),
/// which is its write filter's.
///
/// # Safety
/// `publisher` must be null or a live loaned advanced publisher;
/// `matching_status` must be valid and writable.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_get_matching_status(
    publisher: *const ze_loaned_advanced_publisher_t,
    matching_status: *mut crate::matching::z_matching_status_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        if matching_status.is_null() {
            return Z_ERR_NULL;
        }
        let Some(filter) = advanced_publisher_filter(publisher) else {
            return Z_ERR_NULL;
        };
        (*matching_status).matching = filter.matches();
        Z_OK
    })
}

/// Watch an advanced publisher's matching status (pico
/// `ze_advanced_publisher_declare_matching_listener`).
///
/// # Safety
/// `publisher` must be null or a live loaned advanced publisher; `listener`
/// must be valid and writable; `callback` must be a valid moved closure, which
/// is consumed on every path.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_declare_matching_listener(
    publisher: *const ze_loaned_advanced_publisher_t,
    listener: *mut crate::matching::z_owned_matching_listener_t,
    callback: *mut crate::matching::z_moved_closure_matching_status_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        crate::matching::declare_on_filter(advanced_publisher_filter(publisher), listener, callback)
    })
}

/// The background form (pico
/// `ze_advanced_publisher_declare_background_matching_listener`) — the watch
/// lives for the session and there is no handle to retract it with.
///
/// # Safety
/// As [`ze_advanced_publisher_declare_matching_listener`], without the handle.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_declare_background_matching_listener(
    publisher: *const ze_loaned_advanced_publisher_t,
    callback: *mut crate::matching::z_moved_closure_matching_status_t,
) -> ZResult {
    // pico's background door is its handle door with a null slot, one body for both.
    ze_advanced_publisher_declare_matching_listener(publisher, core::ptr::null_mut(), callback)
}

/// The write filter a matching watch on an advanced publisher is declared on: its wrapped
/// publisher's, as pico's advanced publisher declares the listener on its publisher
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `return z_publisher_declare_matching_listener(z_publisher_loan(&publisher->_publisher), matching_listener, callback);`).
///
/// The key is the publisher's OWN, not its `@adv` cache key: matching asks "is anyone
/// subscribed to what I publish", and what an advanced publisher publishes is the plain
/// keyexpr.
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher.
unsafe fn advanced_publisher_filter<'a>(
    pub_: *const ze_loaned_advanced_publisher_t,
) -> Option<crate::write_filter::FilterOn<'a>> {
    let state = crate::abi::handle_at::<ze_loaned_advanced_publisher_t, AdvPubState>(pub_)?;
    // SAFETY: the caller's: a live loaned publisher names a live state in its place.
    let engine = unsafe { crate::object_slot::entity_engine(state) };
    // SAFETY: as above.
    Some(unsafe { &(*state).publisher }.filter_on(engine))
}

/// Declare a miss listener that lives as long as its subscriber (pico
/// `ze_advanced_subscriber_declare_background_sample_miss_listener`).
///
/// The BACKGROUND form: the same closure joins the same set as the owned
/// form's, and there is no handle to retract it with, so it leaves when the
/// subscriber's own state does.
///
/// R2814 — this used to DELEGATE to the owned form with a null listener, and
/// the owned form refuses a null listener with `Z_ERR_NULL` after consuming the
/// closure: every background listener was dropped on arrival and the call
/// reported failure. Nothing called it with a check on the result. Sharing the
/// closure-taking step is what keeps the two forms from drifting; sharing the
/// entry point was the wrong seam, because the one thing the two forms differ
/// in — whether there is a handle — is exactly what the owned form validates.
///
/// # Safety
/// `subscriber` must be null or a live loaned advanced subscriber; `callback`
/// must be a valid moved miss closure, consumed on every path.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_declare_background_sample_miss_listener(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    callback: *mut ze_moved_closure_miss_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        let parts = take_miss_listener(callback);
        // The state as its place was filled, as the row is read past it.
        let Some(state) =
            crate::abi::handle_at::<ze_loaned_advanced_subscriber_t, AdvSubState>(subscriber)
        else {
            return Z_ERR_NULL;
        };
        // No handle exists to retract it, which is what "background" means: the subscriber's
        // undeclare retracts every row it owns and waits for a call still running one, so the
        // closure is counted in nothing.
        match declare_miss_row(state, parts) {
            Ok(_) => Z_OK,
            Err(code) => code,
        }
    })
}

/// The `(zid, eid)` identity behind a loaned advanced publisher, for
/// [`crate::session::ze_advanced_publisher_id`] (R311y559).
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher.
pub(crate) unsafe fn advanced_publisher_identity(
    pub_: *const ze_loaned_advanced_publisher_t,
) -> Option<([u8; 16], wz_session_core::wire_id::EntityId)> {
    // The wrapped publisher's entity id, as pico's `ze_advanced_publisher_id` is
    // `z_publisher_id` of the publisher it wraps.
    let state = crate::abi::handle_at::<ze_loaned_advanced_publisher_t, AdvPubState>(pub_)?;
    // SAFETY: the caller's: a live loaned publisher names a live state in its place.
    let engine = unsafe { crate::object_slot::entity_engine(state) };
    // SAFETY: as above.
    Some((
        engine.zid(),
        unsafe { &(*state).publisher }.entity_id(engine),
    ))
}

/// The loan of the key of the publisher a loaned advanced publisher wraps, in the words of its
/// filter's row ([`crate::pubsub::PlainPublisher::lend`]): the wrapped publisher's own key,
/// declaration and all, as pico's `z_publisher_keyexpr(&pub->_publisher)` is, so a put made on
/// the loan aliases.
///
/// # Safety
/// As [`advanced_publisher_identity`].
pub(crate) unsafe fn advanced_publisher_keyexpr(
    pub_: *const ze_loaned_advanced_publisher_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    let Some(state) = crate::abi::handle_at::<ze_loaned_advanced_publisher_t, AdvPubState>(pub_)
    else {
        return core::ptr::null();
    };
    // SAFETY: the caller's: a live loaned publisher names a live state in its place.
    let engine = unsafe { crate::object_slot::entity_engine(state) };
    // SAFETY: as above.
    unsafe { &(*state).publisher }.lend(engine)
}

/// The `(zid, eid)` identity behind a loaned advanced subscriber, for
/// [`crate::session::ze_advanced_subscriber_id`] (R311y559).
///
/// # Safety
/// `sub` must be null or a live loaned advanced subscriber.
pub(crate) unsafe fn advanced_subscriber_identity(
    sub: *const ze_loaned_advanced_subscriber_t,
) -> Option<([u8; 16], wz_session_core::wire_id::EntityId)> {
    crate::abi::handle_ref::<ze_loaned_advanced_subscriber_t, AdvSubState>(sub).map(|state| {
        let subscriber = state.subscriber();
        (subscriber.engine().zid(), subscriber.id().eid())
    })
}

/// The cached keyexpr borrow behind a loaned advanced subscriber.
///
/// # Safety
/// As [`advanced_subscriber_identity`].
pub(crate) unsafe fn advanced_subscriber_keyexpr(
    sub: *const ze_loaned_advanced_subscriber_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    match crate::abi::handle_ref::<ze_loaned_advanced_subscriber_t, AdvSubState>(sub) {
        Some(state) => &state.loaned_keyexpr as *const crate::abi::z_loaned_keyexpr_t,
        None => core::ptr::null(),
    }
}

/// Declare a session-lifetime advanced subscriber with no handle (pico
/// `ze_declare_background_advanced_subscriber`).
///
/// R311y559 — the background form of [`ze_declare_advanced_subscriber`]. The
/// subscriber is made as the owned form makes it and then run in the background
/// (`EngineSubscriber::background`): its entities stay declared for the session,
/// with no handle left to retract them.
///
/// # Safety
/// `zs` must be null or a live loaned session; `keyexpr` must be null or a live
/// loaned keyexpr; `callback` must be a valid moved closure, consumed on every
/// path; `options` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_background_advanced_subscriber(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        match declare_subscriber_state(zs, keyexpr, callback, options, true, None) {
            Ok(state) => {
                // No handle is left, so nothing will retract what the subscriber declared: it
                // runs in the background, its entities standing until the session ends. Its owner
                // lets go of the place at once, with no wait, and the place stays with the sample
                // closure, which holds the session's count open, so the close waits for it.
                (*state).subscriber.assume_init_read().background();
                retire_state(state);
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// Watch for advanced PUBLISHERS appearing on this subscriber's keyexpr, for
/// the session's lifetime (pico
/// `ze_advanced_subscriber_detect_publishers_background`).
///
/// A liveliness subscription on the `@adv` publisher-detection keyexpr — which
/// is what publisher detection IS on the wire: an advanced publisher declares a
/// liveliness token under `<base>/@adv/pub/...`, and detecting publishers means
/// subscribing to those tokens. Made as
/// [`crate::liveliness::z_liveliness_declare_background_subscriber`] makes its
/// subscriber, so the two cannot drift: its closure lies in a place of the
/// session's, whose owner lets go of it at once, and holds the session's count
/// open until the row lets go of it, so the close waits for it.
///
/// # Safety
/// `subscriber` must be null or a live loaned advanced subscriber; `callback`
/// must be a valid moved closure, consumed on every path; `options` must be
/// null or valid.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_detect_publishers_background(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut crate::liveliness::z_liveliness_subscriber_options_t,
) -> ZResult {
    detect_publishers_on(subscriber, None, callback, options)
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "engine-tokio")]
    use alloc::sync::Arc;

    #[cfg(feature = "engine-tokio")]
    use wz_capi_port::{LivelinessSink, SubscriberSink};
    #[cfg(feature = "engine-tokio")]
    use wz_session_core::locality::Locality;

    use super::*;

    /// The publisher-detection keyexpr is derived where every advanced subscriber derives it, and
    /// not spelled again in this file, by either detection door: a second spelling is a second
    /// place the namespace can move. The needle is assembled, so this test's own text is not a
    /// spelling of it.
    #[test]
    fn the_publisher_detection_keyexpr_is_not_spelled_here() {
        let spelling = concat!("@adv/pub/", "**\"");
        assert!(
            !include_str!("advanced.rs").contains(spelling),
            "the pico ABI spells the publisher-detection keyexpr instead of deriving it"
        );
        assert_eq!(
            wz_ext_pubsub::advanced_ke::publisher_detection_ke("demo/x"),
            concat!("demo/x/@adv/pub/", "**")
        );
    }

    /// A sample refused for want of a time answers pico's code for a timestamp it could not
    /// make (-68), whichever of the two reasons; a sample that went out, or that the write filter
    /// held back, is `Z_OK`; any other refusal stays generic.
    #[test]
    fn a_sample_refused_for_want_of_a_time_answers_picos_timestamp_code() {
        assert_eq!(advanced_publish_code(Ok(())), Z_OK);
        assert_eq!(
            advanced_publish_code(Err(PublishError::TimestampExhausted)),
            Z_ERR_TIMESTAMP_GENERATION_FAILED
        );
        assert_eq!(
            advanced_publish_code(Err(PublishError::ClockUntrusted)),
            Z_ERR_TIMESTAMP_GENERATION_FAILED
        );
        assert_eq!(
            advanced_publish_code(Err(PublishError::ExceedsCapacity)),
            Z_ERR_GENERIC
        );
        assert_eq!(
            advanced_publish_code(Err(PublishError::HeldConduit)),
            crate::result::Z_ERR_TRANSPORT_TX_FAILED,
            "a sample dropped behind a held conduit answers pico's failed send"
        );
        assert_eq!(
            advanced_publish_code(Err(PublishError::Expired)),
            crate::result::Z_ERR_TRANSPORT_TX_FAILED,
            "a sample its link took nothing of within the deadline answers pico's failed send"
        );
        assert_eq!(
            advanced_publish_code(Err(PublishError::ExceedsCacheRoom)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "a sample longer than the cache ring answers the full room's code"
        );
    }

    /// R2596 — the cache's three reply-QoS fields REACH the config, through
    /// PICO's converters.
    ///
    /// The ABI-specific half matters: pico's `Z_CONGESTION_CONTROL_BLOCK` is
    /// `1` where zenoh-c's is `0`, so a mapping that borrowed the sibling ABI's
    /// conversion would invert this value and still compile. The fixture
    /// therefore asks for BLOCK by pico's spelling and asserts the typed
    /// `Block` comes out.
    #[test]
    fn the_cache_reply_qos_options_reach_the_cache_config() {
        // SAFETY: a zeroed options struct is a valid writable target for the
        // default fill, which overwrites every field before any read.
        let mut options: ze_advanced_publisher_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        options.cache.congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
        options.cache.priority = crate::qos::Z_PRIORITY_DEFAULT;
        options.cache.is_express = true;

        // SAFETY: `options` is live and fully initialised on this frame.
        let mapped = unsafe { advanced_publisher_options(&options) };
        let cache = mapped.cache.expect("an enabled cache maps to a config");
        assert_eq!(cache.max_samples, 4);
        assert_eq!(
            cache.replies_config.congestion_control,
            wz_session_core::qos::CongestionControl::Block,
            "pico spells BLOCK as 1; reading it as zenoh-c's 0 would invert this"
        );
        assert_eq!(
            cache.replies_config.priority,
            wz_session_core::qos::Priority::Data
        );
        assert!(cache.replies_config.is_express);
    }

    /// A miss closure that does nothing — only its MEMBERSHIP in the set is
    /// graded below, never a call.
    #[cfg(feature = "engine-tokio")]
    unsafe extern "C" fn ignore_miss(_miss: *const ze_miss_t, _ctx: *mut c_void) {}

    #[cfg(feature = "engine-tokio")]
    fn moved_miss_closure() -> ze_moved_closure_miss_t {
        ze_moved_closure_miss_t {
            _this: ze_owned_closure_miss_t {
                context: std::ptr::null_mut(),
                call: Some(ignore_miss),
                drop: None,
            },
        }
    }

    /// An advanced subscriber on the port of a face-less tokio session, in a place whose kept part
    /// holds the engine whose session's rows its miss listeners are. The subscriber's callback is a Rust closure, which
    /// holds no C context, so its state waits for nothing of its own.
    #[cfg(feature = "engine-tokio")]
    fn face_less_subscriber(
        shared: &Arc<wz_capi_core::faces::SharedSession>,
    ) -> ze_owned_advanced_subscriber_t {
        let engine = shared.as_engine();
        let subscriber = EngineSubscriber::declare(
            &engine,
            "demo/data",
            AdvancedSubscriberOptions::new(),
            |_| {},
        )
        .expect("a plain subscriber declares on a session with no face");
        let slot = crate::object_slot::Slot::<AdvSubPlace>::take_entity(
            &engine,
            crate::object_slot::Kind::AdvancedSubscriber,
        )
        .expect("a place for an advanced subscriber");
        let write_state = |at: NonNull<AdvSubState>| {
            // SAFETY: the place `write_at` hands is valid for writes of the state and holds none.
            unsafe {
                at.as_ptr().write(AdvSubState {
                    subscriber: core::mem::MaybeUninit::new(subscriber),
                    loaned_keyexpr: crate::abi::z_loaned_keyexpr_t::borrowed(std::ptr::null(), 0),
                    session: None,
                })
            }
        };
        // The C closure kept beside the state is counted in nothing and taken out by nothing: the
        // subscriber's callback is the Rust closure above.
        let write_kept = |at: NonNull<AdvSubKept>| {
            // SAFETY: as above, for what the place keeps past the state.
            unsafe {
                AdvSubKept::write_in(
                    at,
                    SampleKept::new(CClosure::uncounted(std::ptr::null_mut(), None, None), None),
                    engine,
                )
            }
        };
        // SAFETY: the slot hands a place valid for writes of an `AdvSubPlace`, holding none, and
        // the two writers write it whole.
        let state = unsafe {
            slot.fill_in_place(|at| {
                crate::object_slot::Answering::write_at(at, write_state, write_kept)
            })
        };
        ze_owned_advanced_subscriber_t {
            handle: state.cast::<c_void>(),
            _pad: [0u8; SUBSCRIBER_PAD],
        }
    }

    /// The listeners the session's rows hold under `owner` for the subscriber whose place `handle`
    /// names.
    ///
    /// # Safety
    /// The subscriber's handle, or a handle of one of its listeners, holds the place.
    #[cfg(feature = "engine-tokio")]
    unsafe fn declared_in(handle: *mut c_void, owner: usize) -> usize {
        let state = handle.cast::<AdvSubState>();
        // SAFETY: the caller's.
        unsafe { listener_rows(state) }.map_or(0, |rows| rows.declared(owner))
    }

    /// The owner the listener rows of the subscriber whose place `handle` names are kept under.
    ///
    /// # Safety
    /// `handle` is a live subscriber's handle.
    #[cfg(feature = "engine-tokio")]
    unsafe fn owner_in(handle: *mut c_void) -> usize {
        // SAFETY: the caller's.
        unsafe { owner_of(handle.cast::<AdvSubState>()) }.expect("a declared subscription")
    }

    /// A sample callback of no context that does nothing.
    #[cfg(feature = "engine-tokio")]
    unsafe fn ignore_sample(_context: *mut c_void, _sample: &wz_session_core::sink::SampleRef<'_>) {
    }

    /// A liveliness callback of no context that does nothing.
    #[cfg(feature = "engine-tokio")]
    unsafe fn ignore_change(
        _context: *mut c_void,
        _change: wz_session_core::declare::liveliness_sample::LivelinessSample<'_>,
    ) {
    }

    /// Each entity of an advanced subscriber is declared as its plain entry point declares it: the
    /// subscription and the heartbeat subscription declare the non-wild prefix of their keys, which
    /// they share, the late-publisher subscription and the token their whole keys, and the session's
    /// records hold each declaration until the last entity on it is retracted.
    ///
    /// # Control
    ///
    /// Declaring the subscription's whole key reds the first assertion; a door that keeps its own
    /// hold of a key past the declaration reds the last.
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn each_entity_declares_its_key_as_its_plain_door_does() {
        const BASE: &str = "demo/kd/asub/**";
        const DETECTION: &str = "demo/kd/asub/**/@adv/sub/zid/7/_";
        // Derived where every advanced subscriber derives it, as the file spells it nowhere.
        let publishers = wz_ext_pubsub::advanced_ke::publisher_detection_ke(BASE);
        let shared = Arc::new(
            wz_capi_core::faces::SharedSession::new(
                wz_capi_core::runtime::runtime_impl::TokioTime::new(),
                [0x11; 16].into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        );
        let engine = shared.as_engine();
        let declared = || -> std::vec::Vec<std::string::String> {
            shared
                .keyexpr_declarations()
                .into_iter()
                .map(|(_, key)| key)
                .collect()
        };
        // SAFETY: a null caller's key is a view, which lends nothing.
        let entities = unsafe {
            PlainEntities::new(
                core::ptr::null(),
                wz_session_core::WhatAmI::Peer,
                wz_session_core::link_restriction::LinkRestriction::Any,
            )
        };
        // SAFETY: the callbacks hold no context and let nothing go.
        let (samples, more_samples, changes) = unsafe {
            (
                SubscriberSink::raw(ignore_sample, core::ptr::null_mut(), None),
                SubscriberSink::raw(ignore_sample, core::ptr::null_mut(), None),
                LivelinessSink::raw(ignore_change, core::ptr::null_mut(), None),
            )
        };
        let subscription = entities
            .entity(
                &engine,
                BASE,
                EntityRole::Subscriber,
                EntityOrder::Subscriber {
                    allowed_origin: Locality::Any,
                    sink: samples,
                },
            )
            .expect("the subscription declares");
        let late = entities
            .entity(
                &engine,
                &publishers,
                EntityRole::LatePublishers,
                EntityOrder::LivelinessSubscriber {
                    history: true,
                    sink: changes,
                },
            )
            .expect("the late-publisher subscription declares");
        let heartbeat = entities
            .entity(
                &engine,
                &publishers,
                EntityRole::Heartbeat,
                EntityOrder::Subscriber {
                    allowed_origin: Locality::Any,
                    sink: more_samples,
                },
            )
            .expect("the heartbeat subscription declares");
        let token = entities
            .entity(&engine, DETECTION, EntityRole::Token, EntityOrder::Token)
            .expect("the token declares");
        assert_eq!(
            declared(),
            vec!["demo/kd/asub", publishers.as_str(), DETECTION],
            "the subscription and the heartbeat subscription share the prefix; the other two \
             declare their whole keys"
        );
        engine.undeclare_entity(subscription);
        assert_eq!(
            declared().len(),
            3,
            "the prefix outlives the subscription: the heartbeat subscription still holds it"
        );
        engine.undeclare_entity(late);
        assert_eq!(declared(), vec!["demo/kd/asub", DETECTION]);
        engine.undeclare_entity(heartbeat);
        assert_eq!(
            declared(),
            vec![DETECTION],
            "the prefix goes with its last holder"
        );
        engine.undeclare_entity(token);
        assert!(declared().is_empty(), "nothing is held past the entities");
    }

    /// Each entity of an advanced subscriber is declared by the facts of the plain kind it is, as
    /// zenoh-pico builds its advanced subscriber from its plain subscriber, liveliness subscriber
    /// and token. Turned red by a role mapped to another kind's facts in `facts_of`.
    #[test]
    fn each_entity_is_declared_by_its_plain_kinds_facts() {
        for (role, facts) in [
            (EntityRole::Subscriber, &crate::pubsub::SUBSCRIBER_FACTS),
            (EntityRole::Heartbeat, &crate::pubsub::SUBSCRIBER_FACTS),
            (
                EntityRole::LatePublishers,
                &crate::liveliness::LIVELINESS_SUBSCRIBER_FACTS,
            ),
            (EntityRole::Token, &crate::liveliness::TOKEN_FACTS),
        ] {
            assert!(
                core::ptr::eq(facts_of(role), facts),
                "{role:?} is declared by another kind's facts"
            );
        }
    }

    /// How many times the closed-session test's callbacks were let go of.
    #[cfg(feature = "engine-tokio")]
    static REFUSED_LET_GO: core::sync::atomic::AtomicUsize =
        core::sync::atomic::AtomicUsize::new(0);

    #[cfg(feature = "engine-tokio")]
    unsafe fn count_refused_let_go(_context: *mut c_void) {
        REFUSED_LET_GO.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// A closed session refuses every entity of an advanced subscriber as a refusal of the
    /// subscriber as a whole, lets go of the callback each order carried, once, and holds no key
    /// for any of them. Turned red by an `entity_refused` that answers another error, or by a
    /// refused declaration that keeps its order's callback or a key declaration.
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn a_closed_session_refuses_each_entity_and_lets_its_callback_go() {
        const BASE: &str = "demo/kd/closed/**";
        let publishers = wz_ext_pubsub::advanced_ke::publisher_detection_ke(BASE);
        let shared = Arc::new(
            wz_capi_core::faces::SharedSession::new(
                wz_capi_core::runtime::runtime_impl::TokioTime::new(),
                [0x12; 16].into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        );
        shared
            .closed_latch()
            .store(true, core::sync::atomic::Ordering::SeqCst);
        let engine = shared.as_engine();
        // SAFETY: a null caller's key is a view, which lends nothing.
        let entities = unsafe {
            PlainEntities::new(
                core::ptr::null(),
                wz_session_core::WhatAmI::Peer,
                wz_session_core::link_restriction::LinkRestriction::Any,
            )
        };
        // SAFETY: the callbacks hold no context; their let-go only counts.
        let (samples, more_samples, changes) = unsafe {
            (
                SubscriberSink::raw(
                    ignore_sample,
                    core::ptr::null_mut(),
                    Some(count_refused_let_go),
                ),
                SubscriberSink::raw(
                    ignore_sample,
                    core::ptr::null_mut(),
                    Some(count_refused_let_go),
                ),
                LivelinessSink::raw(
                    ignore_change,
                    core::ptr::null_mut(),
                    Some(count_refused_let_go),
                ),
            )
        };
        let refused =
            || HostError::Refused("the session refused a declaration the subscriber is made of");
        let answers = [
            entities.entity(
                &engine,
                BASE,
                EntityRole::Subscriber,
                EntityOrder::Subscriber {
                    allowed_origin: Locality::Any,
                    sink: samples,
                },
            ),
            entities.entity(
                &engine,
                &publishers,
                EntityRole::LatePublishers,
                EntityOrder::LivelinessSubscriber {
                    history: true,
                    sink: changes,
                },
            ),
            entities.entity(
                &engine,
                &publishers,
                EntityRole::Heartbeat,
                EntityOrder::Subscriber {
                    allowed_origin: Locality::Any,
                    sink: more_samples,
                },
            ),
            entities.entity(&engine, &publishers, EntityRole::Token, EntityOrder::Token),
        ];
        for answer in answers {
            assert_eq!(answer.err(), Some(refused()));
        }
        assert_eq!(
            REFUSED_LET_GO.load(core::sync::atomic::Ordering::SeqCst),
            3,
            "each refused order's callback is let go of, once"
        );
        assert!(
            shared.keyexpr_declarations().is_empty(),
            "a refused entity holds no key"
        );
    }

    /// The key a loaned advanced subscriber shows is read where its subscriber keeps it: the state
    /// holds no copy of its own. Turned red by a view bound to a copy of the key.
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn a_subscribers_key_view_reads_the_key_its_subscriber_keeps() {
        let shared = Arc::new(
            wz_capi_core::faces::SharedSession::new(
                wz_capi_core::runtime::runtime_impl::TokioTime::new(),
                [0x11; 16].into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        );
        let owned = face_less_subscriber(&shared);
        let state = owned.handle.cast::<AdvSubState>();
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;
        // SAFETY: `state` is the live state behind `owned`, held on this frame until the undeclare
        // below consumes it.
        unsafe {
            (*state).bind();
            let kept = (*state).subscriber().keyexpr();
            let view = advanced_subscriber_keyexpr(loaned);
            assert_eq!(crate::keyexpr::keyexpr_str(view), Some("demo/data"));
            assert_eq!(
                (*view)._start,
                kept.as_ptr(),
                "the view reads the subscriber's key"
            );
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
        }
    }

    #[cfg(feature = "engine-tokio")]
    unsafe extern "C" fn count_miss_drop(context: *mut c_void) {
        // SAFETY: the context is the `AtomicUsize` the test keeps alive past every drop.
        let count = unsafe { &*(context as *const std::sync::atomic::AtomicUsize) };
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A subscriber's undeclare retracts every miss listener it owns, background and handled, as
    /// zenoh-pico clears its miss handlers at the undeclare: both closures are let go of by the
    /// time it returns, though the handled listener's handle still keeps the place, and that
    /// handle's undeclare after it lets go of nothing more.
    ///
    /// Control: removing the `retract_owner` call of `free_advanced_subscriber` leaves both
    /// closures standing after the subscriber's undeclare.
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn a_subscribers_undeclare_retracts_its_handled_listeners_too() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let shared = Arc::new(
            wz_capi_core::faces::SharedSession::new(
                wz_capi_core::runtime::runtime_impl::TokioTime::new(),
                [0x11; 16].into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        );
        let owned = face_less_subscriber(&shared);
        let place = owned.handle;
        // SAFETY: the subscriber's handle is live.
        let owner = unsafe { owner_in(place) };
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;
        let dropped = AtomicUsize::new(0);
        let mut background = ze_moved_closure_miss_t {
            _this: ze_owned_closure_miss_t {
                context: &dropped as *const AtomicUsize as *mut c_void,
                call: Some(ignore_miss),
                drop: Some(count_miss_drop),
            },
        };
        let mut listener = ze_owned_sample_miss_listener_t::null_value();
        let owned_dropped = AtomicUsize::new(0);
        let mut owned_closure = counted_miss_closure(&owned_dropped);
        // SAFETY: `loaned` points at a live subscriber on this frame; the closures are valid
        // moved closures and `listener` is a writable local.
        unsafe {
            assert_eq!(
                ze_advanced_subscriber_declare_background_sample_miss_listener(
                    loaned,
                    &mut background
                ),
                Z_OK
            );
            assert_eq!(
                ze_advanced_subscriber_declare_sample_miss_listener(
                    loaned,
                    &mut listener,
                    &mut owned_closure
                ),
                Z_OK
            );
        }
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "held while declared");

        // SAFETY: the subscriber handle is live and consumed here.
        unsafe {
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
        }
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the background closure is released by the time the undeclare returns"
        );
        assert_eq!(
            owned_dropped.load(Ordering::SeqCst),
            1,
            "and so is the handled listener's"
        );
        assert_eq!(
            // SAFETY: the owned listener's handle holds the place.
            unsafe { declared_in(place, owner) },
            0,
            "the subscriber owns no row now"
        );
        // SAFETY: `listener` still holds its live handle.
        unsafe {
            ze_undeclare_sample_miss_listener(
                &mut listener as *mut ze_owned_sample_miss_listener_t
                    as *mut ze_moved_sample_miss_listener_t,
            );
        }
        assert_eq!(
            owned_dropped.load(Ordering::SeqCst),
            1,
            "the handle's undeclare finds its row gone and lets nothing go twice"
        );
    }

    /// R2814 — both listener forms land in the subscriber's rows, and a
    /// retracted owned listener removes only itself.
    ///
    /// # What it grades
    ///
    /// Two defects, one per form. The BACKGROUND form delegated to the owned
    /// form with a null listener handle, which the owned form refuses with
    /// `Z_ERR_NULL` after consuming the closure — so it always failed and
    /// registered nothing. And the owned form "installed into" one slot, so a
    /// second listener replaced the first and retracting the first cleared the
    /// second. The subscriber is hosted on the port of a face-less tokio session: the rows
    /// are the subject, and no face is needed to read them.
    ///
    /// # Control
    ///
    /// Restoring the background form's delegation reds the background assertion
    /// (`Z_ERR_NULL`, and one listener fewer).
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn miss_listeners_join_the_set_and_leave_it_one_at_a_time() {
        let shared = Arc::new(
            wz_capi_core::faces::SharedSession::new(
                wz_capi_core::runtime::runtime_impl::TokioTime::new(),
                [0x11; 16].into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        );
        let owned = face_less_subscriber(&shared);
        let place = owned.handle;
        // SAFETY: the subscriber's handle is live.
        let owner = unsafe { owner_in(place) };
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;

        let mut first = ze_owned_sample_miss_listener_t::null_value();
        let mut second = ze_owned_sample_miss_listener_t::null_value();
        let (mut c1, mut c2) = (moved_miss_closure(), moved_miss_closure());
        // SAFETY: `loaned` points at a live subscriber on this frame; both listener slots are
        // writable locals and the closures valid moved closures.
        unsafe {
            assert_eq!(
                ze_advanced_subscriber_declare_sample_miss_listener(loaned, &mut first, &mut c1),
                Z_OK
            );
            assert_eq!(
                ze_advanced_subscriber_declare_sample_miss_listener(loaned, &mut second, &mut c2),
                Z_OK
            );
        }
        assert_eq!(
            // SAFETY: the subscriber's handle holds the place.
            unsafe { declared_in(place, owner) },
            2,
            "a second owned listener joins the first rather than replacing it"
        );

        // SAFETY: `first` holds a live listener handle.
        let rc = unsafe {
            ze_undeclare_sample_miss_listener(
                &mut first as *mut ze_owned_sample_miss_listener_t
                    as *mut ze_moved_sample_miss_listener_t,
            )
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(
            // SAFETY: as above.
            unsafe { declared_in(place, owner) },
            1,
            "retracting one listener removes only its own entry"
        );

        let mut background = moved_miss_closure();
        // SAFETY: as above.
        let rc = unsafe {
            ze_advanced_subscriber_declare_background_sample_miss_listener(loaned, &mut background)
        };
        assert_eq!(
            // SAFETY: as above.
            (rc, unsafe { declared_in(place, owner) }),
            (Z_OK, 2),
            "the background form registers its listener and reports success"
        );

        // SAFETY: the subscriber's handle is live and consumed here; `second` still holds its
        // handle, which keeps the place, and is undeclared last, its row gone already.
        unsafe {
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
            assert_eq!(
                declared_in(place, owner),
                0,
                "the release retracts the background one and the owned one"
            );
            ze_undeclare_sample_miss_listener(
                &mut second as *mut ze_owned_sample_miss_listener_t
                    as *mut ze_moved_sample_miss_listener_t,
            );
        }
    }

    /// A miss closure that counts its drops in the `AtomicUsize` it is given.
    #[cfg(feature = "engine-tokio")]
    fn counted_miss_closure(dropped: &std::sync::atomic::AtomicUsize) -> ze_moved_closure_miss_t {
        ze_moved_closure_miss_t {
            _this: ze_owned_closure_miss_t {
                context: dropped as *const std::sync::atomic::AtomicUsize as *mut c_void,
                call: Some(ignore_miss),
                drop: Some(count_miss_drop),
            },
        }
    }

    /// Declaring an owned and a background listener and retracting the owned one take no memory:
    /// each takes a free row of the session's rows, and the owned one's handle keeps its row's name
    /// and the place in its own words.
    ///
    /// # Control
    ///
    /// A handle boxed again, or a closure in an `Arc` of its own, counts an allocation.
    #[cfg(all(feature = "engine-tokio", feature = "connectivity"))]
    #[test]
    fn declaring_and_retracting_miss_listeners_takes_no_memory() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let shared = Arc::new(
            wz_capi_core::faces::SharedSession::new(
                wz_capi_core::runtime::runtime_impl::TokioTime::new(),
                [0x11; 16].into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        );
        let owned = face_less_subscriber(&shared);
        let place = owned.handle;
        // SAFETY: the subscriber's handle is live.
        let owner = unsafe { owner_in(place) };
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;
        let mut listener = ze_owned_sample_miss_listener_t::null_value();
        let background_dropped = AtomicUsize::new(0);
        let (mut owned_closure, mut background) = (
            moved_miss_closure(),
            counted_miss_closure(&background_dropped),
        );
        let mut codes = (Z_ERR_GENERIC, Z_ERR_GENERIC);
        let taken = crate::connectivity::tests::allocations(|| {
            // SAFETY: `loaned` points at a live subscriber on this frame; the closures are valid
            // moved closures and `listener` a writable local, whose handle is retracted here.
            unsafe {
                codes.0 = ze_advanced_subscriber_declare_sample_miss_listener(
                    loaned,
                    &mut listener,
                    &mut owned_closure,
                );
                codes.1 = ze_advanced_subscriber_declare_background_sample_miss_listener(
                    loaned,
                    &mut background,
                );
                ze_undeclare_sample_miss_listener(
                    &mut listener as *mut ze_owned_sample_miss_listener_t
                        as *mut ze_moved_sample_miss_listener_t,
                );
            }
        });
        assert_eq!(codes, (Z_OK, Z_OK));
        assert_eq!(taken, 0, "a listener takes a row and no memory");
        assert_eq!(
            // SAFETY: the subscriber's handle holds the place.
            unsafe { declared_in(place, owner) },
            1,
            "the background listener stays until its subscriber goes"
        );
        // SAFETY: the subscriber handle is live and consumed here.
        unsafe {
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
        }
        assert_eq!(
            background_dropped.load(Ordering::SeqCst),
            1,
            "the subscriber's undeclare let the background listener go"
        );
    }

    /// With `MAX_SAMPLE_MISS_LISTENERS` declared for one subscriber a listener of either form is
    /// refused with `Z_ERR_SYSTEM_OUT_OF_MEMORY` and its closure let go of at once, though the
    /// session's rows grow, and a retracted listener makes room for the next one.
    ///
    /// # Control
    ///
    /// A declaration that hands `insert` no bound, or a bound past the subscriber's listeners,
    /// takes the one past them; a refused closure that is not let go of breaks the drop counts.
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn one_past_the_listeners_of_a_subscriber_is_refused() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let shared = Arc::new(
            wz_capi_core::faces::SharedSession::new(
                wz_capi_core::runtime::runtime_impl::TokioTime::new(),
                [0x11; 16].into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        );
        let owned = face_less_subscriber(&shared);
        let place = owned.handle;
        // SAFETY: the subscriber's handle is live.
        let owner = unsafe { owner_in(place) };
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;
        let bound = wz_session_core::caps::MAX_SAMPLE_MISS_LISTENERS;
        let dropped = AtomicUsize::new(0);
        let mut listeners: alloc::vec::Vec<ze_owned_sample_miss_listener_t> = (0..bound)
            .map(|_| ze_owned_sample_miss_listener_t::null_value())
            .collect();
        // SAFETY: `loaned` points at a live subscriber on this frame; every listener slot is a
        // writable element of `listeners`, each retracted once below, and the subscriber goes last.
        unsafe {
            for listener in listeners.iter_mut() {
                let mut closure = counted_miss_closure(&dropped);
                assert_eq!(
                    ze_advanced_subscriber_declare_sample_miss_listener(
                        loaned,
                        listener,
                        &mut closure
                    ),
                    Z_OK
                );
            }
            assert_eq!(declared_in(place, owner), bound);

            let mut past = ze_owned_sample_miss_listener_t::null_value();
            let mut closure = counted_miss_closure(&dropped);
            assert_eq!(
                ze_advanced_subscriber_declare_sample_miss_listener(
                    loaned,
                    &mut past,
                    &mut closure
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(past.handle.is_null(), "a refused listener has no handle");
            assert_eq!(
                dropped.load(Ordering::SeqCst),
                1,
                "its closure is let go of at once"
            );
            let mut background = counted_miss_closure(&dropped);
            assert_eq!(
                ze_advanced_subscriber_declare_background_sample_miss_listener(
                    loaned,
                    &mut background
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(dropped.load(Ordering::SeqCst), 2);

            let first = listeners.first_mut().expect("at least one listener");
            ze_undeclare_sample_miss_listener(
                &mut *first as *mut ze_owned_sample_miss_listener_t
                    as *mut ze_moved_sample_miss_listener_t,
            );
            assert_eq!(dropped.load(Ordering::SeqCst), 3);
            let mut again = counted_miss_closure(&dropped);
            assert_eq!(
                ze_advanced_subscriber_declare_sample_miss_listener(loaned, first, &mut again),
                Z_OK,
                "the retracted listener makes room for the next one"
            );

            for listener in listeners.iter_mut() {
                ze_undeclare_sample_miss_listener(
                    listener as *mut ze_owned_sample_miss_listener_t
                        as *mut ze_moved_sample_miss_listener_t,
                );
            }
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
        }
        assert_eq!(dropped.load(Ordering::SeqCst), bound.saturating_add(3));
    }

    /// The losses door refuses a struct short of the struct `Z_EINVAL` and one of no subscriber
    /// `Z_ERR_NULL`, writing nothing. Turned red by a door that reads the subscriber first.
    #[test]
    fn the_losses_door_refuses_a_short_struct_or_no_subscriber() {
        let door = |at: *mut zext_advanced_subscriber_losses_t| {
            // SAFETY: a null subscriber is the case under test; `at` is null or the test's struct.
            unsafe { zext_advanced_subscriber_get_losses(core::ptr::null(), at) }
        };
        crate::sized::a_short_struct_is_refused_untouched::<zext_advanced_subscriber_losses_t, _>(
            door, Z_EINVAL,
        );
        let mut out = zext_advanced_subscriber_losses_t {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: core::mem::size_of::<zext_advanced_subscriber_losses_t>(),
            unattributed: 7,
        };
        let before = out;
        assert_eq!(door(&mut out), Z_ERR_NULL, "no subscriber");
        assert_eq!(out, before, "a refusal writes nothing");
        assert_eq!(door(core::ptr::null_mut()), Z_ERR_NULL, "no struct");
    }

    /// R2815 — `subscriber_detection` and its metadata REACH the wz options.
    /// Both were declared and read by nothing, so a C program asking to be
    /// detectable got no token. The default fill is the control: it leaves
    /// detection off, and the mapping must say so too.
    ///
    /// Control: deleting the mapping block reds the second assertion.
    #[test]
    fn subscriber_detection_options_reach_the_wz_options() {
        // SAFETY: a zeroed struct is a valid writable target for the fill.
        let mut options: ze_advanced_subscriber_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        // SAFETY: `options` is live and fully initialised on this frame.
        let off = unsafe { advanced_subscriber_options(&options) };
        assert!(
            off.subscriber_detection.is_none(),
            "the default asks for no detection"
        );

        let meta = "room/kitchen";
        let loaned = crate::abi::z_loaned_keyexpr_t::borrowed(meta.as_ptr(), meta.len());
        options.subscriber_detection = true;
        options.subscriber_detection_metadata = &loaned;
        // SAFETY: as above; `loaned` borrows `meta`, which outlives the call.
        let on = unsafe { advanced_subscriber_options(&options) };
        let detection = on
            .subscriber_detection
            .expect("subscriber_detection = true maps to a detection config");
        assert_eq!(detection.metadata.as_deref(), Some("room/kitchen"));
    }

    /// A session's advanced subscriber keeps each source, as zenoh-pico's does, unless the
    /// session's `advanced-source-retention` policy is on, and a build without the capability
    /// refuses it on. Turned red by a sweep that reads the build alone (`sweeps_sources`).
    #[test]
    fn a_subscriber_sweeps_its_sources_only_under_its_policy() {
        use wz_session_core::policy::{AdvancedSourceRetention, SessionPolicy};
        let mut policy = SessionPolicy::defaults();
        policy
            .select_advanced_source_retention(AdvancedSourceRetention::Off)
            .expect("every build admits advanced-source-retention off");
        assert!(!sweeps_sources(&policy), "off, as zenoh-pico's subscriber");
        #[cfg(feature = "advanced-source-retention")]
        {
            policy
                .select_advanced_source_retention(AdvancedSourceRetention::On)
                .expect("a build carrying advanced-source-retention admits it on");
            assert!(sweeps_sources(&policy));
        }
        #[cfg(not(feature = "advanced-source-retention"))]
        assert!(
            policy
                .select_advanced_source_retention(AdvancedSourceRetention::On)
                .is_err(),
            "a build without the capability refuses it on"
        );
    }

    /// The door's subscriber follows zenoh-pico's rules, given options or none: its keys spell a
    /// zid as zenoh-pico does and it reads a publisher's as zenoh-pico does. Turned red by
    /// `advanced_subscriber_options` leaving zenoh's default, or setting it only past the null
    /// check.
    #[test]
    fn the_doors_subscriber_follows_zenoh_picos_contract() {
        use wz_ext_pubsub::advanced_contract::AdvancedContract;
        // SAFETY: a zeroed struct is a valid writable target for the fill.
        let mut options: ze_advanced_subscriber_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        // SAFETY: `options` is live and fully initialised on this frame; null is no options.
        let (given, none) = unsafe {
            (
                advanced_subscriber_options(&options),
                advanced_subscriber_options(core::ptr::null()),
            )
        };
        assert_eq!(given.contract, AdvancedContract::ZenohPico);
        assert_eq!(none.contract, AdvancedContract::ZenohPico);
    }

    /// The door's subscriber runs its periodic gets as its build says, one job for each source in
    /// the zenoh-pico preset, as zenoh-pico does, and one from the declaration with
    /// `advanced-periodic-at-declare`, and takes its period whether or not it recovers, as
    /// zenoh-pico reads it. Turned red by the door handing one way whatever its build names, or
    /// reading the period only inside the recovery.
    #[test]
    fn the_doors_periodic_gets_follow_its_build_and_its_period() {
        let jobs = if cfg!(feature = "advanced-periodic-at-declare") {
            PeriodicJobs::AtDeclare
        } else {
            PeriodicJobs::PerSource
        };
        // SAFETY: a zeroed struct is a valid writable target for the fill.
        let mut options: ze_advanced_subscriber_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        // SAFETY: `options` is live and fully initialised on this frame; null is no options.
        let (given, none) = unsafe {
            (
                advanced_subscriber_options(&options),
                advanced_subscriber_options(core::ptr::null()),
            )
        };
        assert_eq!(given.periodic_jobs, jobs);
        assert_eq!(none.periodic_jobs, jobs);
        assert_eq!(
            given.periodic_queries_period(),
            None,
            "the default asks no period"
        );

        let period = Duration::from_millis(250);
        options
            .recovery
            .last_sample_miss_detection
            .periodic_queries_period_ms = 250;
        // SAFETY: as above.
        let plain = unsafe { advanced_subscriber_options(&options) };
        assert!(plain.recovery.is_none(), "the default does not recover");
        assert_eq!(
            plain.periodic_queries_period(),
            Some(period),
            "a subscriber that does not recover is asked each period too"
        );

        options.recovery.is_enabled = true;
        options.recovery.last_sample_miss_detection.is_enabled = true;
        // SAFETY: as above.
        let recovering = unsafe { advanced_subscriber_options(&options) };
        let recovery = recovering.recovery.expect("recovery asked for");
        assert!(
            !recovery.heartbeat(),
            "a period is not the beacon's trigger"
        );
        assert_eq!(recovering.periodic_queries_period(), Some(period));

        options
            .recovery
            .last_sample_miss_detection
            .periodic_queries_period_ms = 0;
        // SAFETY: as above.
        let beacon = unsafe { advanced_subscriber_options(&options) };
        assert!(beacon.recovery.expect("recovery asked for").heartbeat());
        assert_eq!(beacon.periodic_queries_period(), None);
    }

    /// The DEFAULT a pico caller gets is pico's own — `Drop`, from
    /// `z_internal_congestion_control_default_push()` — not zenoh-ext's
    /// `Block`. Measured in `vendor/zenoh-pico/src/api/advanced_publisher.c`.
    #[test]
    fn the_pico_options_default_is_drop_not_the_rust_builders_block() {
        // SAFETY: a zeroed struct is a valid writable target for the fill.
        let mut cache: ze_advanced_publisher_cache_options_t = unsafe { std::mem::zeroed() };
        cache.is_express = true;
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_publisher_cache_options_default(&mut cache) };
        assert_eq!(
            cache.congestion_control,
            crate::qos::Z_CONGESTION_CONTROL_DROP
        );
        assert_eq!(cache.priority, crate::qos::Z_PRIORITY_DEFAULT);
        assert!(!cache.is_express);
    }

    /// An advanced publisher declared on a key a row of its session's table includes takes the
    /// row's set, and so does every part of it, whose `@adv` keys no row includes: its token, its
    /// cache's queryable and its heartbeat's publisher. A publisher on a key no row includes, and
    /// each part of it, keeps none (the CONTROL). Turned red by a door that reads no table
    /// (`ze_declare_advanced_publisher`) or a part declared on every link (`Block::begin`,
    /// `Block::declare_rest`).
    #[cfg(all(
        feature = "entity-link-table",
        feature = "link-set-reads",
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits"
    ))]
    #[test]
    fn an_advanced_publisher_and_every_part_of_it_take_the_set_of_its_key() {
        use crate::link_sets::tests::sessions::{close, config_for, key, listen_locator};
        use crate::link_sets::zext_link_set_t;
        use crate::link_table::{zext_config_set_entity_links, zext_entity_links_row_t};
        use crate::session::{engine_held, session_handle};
        use crate::{
            z_config_loan_mut, z_config_move, z_open, z_owned_session_t, z_session_loan,
            Z_CONFIG_LISTEN_KEY,
        };
        use wz_session_core::link_restriction::LinkRestriction;

        let rows = [zext_entity_links_row_t {
            keyexpr: c"demo/adv/table/**".as_ptr(),
            reserved_keyexpr: Default::default(),
            links: zext_link_set_t { slots: 1 << 1 },
        }];
        let one = LinkRestriction::only([1]).expect("one slot");
        // SAFETY: every pointer is to a live value of this frame, the rows outliving the session;
        // each owned block starts null and is let go of once below.
        unsafe {
            let mut config = config_for(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"on");
            assert_eq!(
                zext_config_set_entity_links(
                    z_config_loan_mut(&mut config),
                    rows.as_ptr(),
                    rows.len()
                ),
                Z_OK
            );
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
                Z_OK
            );
            let zs = z_session_loan(&session);
            let engine =
                engine_held(session_handle(zs).expect("an open session has its handle")).clone();
            let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options.cache.is_enabled = true;
            options.cache.max_samples = 2;
            options.publisher_detection = true;
            options.sample_miss_detection.is_enabled = true;
            options.sample_miss_detection.heartbeat_mode =
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
            options.sample_miss_detection.heartbeat_period_ms = 60_000;
            for (text, expected) in [
                ("demo/adv/table/p", one),
                ("demo/adv/other", LinkRestriction::Any),
            ] {
                let on = key(text);
                let mut publisher = ze_owned_advanced_publisher_t::null_value();
                assert_eq!(
                    ze_declare_advanced_publisher(zs, &mut publisher, &on, &options),
                    Z_OK
                );
                let state = publisher.handle.cast::<AdvPubState>();
                assert_eq!(
                    (*state).publisher.filter_on(&engine).link_set(),
                    Some(expected),
                    "the publisher on {text}"
                );
                assert_eq!(
                    crate::advanced_block::part_sets(&(*state).block, state, &engine),
                    [Some(expected); 3],
                    "every part of the publisher on {text}"
                );
                assert_eq!(
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
                    Z_OK
                );
            }
            drop(engine);
            close(session);
        }
    }

    /// An advanced publisher lies in a place of its session's from its declaration to its
    /// undeclare, and a session with every place held refuses one with nothing declared and no
    /// handle written. Turned red by a publisher that takes memory of its own instead of a place,
    /// or keeps its place past its undeclare.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn an_advanced_publisher_lies_in_a_place_of_its_session() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many advanced publisher places `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let places = free(&engine);
        assert!(places > 0, "the session's limit admits advanced publishers");

        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed =
            unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv".as_ptr()) };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults.
        let code =
            unsafe { ze_declare_advanced_publisher(loaned, &mut publisher, ke, core::ptr::null()) };
        assert_eq!(code, Z_OK);
        assert_eq!(free(&engine), places - 1, "the publisher holds one place");
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        assert_eq!(free(&engine), places, "its undeclare gives the place back");

        let held: alloc::vec::Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::AdvancedPublisher))
                .collect();
        // SAFETY: as the declaration above.
        let code =
            unsafe { ze_declare_advanced_publisher(loaned, &mut publisher, ke, core::ptr::null()) };
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(
            publisher.handle.is_null(),
            "a refused publisher hands nothing back"
        );
        drop(held);

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The `@adv` key a publisher's metadata ends is judged by its session's outbound key gate,
    /// as the publisher's own key is: a key a zenoh-pico peer's canonizer aborts on is refused with
    /// nothing declared where the gate judges keys (`outbound-key-canon`, under the session's
    /// policy), and declared as zenoh-pico declares it where it judges none. Turned red by a
    /// judgement of the `@adv` key that reads no gate (`advanced_block.rs`, `Block::begin`), or
    /// by one that reads none of it.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn an_adv_key_a_peer_aborts_on_is_refused_only_by_the_gate() {
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: views are plain data, the texts live C strings, and the options are written by
        // their default before they are read; every pointer handed over lives through the call.
        unsafe {
            let loaned = z_session_loan(&session);
            let mut key: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            let mut meta: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut key, c"demo/adv/meta".as_ptr()),
                Z_OK
            );
            // In canon form, so the view takes it; the canonizer of a zenoh-pico peer aborts on a
            // key that ends with it.
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut meta, c"**/c/*".as_ptr()),
                Z_OK
            );
            let mut options = core::mem::MaybeUninit::<ze_advanced_publisher_options_t>::uninit();
            ze_advanced_publisher_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.publisher_detection = true;
            options.publisher_detection_metadata = crate::keyexpr::z_view_keyexpr_loan(&meta);
            let judges = crate::session::session_handle(loaned)
                .expect("a live session")
                .ext
                .key_gate()
                .judges();
            let mut publisher = ze_owned_advanced_publisher_t::null_value();
            let code = ze_declare_advanced_publisher(
                loaned,
                &mut publisher,
                crate::keyexpr::z_view_keyexpr_loan(&key),
                &options,
            );
            if judges {
                assert_eq!(code, Z_EINVAL);
                assert!(
                    publisher.handle.is_null(),
                    "a refused publisher hands nothing back"
                );
            } else {
                assert_eq!(code, Z_OK);
                let code =
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
                assert_eq!(code, Z_OK);
            }
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A cached advanced publisher's cache is data of its place, which the cache's queryable keeps
    /// while it stands and reads the session's ring through: the publisher's engine counts are the
    /// place's lender's and the one of the publisher's key the cache keeps (its text holds the
    /// engine, as every kept key's does), so the key is retracted after the cache's records, as
    /// zenoh-pico's is; the ring is reached through no count of its own, and the undeclare gives
    /// the place and both counts back.
    ///
    /// # Control
    ///
    /// A cache that keeps a reach of the ring with a count of its own reds the first assertion; a
    /// queryable whose keep of the place is never let go of reds the second.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_cached_publishers_cache_is_data_of_its_place() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, EngineHold,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let free = |engine: &EngineHold| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let places = free(&engine);
        let before = EngineHold::holders(&engine);
        // SAFETY: the options are plain data, filled by their default before they are read.
        let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.cache.is_enabled = true;
        options.cache.max_samples = 2;
        let mut publisher = declared_advanced_publisher(loaned, c"demo/adv/cached", &options);
        assert_eq!(
            EngineHold::holders(&engine) - before,
            2,
            "the place's lender and the key the cache keeps hold the engine, the ring reach none"
        );
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        assert_eq!(
            free(&engine),
            places,
            "the queryable let go of its keep, and the place went back"
        );
        assert_eq!(EngineHold::holders(&engine), before);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A cached publisher's cache reads a query's `_time` as its session's `advanced-time-grammar`
    /// policy says: as zenoh-pico's cache where it is off, as by default, and with zenoh's whole
    /// grammar where the session states it on; a build without the capability refuses it on.
    /// Turned red by a cache that reads the build's grammar whatever its session says
    /// (`time_grammar` in `ze_declare_advanced_publisher`).
    #[cfg(all(
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "config-policy"
    ))]
    #[test]
    fn a_cached_publishers_cache_reads_time_by_its_sessions_policy() {
        use crate::session::{
            listening_on_loopback_with, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        for on in [false, true] {
            let mut stated = Z_OK;
            let mut session = listening_on_loopback_with(|config| {
                if on {
                    // SAFETY: the config is live for the call; the strings are C strings.
                    stated = unsafe {
                        crate::config_policy::zext_config_set_policy(
                            config,
                            c"advanced-time-grammar".as_ptr(),
                            c"on".as_ptr(),
                        )
                    };
                }
            });
            assert_eq!(
                stated == Z_OK,
                !on || cfg!(feature = "advanced-time-grammar"),
                "a build without the capability refuses it on"
            );
            let reads = on && cfg!(feature = "advanced-time-grammar");
            // SAFETY: the session is live and owned by this frame.
            let loaned = unsafe { z_session_loan(&session) };
            // SAFETY: as above.
            let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
            assert_eq!(handle.ext.time_grammar, reads, "on: {on}");
            // SAFETY: the options are plain data, filled by their default before they are read.
            let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
            // SAFETY: as above.
            unsafe { ze_advanced_publisher_options_default(&mut options) };
            options.cache.is_enabled = true;
            let mut publisher = declared_advanced_publisher(loaned, c"demo/adv/grammar", &options);
            // SAFETY: the publisher is live until its undeclare below.
            let grammar =
                unsafe { crate::advanced_block::cache_reads_time_grammar(publisher.handle.cast()) };
            assert_eq!(grammar, reads, "on: {on}");
            // SAFETY: the publisher is live and owned here, and given up by this call.
            let code = unsafe {
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher))
            };
            assert_eq!(code, Z_OK);
            // SAFETY: the session is live and owned here, and given up by this call.
            unsafe { z_session_drop(z_session_move(&mut session)) };
        }
    }

    /// An advanced publisher holds its session's engine through its place alone: its publisher,
    /// its block and its liveliness token are used and retracted on the count the place's lender
    /// keeps, and its undeclare gives it back. Turned red by a state, a block or a token that keeps
    /// a count of the engine of its own, or an undeclare that leaves one held.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn an_advanced_publisher_holds_its_engine_through_its_place_alone() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, EngineHold,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let before = EngineHold::holders(&engine);
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/held".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        // SAFETY: the options are plain data, filled by their default before they are read.
        let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.publisher_detection = true;
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live.
        let code = unsafe { ze_declare_advanced_publisher(loaned, &mut publisher, ke, &options) };
        assert_eq!(code, Z_OK);
        assert_eq!(
            EngineHold::holders(&engine) - before,
            1,
            "the place's lender holds the engine, the state and the token do not"
        );
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        assert_eq!(
            EngineHold::holders(&engine),
            before,
            "the undeclare gave both counts back"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Declare an advanced publisher on `key` of the session `loaned` with `options`, answering its
    /// owned handle.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    fn declared_advanced_publisher(
        loaned: *const z_loaned_session_t,
        key: &core::ffi::CStr,
        options: &ze_advanced_publisher_options_t,
    ) -> ze_owned_advanced_publisher_t {
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut view, key.as_ptr()) };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the declaration, which copies the key.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live.
        let code = unsafe { ze_declare_advanced_publisher(loaned, &mut publisher, ke, options) };
        assert_eq!(code, Z_OK);
        publisher
    }

    /// Options with miss detection on, and a heartbeat of `mode` an hour apart, so no run of its
    /// job falls inside a test.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    fn sequenced_options(
        mode: ze_advanced_publisher_heartbeat_mode_t,
    ) -> ze_advanced_publisher_options_t {
        // SAFETY: the options are plain data, filled by their default before they are read.
        let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.sample_miss_detection.is_enabled = true;
        options.sample_miss_detection.heartbeat_mode = mode;
        options.sample_miss_detection.heartbeat_period_ms = 3_600_000;
        options
    }

    /// A put and a delete take their numbers from one counter in order: two puts and a delete
    /// leave the next number at 3. Turned red by a delete that takes no number (2), or a put that
    /// takes one twice.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn the_sequenced_block_numbers_puts_and_deletes_from_one_counter() {
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        let mut publisher = declared_advanced_publisher(
            loaned,
            c"demo/adv/numbered",
            &sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE),
        );
        let state = publisher.handle.cast::<AdvPubState>();
        // SAFETY: the publisher is live and its place stands until its undeclare below.
        let engine = unsafe { crate::object_slot::entity_engine(state) };
        // SAFETY: as above.
        let held = unsafe { &*state };
        assert_eq!(held.block.next_number(), Some(0));
        assert!(!held.block.has_job(), "no heartbeat asked, no job");
        for _ in 0..2 {
            assert_eq!(
                held.block.publish(
                    &held.publisher,
                    engine,
                    b"x",
                    None,
                    None,
                    wz_session_core::sample::SampleKind::Put
                ),
                Ok(())
            );
        }
        // SAFETY: the loan names the live publisher; null options are pico's defaults.
        let code = unsafe {
            ze_advanced_publisher_delete(ze_advanced_publisher_loan(&publisher), core::ptr::null())
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            held.block.next_number(),
            Some(3),
            "the delete took the third"
        );
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The heartbeat's job, periodic, sends every run, before the first sample too, as zenoh-pico's
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @ `publish = true;`); sporadic, only when a
    /// sample was published since its last beacon, so none before the first. Turned red by the
    /// mode's test in the job's run, or by a periodic beacon held back until the first sample.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_sporadic_beacon_sends_only_when_the_counter_moved() {
        use crate::session::{
            listening_on_loopback_with, z_session_drop, z_session_loan, z_session_move,
        };

        // The heartbeat's publisher is a second publisher of the session, past the one a session
        // opens with unless its config states more, as zenoh-pico's heartbeat publisher is a
        // second `z_declare_publisher`.
        let mut session = listening_on_loopback_with(|config| {
            // SAFETY: `config` is the live config the open is about to consume.
            let stated = unsafe {
                crate::config::zp_config_insert(
                    config,
                    crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                    c"MAX_PUBLISHERS=2".as_ptr(),
                )
            };
            assert_eq!(stated, Z_OK);
        });
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        for (mode, sporadic) in [
            (ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC, false),
            (ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC, true),
        ] {
            let mut publisher =
                declared_advanced_publisher(loaned, c"demo/adv/beacon", &sequenced_options(mode));
            let state = publisher.handle.cast::<AdvPubState>();
            // SAFETY: the publisher is live and its place stands until its undeclare below.
            let engine = unsafe { crate::object_slot::entity_engine(state) };
            // SAFETY: as above.
            let held = unsafe { &*state };
            assert!(held.block.has_job(), "the heartbeat's job stands");
            // SAFETY: as above.
            let beat = || unsafe { crate::advanced_block::beat_at(state) };
            let put = || {
                held.block.publish(
                    &held.publisher,
                    engine,
                    b"x",
                    None,
                    None,
                    wz_session_core::sample::SampleKind::Put,
                )
            };
            assert_eq!(beat(), !sporadic, "nothing published yet");
            assert_eq!(put(), Ok(()));
            assert!(beat(), "a sample was published (sporadic: {sporadic})");
            assert_eq!(beat(), !sporadic, "nothing published since the last beacon");
            assert_eq!(put(), Ok(()));
            assert!(beat(), "the counter moved (sporadic: {sporadic})");
            // SAFETY: the publisher is live and owned here, and given up by this call.
            let code = unsafe {
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher))
            };
            assert_eq!(code, Z_OK);
        }
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Counts the releases of lent bytes whose context is an `AtomicUsize`.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    unsafe extern "C" fn count_release(_bytes: *mut c_void, context: *mut c_void) {
        // SAFETY: the context is the `AtomicUsize` the test keeps alive past every release.
        let count = unsafe { &*(context as *const std::sync::atomic::AtomicUsize) };
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A storage bundle lending `words` to a history whose full cache handles a new sample by
    /// `overflow`, its release counted in `released`.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    fn lent_storage(
        words: &mut [u64],
        overflow: u8,
        released: &std::sync::atomic::AtomicUsize,
    ) -> crate::history_storage::zext_history_storage_t {
        crate::history_storage::zext_history_storage_t {
            bytes: words.as_mut_ptr().cast(),
            len: core::mem::size_of_val(words),
            release: Some(count_release),
            release_context: core::ptr::from_ref(released).cast_mut().cast(),
            overflow,
            reserved: [0; 7],
        }
    }

    /// The publisher options that lend `storage`.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    fn lending_publisher(
        storage: crate::history_storage::zext_history_storage_t,
    ) -> crate::history_storage::zext_advanced_publisher_options_t {
        crate::history_storage::zext_advanced_publisher_options_t {
            storage,
            ..crate::history_storage::zext_advanced_publisher_options_t::DEFAULT
        }
    }

    /// The subscriber options that lend `storage`.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    fn lending_subscriber(
        storage: crate::history_storage::zext_history_storage_t,
    ) -> crate::history_storage::zext_advanced_subscriber_options_t {
        crate::history_storage::zext_advanced_subscriber_options_t {
            storage,
            ..crate::history_storage::zext_advanced_subscriber_options_t::DEFAULT
        }
    }

    /// A cached publisher declared over lent bytes that refuse a new sample keeps its samples
    /// there: its puts past its depth are refused before they are numbered, the bytes hold its
    /// records, and its undeclare gives the bytes back once, before it returns. Turned red by a
    /// lent publisher whose cache lies in the session's ring, or an undeclare that does not
    /// release the bytes.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_publisher_over_lent_bytes_keeps_its_depth_there_and_gives_them_back_at_its_undeclare() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::history_storage::{zext_declare_advanced_publisher, ZEXT_HISTORY_REFUSE_NEW};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let released = AtomicUsize::new(0);
        let mut words = vec![0u64; 128];
        let ext = lending_publisher(lent_storage(&mut words, ZEXT_HISTORY_REFUSE_NEW, &released));
        let mut options = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE);
        options.cache.is_enabled = true;
        options.cache.max_samples = 2;
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/lent".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the declaration, which copies the key.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live, and `words` outlives the publisher.
        let code =
            unsafe { zext_declare_advanced_publisher(loaned, &mut publisher, ke, &options, &ext) };
        assert_eq!(code, Z_OK);
        let state = publisher.handle.cast::<AdvPubState>();
        // SAFETY: the publisher is live and its place stands until its undeclare below.
        let held = unsafe { &*state };
        let put = || {
            held.block.publish(
                &held.publisher,
                &engine,
                b"x",
                None,
                None,
                wz_session_core::sample::SampleKind::Put,
            )
        };
        assert_eq!(put(), Ok(()));
        assert_eq!(put(), Ok(()));
        assert_eq!(put(), Err(PublishError::ExceedsCacheRoom));
        assert_eq!(
            held.block.next_number(),
            Some(2),
            "the refused put took no number"
        );
        assert_eq!(
            advanced_publish_code(put()),
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "the door's answer"
        );
        assert!(
            words.iter().any(|word| *word != 0),
            "the samples were written into the lent bytes"
        );
        assert_eq!(released.load(Ordering::SeqCst), 0, "held while declared");
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        assert_eq!(
            released.load(Ordering::SeqCst),
            1,
            "released by the undeclare"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Lent bytes the declaration refuses are released before the door answers: options with no
    /// cache, a null handle, a session with every place held; options the size rule refuses are
    /// not released, as their members are not read, and a storage of null bytes with a release
    /// named lends nothing and is refused unreleased; null options declare as pico's door does,
    /// releasing nothing. Turned red by a refusal path that returns with the program's bytes still
    /// the library's, or a release called for bytes never lent.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn lent_bytes_a_declaration_refuses_are_released_before_it_answers() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::history_storage::{zext_declare_advanced_publisher, ZEXT_HISTORY_EVICT_OLDEST};
        use crate::object_slot::{Kind, Slot};
        use crate::result::Z_EINVAL;
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let released = AtomicUsize::new(0);
        let mut words = vec![0u64; 128];
        let ext = lending_publisher(lent_storage(
            &mut words,
            ZEXT_HISTORY_EVICT_OLDEST,
            &released,
        ));
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/refused".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let mut cached = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE);
        cached.cache.is_enabled = true;
        let uncached = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE);
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live or null as the case under test names.
        let declare = |publisher: *mut ze_owned_advanced_publisher_t,
                       options: &ze_advanced_publisher_options_t| unsafe {
            zext_declare_advanced_publisher(loaned, publisher, ke, options, &ext)
        };
        assert_eq!(declare(&mut publisher, &uncached), Z_EINVAL);
        assert_eq!(
            released.load(Ordering::SeqCst),
            1,
            "no cache to lend them to"
        );
        assert_eq!(declare(core::ptr::null_mut(), &cached), Z_ERR_NULL);
        assert_eq!(released.load(Ordering::SeqCst), 2, "no handle to write");
        let held: alloc::vec::Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::AdvancedPublisher))
                .collect();
        assert_eq!(declare(&mut publisher, &cached), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(released.load(Ordering::SeqCst), 3, "no place for it");
        assert!(
            publisher.handle.is_null(),
            "a refused publisher hands nothing back"
        );
        drop(held);
        let mut short = ext;
        short.struct_size = 4;
        // SAFETY: as above.
        let code =
            unsafe { zext_declare_advanced_publisher(loaned, &mut publisher, ke, &cached, &short) };
        assert_eq!(code, Z_EINVAL);
        assert_eq!(
            released.load(Ordering::SeqCst),
            3,
            "options not read are not released"
        );
        let mut unlent = ext;
        unlent.storage.bytes = core::ptr::null_mut();
        // SAFETY: as above.
        let code = unsafe {
            zext_declare_advanced_publisher(loaned, &mut publisher, ke, &cached, &unlent)
        };
        assert_eq!(code, Z_EINVAL);
        assert_eq!(
            released.load(Ordering::SeqCst),
            3,
            "null bytes lend nothing to release"
        );
        // SAFETY: as above; null options are pico's door.
        let code = unsafe {
            zext_declare_advanced_publisher(
                loaned,
                &mut publisher,
                ke,
                &uncached,
                core::ptr::null(),
            )
        };
        assert_eq!(code, Z_OK, "no lent bytes ask for no cache");
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        assert_eq!(released.load(Ordering::SeqCst), 3);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The history clock set on a session stamps its advanced publishers' samples: a fresh
    /// session's first sample takes the clock's time, ordered by the session's times, and the
    /// door gives the stamps back to the node clock when unset. Turned red by a door that sets
    /// the clock on another holder of the session's time than its publishers read.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn the_history_clock_door_stamps_the_sessions_publishers() {
        use crate::history_storage::zext_session_set_history_clock;
        use crate::session::{
            listening_on_loopback, session_handle, z_session_drop, z_session_loan, z_session_move,
        };

        unsafe extern "C" fn at_ten(secs: *mut u64, nanos: *mut u32, _: *mut c_void) -> i8 {
            // SAFETY: the library hands writable places.
            unsafe {
                *secs = 10;
                *nanos = 0;
            }
            Z_OK
        }
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let mut publisher = declared_advanced_publisher(
            loaned,
            c"demo/adv/clocked",
            &sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE),
        );
        // SAFETY: the session is live; the read touches no context.
        let code =
            unsafe { zext_session_set_history_clock(loaned, Some(at_ten), core::ptr::null_mut()) };
        assert_eq!(code, Z_OK);
        let state = publisher.handle.cast::<AdvPubState>();
        // SAFETY: the publisher is live and its place stands until its undeclare below.
        let engine = unsafe { crate::object_slot::entity_engine(state) };
        // SAFETY: as above.
        let held = unsafe { &*state };
        let put = || {
            held.block.publish(
                &held.publisher,
                engine,
                b"x",
                None,
                None,
                wz_session_core::sample::SampleKind::Put,
            )
        };
        assert_eq!(put(), Ok(()));
        assert_eq!(
            handle.ext.time.give(0),
            Some((10u64 << 32) + 1),
            "the sample took the clock's time"
        );
        // SAFETY: as above.
        let code = unsafe { zext_session_set_history_clock(loaned, None, core::ptr::null_mut()) };
        assert_eq!(code, Z_OK);
        assert_eq!(put(), Ok(()));
        assert!(
            handle.ext.time.give(0).expect("time left") >> 32 > 1_700_000_000,
            "unset, the node clock stamps again"
        );
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Counts the drops of the sample closure whose context is an `AtomicUsize`.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    unsafe extern "C" fn count_sample_drop(context: *mut c_void) {
        // SAFETY: the context is the `AtomicUsize` the test keeps alive past every drop.
        let count = unsafe { &*(context as *const std::sync::atomic::AtomicUsize) };
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A moved sample closure that calls nothing and counts its drop in `dropped`.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    fn counted_sample_closure(
        dropped: &std::sync::atomic::AtomicUsize,
    ) -> z_moved_closure_sample_t {
        z_moved_closure_sample_t {
            _this: z_owned_closure_sample_t {
                context: dropped as *const std::sync::atomic::AtomicUsize as *mut c_void,
                call: None,
                drop: Some(count_sample_drop),
            },
        }
    }

    /// An advanced subscriber lies in a place of its session's: an owned one from its declaration
    /// to its undeclare, which returns with its closure let go of; a background one past its
    /// declaration, its closure let go of by the time the session's close returns; and a session
    /// with every place held refuses one with no handle written and its closure dropped. Turned
    /// red by a subscriber that takes memory of its own instead of a place, keeps its place past
    /// its undeclare, or runs in the background with a closure the close does not wait for.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn an_advanced_subscriber_lies_in_a_place_of_its_session() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_close, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many places of `kind` `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold, kind: Kind| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, kind)).collect();
            claimed.len()
        };

        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed =
            unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/sub".as_ptr()) };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let places = free(&engine, Kind::AdvancedSubscriber);
        assert!(
            places > 0,
            "the session's limit admits advanced subscribers"
        );

        let owned_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&owned_drops);
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults.
        let code = unsafe {
            ze_declare_advanced_subscriber(
                loaned,
                &mut subscriber,
                ke,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            free(&engine, Kind::AdvancedSubscriber),
            places - 1,
            "the subscriber holds one place"
        );
        assert_eq!(owned_drops.load(Ordering::SeqCst), 0, "held while declared");
        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            free(&engine, Kind::AdvancedSubscriber),
            places,
            "its undeclare gives the place back"
        );
        assert_eq!(
            owned_drops.load(Ordering::SeqCst),
            1,
            "the undeclare returns with the closure let go of"
        );

        let held: alloc::vec::Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::AdvancedSubscriber))
                .collect();
        let refused_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&refused_drops);
        // SAFETY: as the declaration above.
        let code = unsafe {
            ze_declare_advanced_subscriber(
                loaned,
                &mut subscriber,
                ke,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(
            subscriber.handle.is_null(),
            "a refused subscriber hands nothing back"
        );
        assert_eq!(
            refused_drops.load(Ordering::SeqCst),
            1,
            "a refused subscriber's closure is dropped"
        );
        drop(held);

        let background_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&background_drops);
        // SAFETY: as the declaration above.
        let code = unsafe {
            ze_declare_background_advanced_subscriber(
                loaned,
                ke,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            free(&engine, Kind::AdvancedSubscriber),
            places - 1,
            "a background subscriber holds its place past its declaration"
        );
        assert_eq!(background_drops.load(Ordering::SeqCst), 0);
        drop(engine);

        // SAFETY: the session is live and owned here.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
        assert_eq!(
            background_drops.load(Ordering::SeqCst),
            1,
            "the close returns with the background subscriber's closure let go of"
        );
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// An advanced subscriber that recovers runs a periodic job beside the part its host keeps in
    /// the subscriber's place: an owned one gives the place back with its undeclare, and a
    /// background one by the time its session's close returns, the job ending with the session.
    /// The job is the periodic re-ask of the last sample, which zenoh-pico's subscriber runs, so
    /// the session runs it whatever its `advanced-source-retention` policy says. Turned red by a
    /// part whose place is never given back, or a close that leaves a job holding it in a session
    /// that runs no job again.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_recovering_advanced_subscribers_place_goes_back_with_its_job() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_close, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many advanced subscribers' places `engine` has free: each claimed, then all given
        // back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedSubscriber))
                    .collect();
            claimed.len()
        };
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed =
            unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/rec".as_ptr()) };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        // SAFETY: an options struct is plain data, filled with pico's defaults here.
        let mut options: ze_advanced_subscriber_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is live.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        options.recovery.is_enabled = true;
        options.recovery.last_sample_miss_detection.is_enabled = true;
        options
            .recovery
            .last_sample_miss_detection
            .periodic_queries_period_ms = 1000;
        options.history.is_enabled = true;
        let places = free(&engine);

        let owned_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&owned_drops);
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        // SAFETY: every pointer is live.
        let code = unsafe {
            ze_declare_advanced_subscriber(loaned, &mut subscriber, ke, &mut callback, &mut options)
        };
        assert_eq!(code, Z_OK, "a recovering subscriber declares");
        assert_eq!(free(&engine), places - 1);
        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(code, Z_OK);
        assert_eq!(free(&engine), places, "its undeclare gives the place back");
        assert_eq!(owned_drops.load(Ordering::SeqCst), 1);

        let background_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&background_drops);
        // SAFETY: as the declaration above.
        let code = unsafe {
            ze_declare_background_advanced_subscriber(loaned, ke, &mut callback, &mut options)
        };
        assert_eq!(code, Z_OK);
        assert_eq!(free(&engine), places - 1, "held past its declaration");

        // SAFETY: the session is live and owned here.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
        assert_eq!(background_drops.load(Ordering::SeqCst), 1);
        assert_eq!(
            free(&engine),
            places,
            "the close returns with the place given back, its job ended"
        );
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A background advanced subscriber's four entities (the subscription, the heartbeat
    /// subscription, the late-publisher subscription and the detection token) are declared by the
    /// plain doors' steps, so the session's records of them hold their keys and the subscriber's
    /// place keeps none: its place is held past the declaration by its closure alone, and the close
    /// lets the closure go, so the place is given back by the time the close returns. Turned red
    /// by an entity whose name keeps the place, which the close then never gives back.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_background_subscribers_place_goes_back_with_the_close() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback_with, session_handle, z_close, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        // The subscriber's two subscriptions and three keys are past what a session opens with
        // unless its config states them.
        let mut session = listening_on_loopback_with(|config| {
            // SAFETY: `config` is the live config the open is about to consume.
            let stated = unsafe {
                crate::config::zp_config_insert(
                    config,
                    crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                    c"MAX_SUBSCRIPTIONS=2,MAX_DECLARED_KEYEXPRS=4".as_ptr(),
                )
            };
            assert_eq!(stated, Z_OK);
        });
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        let free = |engine: &crate::session::EngineHold| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedSubscriber))
                    .collect();
            claimed.len()
        };
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/named/**".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        // SAFETY: an options struct is plain data, filled with pico's defaults here.
        let mut options: ze_advanced_subscriber_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is live.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        options.recovery.is_enabled = true;
        options.recovery.last_sample_miss_detection.is_enabled = true;
        options
            .recovery
            .last_sample_miss_detection
            .periodic_queries_period_ms = 0;
        options.history.is_enabled = true;
        options.history.detect_late_publishers = true;
        options.subscriber_detection = true;
        let places = free(&engine);

        let drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&drops);
        // SAFETY: every pointer is live.
        let code = unsafe {
            ze_declare_background_advanced_subscriber(loaned, ke, &mut callback, &mut options)
        };
        assert_eq!(code, Z_OK, "a subscriber with all four entities declares");
        assert_eq!(free(&engine), places - 1, "held past its declaration");

        // SAFETY: the session is live and owned here.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(
            free(&engine),
            places,
            "the close lets the entries' names go, and with them the place"
        );
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// An advanced subscriber reaches its session's engine through two counts: its place's lender,
    /// which its listener rows are reached through after its owner let go, and its subscriber's,
    /// which retracts its entities; its place keeps none of its own, and its undeclare gives both
    /// back.
    ///
    /// # Control
    ///
    /// A kept part that keeps a count of the engine beside the lender's reds the first assertion.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn an_advanced_subscriber_reaches_its_engine_through_its_place() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, EngineHold,
        };
        use std::sync::atomic::AtomicUsize;

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let before = EngineHold::holders(&engine);
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/reach".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&drops);
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults.
        let code = unsafe {
            ze_declare_advanced_subscriber(
                loaned,
                &mut subscriber,
                ke,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            EngineHold::holders(&engine) - before,
            2,
            "the place's lender and the subscriber's rows hold the engine, the kept part does not"
        );
        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(code, Z_OK);
        assert_eq!(EngineHold::holders(&engine), before, "both went back");
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The miss listeners' set lies in the subscriber's place: a listener's handle that outlives
    /// its subscriber keeps the place, which the subscriber's undeclare does not wait for, and the
    /// listener's undeclare gives it back. Turned red by a handle that keeps no hold of the place
    /// (it goes back with the subscriber's undeclare), by a listener's undeclare that never lets
    /// the keep its declaration parted go, or by an undeclare that waits for a listener's handle
    /// (the test hangs).
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_miss_listener_keeps_its_subscribers_place_until_it_goes() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use std::sync::atomic::AtomicUsize;

        unsafe extern "C" fn no_miss(_miss: *const ze_miss_t, _context: *mut c_void) {}

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        let free = |engine: &crate::session::EngineHold| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedSubscriber))
                    .collect();
            claimed.len()
        };
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/miss".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let places = free(&engine);

        let drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&drops);
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults.
        let code = unsafe {
            ze_declare_advanced_subscriber(
                loaned,
                &mut subscriber,
                ke,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        let mut on_miss = ze_moved_closure_miss_t {
            _this: ze_owned_closure_miss_t {
                context: core::ptr::null_mut(),
                call: Some(no_miss),
                drop: None,
            },
        };
        let mut listener = ze_owned_sample_miss_listener_t::null_value();
        // SAFETY: the subscriber is live, and the closure is a valid moved one.
        let code = unsafe {
            ze_advanced_subscriber_declare_sample_miss_listener(
                ze_advanced_subscriber_loan(&subscriber),
                &mut listener,
                &mut on_miss,
            )
        };
        assert_eq!(code, Z_OK);

        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(
            code, Z_OK,
            "the undeclare does not wait for the listener's handle"
        );
        assert_eq!(free(&engine), places - 1, "the listener keeps the place");
        // SAFETY: the listener is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_sample_miss_listener(ze_sample_miss_listener_move(&mut listener))
        };
        assert_eq!(code, Z_OK);
        assert_eq!(free(&engine), places, "its undeclare gives the place back");

        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// An advanced subscriber's background publisher detection lies in its row, which holds the
    /// closure and is let go of by the time the session's close returns; one asked for once the
    /// session is closed is refused with its closure dropped. Turned red by a detection whose
    /// closure the close does not let go of, or one taken on a closed session.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_background_publisher_detections_closure_lies_in_its_row_until_the_close() {
        use crate::session::{
            listening_on_loopback, z_close, z_session_drop, z_session_loan, z_session_loan_mut,
            z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };

        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed =
            unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/sub".as_ptr()) };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };

        let kept_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&kept_drops);
        let mut kept = ze_owned_advanced_subscriber_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults.
        let code = unsafe {
            ze_declare_advanced_subscriber(
                loaned,
                &mut kept,
                ke,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        // SAFETY: `kept` is a live subscriber owned by this frame.
        let kept_loan = unsafe { ze_advanced_subscriber_loan(&kept) };
        let detect_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&detect_drops);
        // SAFETY: the loan is live; null options are pico's defaults.
        let code = unsafe {
            ze_advanced_subscriber_detect_publishers_background(
                kept_loan,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        assert_eq!(detect_drops.load(Ordering::SeqCst), 0);

        // SAFETY: the session is live and owned here.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
        assert_eq!(
            detect_drops.load(Ordering::SeqCst),
            1,
            "the close returns with the background detection's closure let go of"
        );

        let closed_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&closed_drops);
        // SAFETY: the loan is live, its session closed.
        let code = unsafe {
            ze_advanced_subscriber_detect_publishers_background(
                kept_loan,
                &mut callback,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, crate::result::Z_ERR_SESSION_CLOSED);
        assert_eq!(
            closed_drops.load(Ordering::SeqCst),
            1,
            "a detection refused on a closed session drops its closure"
        );

        // SAFETY: `kept` is live and owned here, and given up by this call; then the session.
        unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut kept));
            z_session_drop(z_session_move(&mut session));
        }
        assert_eq!(kept_drops.load(Ordering::SeqCst), 1);
    }

    /// An advanced subscriber undeclared after its session's close answers
    /// `Z_ERR_SESSION_CLOSED`, as zenoh-pico's answers its subscription's undeclaration, and
    /// still lets its callback go; a second undeclaration, of the gravestone, answers
    /// `Z_ERR_ENTITY_UNKNOWN`. CONTROL: one undeclared on an open session answers `Z_OK`. Turned
    /// red by a release that answers `Z_OK` whatever its subscriptions' undeclarations found
    /// (`release_advanced_subscriber`), or one that answers the last of them
    /// (`first_not_ended`).
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn an_advanced_subscriber_undeclared_after_its_sessions_close_answers_closed() {
        use crate::session::{
            listening_on_loopback, z_close, z_session_drop, z_session_loan, z_session_loan_mut,
            z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/closed".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let declare = |subscriber: &mut ze_owned_advanced_subscriber_t, drops: &AtomicUsize| {
            let mut callback = counted_sample_closure(drops);
            // SAFETY: every pointer is live; null options are pico's defaults.
            unsafe {
                ze_declare_advanced_subscriber(
                    loaned,
                    subscriber,
                    ke,
                    &mut callback,
                    core::ptr::null_mut(),
                )
            }
        };

        let open_drops = AtomicUsize::new(0);
        let mut open = ze_owned_advanced_subscriber_t::null_value();
        assert_eq!(declare(&mut open, &open_drops), Z_OK);
        // SAFETY: `open` is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut open)) };
        assert_eq!(code, Z_OK, "CONTROL: one undeclared on an open session");

        let closed_drops = AtomicUsize::new(0);
        let mut closed = ze_owned_advanced_subscriber_t::null_value();
        assert_eq!(declare(&mut closed, &closed_drops), Z_OK);
        // SAFETY: the session is live and owned here.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
        // SAFETY: `closed` is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut closed)) };
        assert_eq!(
            code,
            crate::result::Z_ERR_SESSION_CLOSED,
            "the close had ended its subscription"
        );
        assert_eq!(
            closed_drops.load(Ordering::SeqCst),
            1,
            "its callback was let go of"
        );
        // SAFETY: `closed` is the gravestone the undeclaration left.
        let code =
            unsafe { ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut closed)) };
        assert_eq!(code, crate::result::Z_ERR_ENTITY_UNKNOWN, "a gravestone");
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The advanced publisher's and subscriber's families move the whole block and leave the source
    /// null, null clears the whole block, check reads the handle, and drop and undeclare of a null
    /// block or pointer touch nothing, the undeclare answering `Z_ERR_ENTITY_UNKNOWN` as pico's
    /// does. Turned red by a family emitted over another
    /// type's facts: the subscriber's block is shorter than the publisher's, so the publisher's take
    /// over it would leave the last byte of the source's padding behind.
    #[test]
    fn the_advanced_families_move_and_null_their_whole_blocks() {
        // A handle never read through: the blocks are moved and nulled, never let go of live.
        let marker = core::ptr::NonNull::<u8>::dangling()
            .as_ptr()
            .cast::<c_void>();
        let publisher_tail = PUBLISHER_PAD.checked_sub(1);
        let mut src = ze_owned_advanced_publisher_t::null_value();
        let mut dst = ze_owned_advanced_publisher_t::null_value();
        src.handle = marker;
        if let Some(last) = publisher_tail {
            src._pad[last] = 7;
        }
        // SAFETY: owned blocks of this crate's layout whose handle no call reads through.
        unsafe {
            assert!(ze_internal_advanced_publisher_check(&src));
            ze_advanced_publisher_take(&mut dst, ze_advanced_publisher_move(&mut src));
            assert!(!ze_internal_advanced_publisher_check(&src));
            assert_eq!(dst.handle, marker);
            if let Some(last) = publisher_tail {
                assert_eq!(dst._pad[last], 7, "take moves the block's last byte");
                assert_eq!(src._pad[last], 0, "take leaves the whole source null");
            }
            ze_internal_advanced_publisher_null(&mut dst);
            assert!(dst.handle.is_null());
            if let Some(last) = publisher_tail {
                assert_eq!(dst._pad[last], 0, "null clears the block's last byte");
            }
            ze_advanced_publisher_drop(ze_advanced_publisher_move(&mut dst));
            assert_eq!(
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut dst)),
                crate::result::Z_ERR_ENTITY_UNKNOWN
            );
            assert_eq!(
                ze_undeclare_advanced_publisher(core::ptr::null_mut()),
                crate::result::Z_ERR_ENTITY_UNKNOWN
            );
        }

        let subscriber_tail = SUBSCRIBER_PAD.checked_sub(1);
        let mut src = ze_owned_advanced_subscriber_t::null_value();
        let mut dst = ze_owned_advanced_subscriber_t::null_value();
        src.handle = marker;
        if let Some(last) = subscriber_tail {
            src._pad[last] = 9;
        }
        // SAFETY: as above.
        unsafe {
            assert!(ze_internal_advanced_subscriber_check(&src));
            ze_advanced_subscriber_take(&mut dst, ze_advanced_subscriber_move(&mut src));
            assert!(!ze_internal_advanced_subscriber_check(&src));
            assert_eq!(dst.handle, marker);
            if let Some(last) = subscriber_tail {
                assert_eq!(dst._pad[last], 9);
                assert_eq!(src._pad[last], 0);
            }
            ze_internal_advanced_subscriber_null(&mut dst);
            assert!(dst.handle.is_null());
            ze_advanced_subscriber_drop(ze_advanced_subscriber_move(&mut dst));
            assert_eq!(
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut dst)),
                crate::result::Z_ERR_ENTITY_UNKNOWN
            );
            assert_eq!(
                ze_undeclare_advanced_subscriber(core::ptr::null_mut()),
                crate::result::Z_ERR_ENTITY_UNKNOWN
            );
        }
    }

    /// The miss closure's family runs on every closure's bodies: take moves all three words and
    /// leaves the source null, drop runs the program's `drop(context)` once and a second drop
    /// nothing, and null forgets a closure without running it. Turned red by a take or a null over
    /// facts short of the three words, which would leave the `drop` word behind.
    #[test]
    fn the_miss_closures_family_runs_on_the_closure_bodies() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn no_call(_miss: *const ze_miss_t, _context: *mut c_void) {}
        unsafe extern "C" fn count_drop(context: *mut c_void) {
            // SAFETY: the context is the counter below, which outlives every closure over it.
            let count = unsafe { &*context.cast::<AtomicUsize>() };
            count.fetch_add(1, Ordering::SeqCst);
        }

        let drops = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&drops).cast_mut().cast::<c_void>();
        let closure = || ze_owned_closure_miss_t {
            context,
            call: Some(no_call),
            drop: Some(count_drop),
        };
        let mut src = closure();
        let mut dst = ze_owned_closure_miss_t::null_value();
        // SAFETY: owned closures of this crate's layout over a counter that outlives them.
        unsafe {
            assert!(ze_internal_closure_miss_check(&src));
            ze_closure_miss_take(&mut dst, ze_closure_miss_move(&mut src));
            assert!(!ze_internal_closure_miss_check(&src));
            assert!(src.context.is_null() && src.drop.is_none());
            assert!(dst.drop.is_some() && dst.context == context);
            ze_closure_miss_drop(ze_closure_miss_move(&mut dst));
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert!(!ze_internal_closure_miss_check(&dst));
            ze_closure_miss_drop(ze_closure_miss_move(&mut dst));
            assert_eq!(
                drops.load(Ordering::SeqCst),
                1,
                "a second drop runs nothing"
            );

            let mut forgotten = closure();
            ze_internal_closure_miss_null(&mut forgotten);
            assert!(forgotten.context.is_null() && forgotten.drop.is_none());
            assert_eq!(drops.load(Ordering::SeqCst), 1, "null runs nothing");
        }
    }

    /// Both detection doors run the one body, which consumes the moved closure before any refusal:
    /// a null callback is refused with `Z_ERR_NULL` and nothing run, and a null subscriber (both
    /// forms) or a null handle to write (the owned form) is refused with `Z_ERR_NULL` after the
    /// closure's `drop(context)` ran once and the moved closure was left null. Turned red by a
    /// refusal in `detect_publishers_on` moved above the closure's consumption, which leaves the
    /// closure undropped.
    #[test]
    fn a_refused_detection_consumes_its_closure_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn count_drop(context: *mut c_void) {
            // SAFETY: the context is the counter below, which outlives every closure over it.
            let count = unsafe { &*context.cast::<AtomicUsize>() };
            count.fetch_add(1, Ordering::SeqCst);
        }

        let drops = AtomicUsize::new(0);
        let moved = || z_moved_closure_sample_t {
            _this: z_owned_closure_sample_t {
                context: core::ptr::from_ref(&drops).cast_mut().cast::<c_void>(),
                call: None,
                drop: Some(count_drop),
            },
        };
        let mut handle = z_owned_subscriber_t {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        };
        // SAFETY: null loans and options, moved closures over a counter that outlives them, and a
        // handle the doors may write.
        unsafe {
            assert_eq!(
                ze_advanced_subscriber_detect_publishers(
                    core::ptr::null(),
                    &mut handle,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert_eq!(
                ze_advanced_subscriber_detect_publishers_background(
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert_eq!(drops.load(Ordering::SeqCst), 0, "no closure, nothing run");

            let mut callback = moved();
            assert_eq!(
                ze_advanced_subscriber_detect_publishers(
                    core::ptr::null(),
                    &mut handle,
                    &mut callback,
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert!(
                callback._this.drop.is_none(),
                "the moved closure is left null"
            );

            let mut callback = moved();
            assert_eq!(
                ze_advanced_subscriber_detect_publishers(
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    &mut callback,
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert_eq!(drops.load(Ordering::SeqCst), 2);

            let mut callback = moved();
            assert_eq!(
                ze_advanced_subscriber_detect_publishers_background(
                    core::ptr::null(),
                    &mut callback,
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert_eq!(drops.load(Ordering::SeqCst), 3);
            assert!(handle.handle.is_null(), "no refusal writes the handle");
        }
    }

    /// A storage bundle lending `words` to a subscriber's hold-back whose full ring handles a new
    /// sample by `overflow`, sized for `samples` samples of 64 bytes, its release counted in
    /// `released`.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    fn lent_hold_back(
        words: &mut alloc::vec::Vec<u64>,
        samples: usize,
        overflow: u8,
        released: &std::sync::atomic::AtomicUsize,
    ) -> crate::history_storage::zext_history_storage_t {
        let mut bytes = 0;
        // SAFETY: `bytes` is a live local.
        let code = unsafe {
            crate::history_storage::zext_advanced_subscriber_storage_size(samples, 64, &mut bytes)
        };
        assert_eq!(code, Z_OK, "a hold-back of {samples} samples fits");
        words.clear();
        words.resize(bytes.div_ceil(8), u64::MAX);
        lent_storage(words, overflow, released)
    }

    /// A subscriber declared over lent bytes lays its hold-back in them, the ring's first byte the
    /// first lent one, keeps their give-back in its place while declared, and gives them back once
    /// at its undeclare, with its closure. Turned red by a declaration that leaves the hold-back in
    /// the place's own span, or an undeclare that does not release the bytes.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_subscriber_over_lent_bytes_holds_back_there_and_gives_them_back_at_its_undeclare() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::history_storage::{zext_declare_advanced_subscriber, ZEXT_HISTORY_REFUSE_NEW};
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        let released = AtomicUsize::new(0);
        let mut words = alloc::vec::Vec::new();
        let ext = lending_subscriber(lent_hold_back(
            &mut words,
            4,
            ZEXT_HISTORY_REFUSE_NEW,
            &released,
        ));
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/sub/lent".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&drops);
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults; `words` outlives the
        // subscriber.
        let code = unsafe {
            zext_declare_advanced_subscriber(
                loaned,
                &mut subscriber,
                ke,
                &mut callback,
                core::ptr::null_mut(),
                &ext,
            )
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            words[0], 0,
            "the ring was laid, empty, at the first lent byte"
        );
        let state = subscriber.handle.cast::<AdvSubState>();
        // SAFETY: the subscriber is live and its place stands until its undeclare below.
        let kept = unsafe { crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(state) };
        // SAFETY: as above; the field is read while nothing writes it.
        assert!(
            unsafe { (*kept).storage.is_some() },
            "the give-back is kept"
        );
        // The losses door reads the count the place keeps for the part, from none.
        let losses = || {
            let mut out = zext_advanced_subscriber_losses_t {
                reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                struct_size: core::mem::size_of::<zext_advanced_subscriber_losses_t>(),
                unattributed: u64::MAX,
            };
            // SAFETY: the subscriber is live, loaned for the call; `out` is the frame's.
            let code = unsafe {
                zext_advanced_subscriber_get_losses(
                    ze_advanced_subscriber_loan(&subscriber),
                    &mut out,
                )
            };
            assert_eq!(code, Z_OK);
            out.unattributed
        };
        assert_eq!(losses(), 0, "nothing lost yet");
        // SAFETY: as above; the count is an atomic the part may write beside this.
        unsafe { (*kept).losses.fetch_add(3, Ordering::AcqRel) };
        assert_eq!(losses(), 3, "the count the place keeps");
        assert_eq!(released.load(Ordering::SeqCst), 0, "held while declared");
        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            released.load(Ordering::SeqCst),
            1,
            "released by the undeclare"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 1, "with the closure");
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Lent bytes a subscriber's declaration refuses are released before the door answers, and
    /// its closure is dropped: an unknown overflow, bytes too short for a hold-back of one sample, a
    /// session with every place held; a null handle releases the bytes and leaves the closure the
    /// caller's; options the size rule refuses, and a storage of null bytes with a release named,
    /// are not released. Turned red by a refusal that returns with the program's bytes still the
    /// library's, a release called for bytes never lent, or a closure not consumed.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn lent_bytes_a_subscriber_declaration_refuses_are_released_before_it_answers() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::history_storage::{
            zext_advanced_subscriber_options_t, zext_advanced_subscriber_storage_size,
            zext_declare_advanced_subscriber, zext_history_storage_t, ZEXT_HISTORY_EVICT_OLDEST,
        };
        use crate::object_slot::{Kind, Slot};
        use crate::result::Z_EINVAL;
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let released = AtomicUsize::new(0);
        let mut words = alloc::vec::Vec::new();
        let whole = lent_hold_back(&mut words, 1, ZEXT_HISTORY_EVICT_OLDEST, &released);
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/sub/refused".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let drops = AtomicUsize::new(0);
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        // Declare with `ext`, the closure counting its drop: what the door answers.
        let declare = |subscriber: *mut ze_owned_advanced_subscriber_t,
                       ext: &zext_advanced_subscriber_options_t| {
            let mut callback = counted_sample_closure(&drops);
            // SAFETY: every pointer is live or null as the case under test names.
            unsafe {
                zext_declare_advanced_subscriber(
                    loaned,
                    subscriber,
                    ke,
                    &mut callback,
                    core::ptr::null_mut(),
                    ext,
                )
            }
        };

        let unknown = zext_history_storage_t {
            overflow: 2,
            ..whole
        };
        assert_eq!(
            declare(&mut subscriber, &lending_subscriber(unknown)),
            Z_EINVAL
        );
        assert_eq!(released.load(Ordering::SeqCst), 1, "an unknown overflow");
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert!(subscriber.handle.is_null());

        let mut least = 0;
        // SAFETY: `least` is a live local.
        assert_eq!(
            unsafe { zext_advanced_subscriber_storage_size(1, 0, &mut least) },
            Z_OK
        );
        let short = zext_history_storage_t {
            len: least - 8,
            ..whole
        };
        assert_eq!(
            declare(&mut subscriber, &lending_subscriber(short)),
            Z_EINVAL
        );
        assert_eq!(
            released.load(Ordering::SeqCst),
            2,
            "too short for one record"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 2);
        assert!(subscriber.handle.is_null());

        assert_eq!(
            declare(core::ptr::null_mut(), &lending_subscriber(whole)),
            Z_ERR_NULL
        );
        assert_eq!(released.load(Ordering::SeqCst), 3, "no handle to write");
        assert_eq!(
            drops.load(Ordering::SeqCst),
            2,
            "the closure stays the caller's"
        );

        let held: alloc::vec::Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::AdvancedSubscriber))
                .collect();
        assert_eq!(
            declare(&mut subscriber, &lending_subscriber(whole)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(released.load(Ordering::SeqCst), 4, "no place for it");
        assert_eq!(drops.load(Ordering::SeqCst), 3);
        assert!(subscriber.handle.is_null());
        drop(held);

        let mut unsized_ = lending_subscriber(whole);
        unsized_.struct_size = 4;
        assert_eq!(declare(&mut subscriber, &unsized_), Z_EINVAL);
        assert_eq!(
            released.load(Ordering::SeqCst),
            4,
            "options not read are not released"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 4);
        let unlent = zext_history_storage_t {
            bytes: core::ptr::null_mut(),
            ..whole
        };
        assert_eq!(
            declare(&mut subscriber, &lending_subscriber(unlent)),
            Z_EINVAL
        );
        assert_eq!(
            released.load(Ordering::SeqCst),
            4,
            "null bytes lend nothing to release"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 5);
        assert!(subscriber.handle.is_null());
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The size the subscriber's door answers is a ring of the samples and the queues it stages
    /// beside it, more than a publisher's cache of as many, and refused past the address space.
    /// Turned red by a size that leaves the queues out.
    #[test]
    fn the_subscriber_storage_size_is_its_ring_and_its_queues() {
        use crate::history_storage::{
            zext_advanced_subscriber_storage_size, zext_history_storage_size,
        };
        for (samples, bytes) in [(1, 0), (4, 64), (32, 256)] {
            let (mut ring, mut span) = (0, 0);
            // SAFETY: the outs are live locals.
            unsafe {
                assert_eq!(zext_history_storage_size(samples, bytes, &mut ring), Z_OK);
                assert_eq!(
                    zext_advanced_subscriber_storage_size(samples, bytes, &mut span),
                    Z_OK
                );
            }
            assert!(span > ring, "{samples} samples of {bytes} bytes");
            assert_eq!(
                span,
                wz_ext_pubsub::advanced_subscriber::hold_back_bytes(samples, bytes).unwrap()
            );
        }
        let mut span = 7;
        // SAFETY: as above.
        let code = unsafe { zext_advanced_subscriber_storage_size(usize::MAX, 1, &mut span) };
        assert_eq!((code, span), (Z_ERR_SYSTEM_OUT_OF_MEMORY, 0));
    }
}
