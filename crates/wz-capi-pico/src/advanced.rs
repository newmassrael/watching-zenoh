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
//! of listeners may follow. Each C listener is a row of the table the subscriber's part holds
//! (`wz_ext_pubsub::advanced_subscriber::miss_listeners`), which the subscriber's walks tell.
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

use wz_capi_port::{EntityRow, ListenerAsk};
use wz_ext_pubsub::advanced_cache::{CacheConfig, RepliesConfig};
use wz_ext_pubsub::advanced_publisher::Sequencing;
use wz_ext_pubsub::advanced_subscriber::miss_listeners::{ListenerName, MissCallFn, MissCallback};
use wz_ext_pubsub::advanced_subscriber::{retract_miss_callback, MissRefused};
use wz_ext_pubsub::advanced_subscriber::{
    AdvancedSubscriberOptions, Callbacks, Declarer, Delivery, EngineSubscriber, EntityRole,
    HistoryConfig, HoldBack, HostError, LentCore, OnSample, PeriodicJobs, RecoveryConfig,
    SubscriberCore, SubscriberDetection,
};
use wz_session_core::bounded::left_empty;
#[cfg(feature = "advanced-lent-storage")]
use wz_session_core::bounded::ZeroOption;
use wz_session_core::link_restriction::EntityLinks;
#[cfg(feature = "entity-link-table")]
use wz_session_core::link_restriction::LinkRestriction;

use crate::abi::{z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::advanced_block::{AdvPubKept, Block, BlockOptions};
use crate::door_links::DoorRetry;
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::{declared_of, keyexpr_str, DeclaredKeyexpr};
use crate::option_defaults::{defaults, preset, write_defaults, Defaults, Preset};
use crate::pubsub::{
    z_closure_drop_callback_t, z_moved_closure_sample_t, z_owned_closure_sample_t,
    z_owned_subscriber_t, CClosure, WriteOf, WriteSource,
};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_ENTITY_UNKNOWN, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::session::{engine_held, z_loaned_session_t, EngineHold, PicoSessionHandle};
use crate::write_filter::PicoSession;

// The miss and its closure are in every build; an advanced subscriber's are these.
pub use crate::sample_miss::*;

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
/// `locality-options-sub` the embedded options are 32 B, so 96 B with every later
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
const CACHE_DEFAULTS: Defaults = defaults!(ze_advanced_publisher_cache_options_t, CACHE_SET);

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
    unsafe { write_defaults(options.cast(), CACHE_DEFAULTS) };
}

/// What `ze_advanced_publisher_sample_miss_detection_options_t` holds at its default beside zeroes: enabled, no heartbeat.
const SAMPLE_MISS_SET: &[Preset] = &[
    preset!(ze_advanced_publisher_sample_miss_detection_options_t, is_enabled: bool = true),
    preset!(ze_advanced_publisher_sample_miss_detection_options_t, heartbeat_mode: ze_advanced_publisher_heartbeat_mode_t = ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE),
];

/// The defaults [`ze_advanced_publisher_sample_miss_detection_options_default`] writes.
const SAMPLE_MISS_DEFAULTS: Defaults = defaults!(
    ze_advanced_publisher_sample_miss_detection_options_t,
    SAMPLE_MISS_SET
);

/// Fill default sample-miss-detection options
/// (pico `..._sample_miss_detection_options_default`, `advanced_publisher.c:110-115`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_sample_miss_detection_options_default(
    options: *mut ze_advanced_publisher_sample_miss_detection_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), SAMPLE_MISS_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_options_default`] writes: each embedded block as its own
/// default writes it, then both sub-option blocks disabled.
const PUBLISHER_DEFAULTS: Defaults = defaults!(
    ze_advanced_publisher_options_t,
    within [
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
    &[
        preset!(ze_advanced_publisher_options_t, cache.is_enabled: bool = false),
        preset!(ze_advanced_publisher_options_t, sample_miss_detection.is_enabled: bool = false),
    ]
);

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
    unsafe { write_defaults(options.cast(), PUBLISHER_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_put_options_default`] writes: its put options as their
/// own default writes them.
const PUT_DEFAULTS: Defaults = defaults!(
    ze_advanced_publisher_put_options_t,
    within[(
        core::mem::offset_of!(ze_advanced_publisher_put_options_t, put_options),
        crate::pubsub::PUBLISHER_PUT_SET,
    )],
    &[]
);

/// Fill default advanced-publisher put options.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_put_options_default(
    options: *mut ze_advanced_publisher_put_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), PUT_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_delete_options_default`] writes: null stamps.
const DELETE_DEFAULTS: Defaults = defaults!(ze_advanced_publisher_delete_options_t);

/// Fill default advanced-publisher delete options.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete_options_default(
    options: *mut ze_advanced_publisher_delete_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), DELETE_DEFAULTS) };
}

/// The padding after the handle of an advanced publisher: to pico's 224 B on a 64-bit host, to what
/// [`AdvPubBlock`] holds on a 32-bit one (`crate::abi::element_bytes_holding`).
const PUBLISHER_PAD: usize =
    crate::abi::element_bytes_holding(224, core::mem::size_of::<AdvPubBlock>())
        - core::mem::size_of::<*mut c_void>();

/// What an advanced publisher's or subscriber's owned block holds: its state in the place its
/// session lent it, first, so the block's first word is never null while the entity stands and a
/// block of zero bits is null, and a weak hold of the session's engine, which keeps the engine
/// standing no longer than the session's own holders do, as zenoh-pico's advanced entities hold
/// their session (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&publisher->_zn);`).
/// Once the engine went, its last holder retired the place, and the block reaches nothing of it.
#[repr(C)]
pub(crate) struct AdvBlock<T> {
    state: *mut T,
    engine: crate::session::EngineWeak,
}

/// An advanced publisher's owned block: [`AdvBlock`] and, in a word of what pico's block is longer
/// than it by, the loan of the key of the publisher inside, which a door lends as long as the
/// block stands, as pico's block holds that publisher and its key: null in a null block.
#[repr(C)]
pub(crate) struct AdvPubBlock {
    block: AdvBlock<AdvPubState>,
    key: *const crate::abi::z_loaned_keyexpr_t,
}

const _: () = assert!(
    core::mem::size_of::<AdvPubBlock>() <= core::mem::size_of::<ze_owned_advanced_publisher_t>()
        && core::mem::align_of::<AdvPubBlock>()
            <= core::mem::align_of::<ze_owned_advanced_publisher_t>()
);

/// An advanced entity a loaned block names, reached for one call.
pub(crate) enum Reached<T> {
    /// A null pointer, or a block its undeclaration or its drop left null.
    Vacant,
    /// The session's engine went, and the entity's place with it.
    Gone,
    /// The state, which stands while the engine is held.
    Live(*mut T, EngineHold),
}

/// The advanced entity the owned or loaned block at `block` names, its session's engine held for
/// the call while one of its holders is left.
///
/// # Safety
/// `block` is null or an owned or loaned advanced entity's block whose state is a `T`, standing for
/// the call.
pub(crate) unsafe fn reach_block<T>(block: *const c_void) -> Reached<T> {
    if block.is_null() {
        return Reached::Vacant;
    }
    let at = block.cast::<AdvBlock<T>>();
    // SAFETY: the caller's: the block's first word is its state, null in a vacant block.
    let state = unsafe { (*at).state };
    if state.is_null() {
        return Reached::Vacant;
    }
    // SAFETY: as above: a block whose state is not null holds the weak hold written with it.
    match unsafe { &(*at).engine }.hold() {
        Some(engine) => Reached::Live(state, engine),
        None => Reached::Gone,
    }
}

/// Write the block of an advanced entity just declared, its state at `state` on the session whose
/// engine `engine` holds weakly, over the null block at `block`.
///
/// # Safety
/// `block` is a writable owned block of an advanced entity, null, laid out for an [`AdvBlock`].
unsafe fn write_block<T>(block: *mut c_void, state: *mut T, engine: crate::session::EngineWeak) {
    // SAFETY: the caller's.
    unsafe {
        block
            .cast::<AdvBlock<T>>()
            .write(AdvBlock { state, engine })
    }
}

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
/// and whose lender reaches the session's engine uncounted
/// (`crate::object_slot::entity_engine`); its undeclare
/// retracts the block's parts in pico's order ([`free_advanced_publisher`]), so an implicit
/// `z_drop` and an explicit `ze_undeclare_advanced_publisher` take the identical path.
pub(crate) struct AdvPubState {
    pub(crate) publisher: crate::write_filter::WriteFilter,
    pub(crate) block: Block,
}

impl AdvPubState {}

/// An advanced publisher's place: its state, which its owner lets go of, and what its cache's
/// queryable reads past it ([`AdvPubKept`]); the last of the owner and the queryable's keep gives
/// the place back.
pub(crate) type AdvPubPlace = crate::object_slot::Answering<AdvPubState, AdvPubKept>;

/// An advanced publisher reaches its session's engine through its place, whose lender keeps the one
/// count.
impl crate::object_slot::SessionEntity for AdvPubState {
    type Placed = AdvPubPlace;
}

/// Retract the advanced publisher at `state` in pico's order and let go of its place, which goes
/// back now, or with its cache's queryable when a query of it is under way.
///
/// # Safety
/// `state` is a live state handle, let go of once, its engine whole for the call.
pub(crate) unsafe fn free_advanced_publisher(state: *mut AdvPubState) {
    // SAFETY: the caller's.
    let engine = unsafe { crate::object_slot::entity_engine(state) };
    // SAFETY: the caller's: the block and the publisher are fields of their own, apart from the
    // engine's count.
    unsafe {
        #[cfg(feature = "replay-cache")]
        end_answers(state, engine);
        (*core::ptr::addr_of_mut!((*state).block))
            .retract(&*core::ptr::addr_of!((*state).publisher), engine);
        crate::object_slot::retire_entity::<AdvPubState, AdvPubKept>(state);
    }
}

/// End what the cache of the advanced publisher at `state` owes the queries of `engine`, its session
/// (`Block::end_answers`).
///
/// # Safety
/// `state` is a live state handle, about to be retracted by this caller.
#[cfg(feature = "replay-cache")]
unsafe fn end_answers(state: *mut AdvPubState, engine: &crate::session::Engine) {
    // SAFETY: the caller's: the block and the kept part are read through shared borrows.
    unsafe {
        (*core::ptr::addr_of!((*state).block)).end_answers(
            &*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(state),
            engine,
        );
    }
}

/// The block one C `ze_advanced_publisher_options_t` asks for, or the code of options that ask
/// what no publisher is declared with: a heartbeat of no period, which would beacon in a tight
/// loop, refused as zenoh-pico validates its options before it declares anything
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @ `// Validate options early`), one of a mode
/// its enum does not name, and a cache of no samples.
///
/// `sample_miss_detection.is_enabled` selects the SEQUENCING mode, which is the
/// one mapping worth stating: pico adds sequence numbers only when miss
/// detection is on, and without them a subscriber has no way to notice a gap —
/// so enabling detection and leaving the sequencing at timestamp would build a
/// publisher whose subscribers can never miss anything.
unsafe fn advanced_publisher_options<'a>(
    options: *const ze_advanced_publisher_options_t,
) -> Result<BlockOptions<'a>, ZResult> {
    // pico's own default has cache + miss detection + detection all OFF.
    let mut out = BlockOptions {
        sequencing: Sequencing::None,
        cache: None,
        detection: false,
        heartbeat: None,
        metadata: None,
        // The options state no set; the door gives the one its session's config gives the key.
        links: wz_session_core::link_restriction::EntityLinks::ANY,
        // The options state no reading; the door gives the one its session's policy gives.
        time_grammar: false,
        // zenoh-pico's options gate no link; the door gives the wait its ext states.
        #[cfg(feature = "link-history-gate")]
        link_history: None,
    };
    // R2485 — NONE is what a publisher with neither switch gets, and pico spells
    // that rule in one place: `vendor/zenoh-pico/src/api/advanced_publisher.c` @
    // `pub->_val._sequencing = _ZE_ADVANCED_PUBLISHER_SEQUENCING_NONE;` is the
    // else of a miss-detection / cache / else chain. wz seeded `Timestamp` here,
    // which nothing could observe until R2485 gave `Timestamp` a declare-time
    // precondition -- both values render the `uhlc` discriminator and mint no
    // seqnum, so the divergence was real and inert at the same time.
    if options.is_null() {
        return Ok(out);
    }
    if (*options).cache.is_enabled {
        // The three reply-QoS fields are read through PICO's own conversions: its
        // `Z_CONGESTION_CONTROL_BLOCK` is 1 where zenoh-c's is 0, so the sibling ABI's mapping
        // would invert the meaning. pico applies these per reply itself
        // (`vendor/zenoh-pico/src/collections/advanced_cache.c`). A value an enum does not name
        // refuses the declaration, `Z_EINVAL`, as does a depth of no samples; all are read before
        // one judgement, so the refusal is one path.
        let (Ok(priority), Ok(congestion_control), max_samples @ 1..) = (
            crate::qos::priority_of((*options).cache.priority),
            crate::qos::congestion_of((*options).cache.congestion_control),
            (*options).cache.max_samples,
        ) else {
            return Err(Z_EINVAL);
        };
        out.cache = Some(CacheConfig {
            max_samples,
            replies_config: RepliesConfig {
                priority,
                congestion_control,
                is_express: (*options).cache.is_express,
            },
        });
    }
    if (*options).sample_miss_detection.is_enabled {
        out.sequencing = Sequencing::SequenceNumber;
        let period_ms = (*options).sample_miss_detection.heartbeat_period_ms;
        out.heartbeat = match (*options).sample_miss_detection.heartbeat_mode {
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE => None,
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC if period_ms != 0 => {
                Some((period_ms, false))
            }
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC if period_ms != 0 => {
                Some((period_ms, true))
            }
            _ => return Err(Z_EINVAL),
        };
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
    Ok(out)
}

/// Declare an advanced publisher of `options` on `keyexpr` of the session `handle`, whose clocks its
/// block stamps from, in the place `slot` holds, as zenoh-pico declares one: what can be refused without a declaration first; then the publisher, declared
/// before the place is written, so a refused declaration leaves the place unwritten and the slot
/// gives it back (refused: an `@adv` key no peer could take is the caller's key,
/// `Z_EINVAL` where the session's outbound key gate judges keys; a session's cache memory with no
/// block for the cache's queue, the full room's code, `Z_ERR_SYSTEM_OUT_OF_MEMORY`; a declaration refused, its own code); then the rest of the
/// block where it lies, as its cache's queryable and its heartbeat's job keep the place. Refused
/// part way, what stood is retracted and the place let go of. Answers the state, bound where it
/// lies.
///
/// # Safety
/// `slot` is a place of `handle`'s session, which the caller holds for the call.
// Out of line: one sequence over the options, apart from the door's checks of its arguments.
#[inline(never)]
pub(crate) unsafe fn declare_advanced_in(
    slot: crate::object_slot::Slot<AdvPubPlace>,
    handle: &PicoSessionHandle,
    keyexpr: &str,
    declared: (
        *const crate::pubsub::z_publisher_options_t,
        Option<crate::encoding::OwnedEncoding>,
    ),
    options: &BlockOptions<'_>,
    #[cfg(feature = "advanced-lent-storage")] storage: Option<
        crate::history_storage::HistoryStorage,
    >,
) -> Result<*mut AdvPubState, ZResult> {
    let session = PicoSession::of(handle);
    let mut adv_keyexpr = crate::advanced_block::AdvKey::new();
    let mut cache = crate::advanced_block::PendingCache::of(
        #[cfg(feature = "advanced-lent-storage")]
        storage,
    );
    // SAFETY: the slot hands a place valid for writes of an `AdvPubPlace`, holding none. What it
    // keeps past the state is written first, so the cache is declared in the memory it stays in;
    // refused, that part is ended and nothing else was written. The two writers below write the
    // state whole and find the kept part written.
    let state = unsafe {
        slot.try_fill_in_place(|at| {
            let kept = core::ptr::addr_of_mut!((*at).kept).cast::<AdvPubKept>();
            kept.write(AdvPubKept::default());
            let begun = Block::begin(
                session,
                keyexpr,
                (declared.0, declared.1.as_ref()),
                options,
                &mut cache,
                &mut adv_keyexpr,
                #[cfg(feature = "advanced-lent-storage")]
                &mut *core::ptr::addr_of_mut!((*kept).lent),
            );
            let publisher = match begun {
                Ok(publisher) => publisher,
                Err(code) => {
                    cache.let_go();
                    crate::advanced_block::end_kept(kept);
                    return Err(code);
                }
            };
            crate::object_slot::Answering::write_at(
                at,
                |at| {
                    at.as_ptr().write(AdvPubState {
                        publisher,
                        block: Block::of(&handle.ext),
                    });
                },
                |_| {},
            );
            Ok(())
        })
    }?
    .cast::<AdvPubState>();
    // SAFETY: `state` was filled just above and its owner holds it; the block and the publisher
    // are fields of their own.
    let rest = unsafe {
        (*core::ptr::addr_of_mut!((*state).block)).declare_rest(
            session,
            &*core::ptr::addr_of!((*state).publisher),
            adv_keyexpr.prefix(),
            &mut cache,
            options,
            state,
        )
    };
    if let Err(code) = rest {
        // A cache no queryable stands for is the block's no more than the publisher's.
        cache.let_go();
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
    guarded(|| {
        declare_advanced_publisher(
            zs,
            pub_,
            keyexpr,
            options,
            #[cfg(feature = "advanced-lent-storage")]
            None,
            #[cfg(feature = "link-history-gate")]
            None,
        )
    })
}

/// The encoding moved in the plain options inside `options`, taken, so the program's slot is empty
/// whatever the declaration answers; `None` for null options and for none.
///
/// # Safety
/// `options` is null or valid advanced publisher options.
pub(crate) unsafe fn moved_publisher_encoding(
    options: *const ze_advanced_publisher_options_t,
) -> Option<crate::encoding::OwnedEncoding> {
    let options = options.as_ref()?;
    crate::encoding::take_moved_encoding(options.publisher_options.encoding)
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
    #[cfg(feature = "advanced-lent-storage")] storage: Option<
        crate::history_storage::HistoryStorage,
    >,
    #[cfg(feature = "link-history-gate")] link_history: Option<core::num::NonZeroU32>,
) -> ZResult {
    {
        let encoding = moved_publisher_encoding(options);
        if pub_.is_null() {
            return Z_ERR_NULL;
        }
        *pub_ = ze_owned_advanced_publisher_t::null_value();
        // The encoding taken above is dropped as this returns.
        #[cfg(feature = "open-named")]
        if crate::behaviours::withheld(zs, crate::behaviours::HISTORIES) {
            return crate::result::ZEXT_ERR_BEHAVIOUR_UNNAMED;
        }
        // The options read and judged whole before the session and the key, as
        // zenoh-pico judges them before it declares the publisher inside.
        let mut block_options = match advanced_publisher_options(options) {
            Ok(asked) => asked,
            Err(code) => return code,
        };
        // The session and the key read as every declaration reads them, the key
        // judged by the same outbound gate, so a key no peer could take is
        // refused with the code a plain publisher gives it before anything is
        // declared; and the set the publisher's own row of the closed key set
        // names, which every part of it takes.
        #[cfg(feature = "entity-link-table")]
        let mut links = wz_session_core::link_restriction::LinkRestriction::Any;
        let (handle, ke) = match crate::session::declaration_prologue(
            zs,
            keyexpr,
            crate::session::OnClosed::Declare,
            Some(crate::session::Told::Filter),
            #[cfg(feature = "entity-link-table")]
            (
                Some(wz_session_core::key_gate::EntityKind::Publisher),
                &mut links,
            ),
        ) {
            Ok(read) => read,
            Err(code) => return code,
        };
        // What the publisher inside is declared with: the embedded plain
        // options, read by the one function that reads them for a plain
        // publisher, and the encoding taken from them.
        let inner = if options.is_null() {
            core::ptr::null()
        } else {
            core::ptr::from_ref(&(*options).publisher_options)
        };
        let declared = (inner, encoding);
        // The publisher lies in a place of its session's, taken before anything is declared, so a
        // session with every place held refuses it and declares nothing, as pico answers a
        // publisher its heap cannot hold.
        let Some(slot) = crate::object_slot::Slot::<AdvPubPlace>::take_entity(
            engine_held(handle),
            crate::object_slot::Kind::AdvancedPublisher,
        ) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        // The cache reads a query's `_time` as its session's policy says.
        block_options.time_grammar = handle.ext.time_grammar;
        #[cfg(feature = "link-history-gate")]
        {
            block_options.link_history = link_history;
        }
        #[cfg(feature = "entity-link-table")]
        {
            block_options.links = wz_session_core::link_restriction::EntityLinks::of(links);
        }
        match declare_advanced_in(
            slot,
            handle,
            ke,
            declared,
            &block_options,
            #[cfg(feature = "advanced-lent-storage")]
            storage,
        ) {
            Ok(state) => {
                let engine = EngineHold::weak(engine_held(handle));
                write_block(pub_.cast(), state, engine);
                let block = pub_.cast::<AdvPubBlock>();
                core::ptr::addr_of_mut!((*block).key).write((*state).publisher.lend());
                Z_OK
            }
            Err(code) => code,
        }
    }
}

/// What lets go of a live advanced publisher's block, its family's drop and its undeclaration
/// ([`free_advanced_publisher`]) under a hold of its session, answering `Z_OK` as zenoh-pico's
/// does; a publisher whose session went was retired with it, and its block lets go of its weak hold
/// alone, answering `Z_OK` as a plain publisher's does.
///
/// # Safety
/// `block` is a live advanced publisher's owned block, let go of once.
unsafe fn release_advanced_publisher(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: a live block, read out once.
    let AdvBlock { state, engine } = unsafe { block.cast::<AdvBlock<AdvPubState>>().read() };
    if let Some(held) = engine.hold() {
        // SAFETY: the caller's: the engine held keeps the state's place standing.
        unsafe { free_advanced_publisher(state) };
        drop(held);
    }
    Z_OK
}

/// Retire the advanced publisher at `state` for the engine's last holder, which found its place
/// standing: retracted as its owner's release retracts it where its owner still holds it, then
/// its place given back whatever still counts in it (`crate::object_slot::retire_orphan`).
///
/// # Safety
/// `state` begins an [`AdvPubPlace`] the engine's last holder took as an orphan, its engine whole
/// and closed, retired once, here.
pub(crate) unsafe fn retire_orphan_publisher(state: *mut AdvPubState) {
    // SAFETY: the caller's.
    unsafe {
        if crate::object_slot::owner_holds::<AdvPubState, AdvPubKept>(state) {
            let engine = crate::object_slot::entity_engine(state);
            #[cfg(feature = "replay-cache")]
            end_answers(state, engine);
            (*core::ptr::addr_of_mut!((*state).block))
                .retract(&*core::ptr::addr_of!((*state).publisher), engine);
            crate::object_slot::drop_entity(state);
        }
        crate::object_slot::give_back_orphan::<AdvPubState, AdvPubKept>(state);
    }
}

crate::abi::impl_handle_ownership7!(
    ze_owned_advanced_publisher_t,
    ze_loaned_advanced_publisher_t,
    ze_moved_advanced_publisher_t,
    block release_advanced_publisher,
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

/// Publish through an advanced publisher (pico `ze_advanced_publisher_put`): the plain write's
/// one body (`crate::pubsub::write_family`) with the publisher's block handed in, which spends
/// the moved payload, encoding and attachment on every path, as pico does.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_put(
    pub_: *const ze_loaned_advanced_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *mut ze_advanced_publisher_put_options_t,
) -> ZResult {
    guarded(|| {
        crate::pubsub::write_family(
            WriteSource::Advanced(pub_),
            payload,
            WriteOf::advanced_put(options),
            DoorRetry::NONE,
            None,
        )
    })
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
    /// How long a query of the subscriber's, for a history or a recovery, waits with no answer: from
    /// the last one that came, so one that goes on coming is heard whole however long it takes. A
    /// program's `z_get` is over at its own timeout all the same.
    pub query_timeout_ms: u64,
    pub subscriber_detection: bool,
    pub subscriber_detection_metadata: *const z_loaned_keyexpr_t,
}

/// What `ze_advanced_subscriber_history_options_t` holds at its default beside zeroes: enabled.
const HISTORY_SET: &[Preset] =
    &[preset!(ze_advanced_subscriber_history_options_t, is_enabled: bool = true)];

/// The defaults [`ze_advanced_subscriber_history_options_default`] writes.
const HISTORY_DEFAULTS: Defaults = defaults!(ze_advanced_subscriber_history_options_t, HISTORY_SET);

/// Fill default history options (pico
/// `ze_advanced_subscriber_history_options_default`, `advanced_subscriber.c:1956`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_history_options_default(
    options: *mut ze_advanced_subscriber_history_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), HISTORY_DEFAULTS) };
}

/// What `ze_advanced_subscriber_last_sample_miss_detection_options_t` holds at its default beside zeroes: enabled.
const LAST_SAMPLE_MISS_SET: &[Preset] = &[
    preset!(ze_advanced_subscriber_last_sample_miss_detection_options_t, is_enabled: bool = true),
];

/// The defaults [`ze_advanced_subscriber_last_sample_miss_detection_options_default`] writes.
const LAST_SAMPLE_MISS_DEFAULTS: Defaults = defaults!(
    ze_advanced_subscriber_last_sample_miss_detection_options_t,
    LAST_SAMPLE_MISS_SET
);

/// Fill default last-sample-miss-detection options
/// (`advanced_subscriber.c:1963-1966`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_last_sample_miss_detection_options_default(
    options: *mut ze_advanced_subscriber_last_sample_miss_detection_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), LAST_SAMPLE_MISS_DEFAULTS) };
}

/// What `ze_advanced_subscriber_recovery_options_t` holds at its default over its last-sample block's own default: enabled, and
/// the last-sample block disabled.
const RECOVERY_SET: &[Preset] = &[
    preset!(ze_advanced_subscriber_recovery_options_t, is_enabled: bool = true),
    preset!(ze_advanced_subscriber_recovery_options_t, last_sample_miss_detection.is_enabled: bool = false),
];

/// The defaults [`ze_advanced_subscriber_recovery_options_default`] writes.
const RECOVERY_DEFAULTS: Defaults = defaults!(
    ze_advanced_subscriber_recovery_options_t,
    within[(
        core::mem::offset_of!(
            ze_advanced_subscriber_recovery_options_t,
            last_sample_miss_detection
        ),
        LAST_SAMPLE_MISS_SET,
    )],
    RECOVERY_SET
);

/// Fill default recovery options (`advanced_subscriber.c:1968-1972`). Note the
/// same fill-then-clear shape the publisher options use: the nested
/// last-sample block is defaulted ENABLED and then cleared.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_recovery_options_default(
    options: *mut ze_advanced_subscriber_recovery_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), RECOVERY_DEFAULTS) };
}

/// The defaults [`ze_advanced_subscriber_options_default`] writes: each embedded block as its own
/// default writes it, then the history and the recovery disabled.
const SUBSCRIBER_DEFAULTS: Defaults = defaults!(
    ze_advanced_subscriber_options_t,
    within [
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
    &[
        preset!(ze_advanced_subscriber_options_t, history.is_enabled: bool = false),
        preset!(ze_advanced_subscriber_options_t, recovery.is_enabled: bool = false),
    ]
);

/// Fill default advanced-subscriber options (`advanced_subscriber.c:1975-1987`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_options_default(
    options: *mut ze_advanced_subscriber_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), SUBSCRIBER_DEFAULTS) };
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
            let got = defaulted(CACHE_DEFAULTS, |at| {
                ze_advanced_publisher_cache_options_default(at.cast());
            });
            assert_eq!(got, zeroed_with(cache), "an enabled cache of one sample");

            let got = defaulted(SAMPLE_MISS_DEFAULTS, |at| {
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
                #[cfg(feature = "locality-options-sub")]
                {
                    want.publisher_options.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
                cache(&mut want.cache);
                want.cache.is_enabled = false;
                miss(&mut want.sample_miss_detection);
                want.sample_miss_detection.is_enabled = false;
            });
            let got = defaulted(PUBLISHER_DEFAULTS, |at| {
                ze_advanced_publisher_options_default(at.cast());
            });
            assert_eq!(got, want, "the blocks as their defaults, disabled");

            let zero = |bytes: std::vec::Vec<u8>| bytes.iter().all(|byte| *byte == 0);
            assert!(zero(defaulted(PUT_DEFAULTS, |at| {
                ze_advanced_publisher_put_options_default(at.cast());
            })));
            assert!(zero(defaulted(DELETE_DEFAULTS, |at| {
                ze_advanced_publisher_delete_options_default(at.cast());
            })));

            let got = defaulted(HISTORY_DEFAULTS, |at| {
                ze_advanced_subscriber_history_options_default(at.cast());
            });
            assert_eq!(got, zeroed_with(history), "an enabled history");

            let got = defaulted(LAST_SAMPLE_MISS_DEFAULTS, |at| {
                ze_advanced_subscriber_last_sample_miss_detection_options_default(at.cast());
            });
            assert_eq!(got, zeroed_with(last), "an enabled last-sample detection");

            let got = defaulted(RECOVERY_DEFAULTS, |at| {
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
            let got = defaulted(SUBSCRIBER_DEFAULTS, |at| {
                ze_advanced_subscriber_options_default(at.cast());
            });
            assert_eq!(got, want, "every block disabled");
        }
    }
}

/// The padding after the handle of an advanced subscriber: to pico's 152 B on a 64-bit host, to what
/// [`AdvBlock`] holds on a 32-bit one (`crate::abi::element_bytes_holding`).
const SUBSCRIBER_PAD: usize =
    crate::abi::element_bytes_holding(152, core::mem::size_of::<AdvBlock<c_void>>())
        - core::mem::size_of::<*mut c_void>();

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
    subscriber: core::mem::MaybeUninit<EngineSubscriber<crate::session::EngineUnder>>,
    /// R311y559 — as `AdvPubState`, for `ze_advanced_subscriber_keyexpr`: a borrow of the key the
    /// subscriber keeps, which no copy of this state's doubles.
    loaned_keyexpr: crate::abi::z_loaned_keyexpr_t,
    /// The `entity-key-declaration` of the session the subscriber was declared on, which a
    /// detection of late publishers declares its liveliness subscriber by: held in no byte where
    /// the build's domain of the policy is one value.
    entity_keys: crate::session_ext::EntityKeys,
}

/// An advanced subscriber's place: its state, which its owner lets go of, and what the host reads
/// past it ([`AdvSubKept`]); the last of the owner and the hold of the host's part
/// gives the place back (`crate::object_slot::Answering`).
pub(crate) type AdvSubPlace = crate::object_slot::Answering<AdvSubState, AdvSubKept>;

/// The C sample closure an advanced subscriber's host calls where its place keeps it, and for a
/// background subscriber a hold of its session's engine, which stands until the closure goes, as
/// zenoh-pico's session stands while a callback holds it. Let go of in that order, when the host
/// lets go of the sample callback ([`let_go_adv_sample`]).
pub(crate) struct SampleKept {
    closure: CClosure,
    // Held for its drop, which lets the session's engine go after the closure; never read.
    _session: Option<EngineHold>,
}

impl SampleKept {
    /// `closure`, kept with `session`, the hold of a background subscriber's session.
    fn new(closure: CClosure, session: Option<EngineHold>) -> Self {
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
    #[cfg(feature = "advanced-lent-storage")]
    storage: ZeroOption<crate::lent::GiveBack>,
    /// The samples the subscriber lost that no miss listener could be told of, which its part
    /// counts here and `zext_advanced_subscriber_get_losses` reads: kept with the place, so it is read
    /// through the loaned subscriber whatever the engine does with the part.
    losses: AtomicU64,
    /// The bits of the subscription's row, whose column holds the miss listeners, written as a
    /// listener is declared: what a listener's handle retracts by after the owner let go, while its
    /// keep holds the place. `0` before.
    miss_row: AtomicU64,
    core: SubscriberCore<crate::session::EngineUnder>,
}

impl AdvSubKept {
    /// `sample` kept, with nothing lodged and no hold for it, written in `at`, where it stays; every
    /// other field is left as the zeroes it is empty in.
    ///
    /// # Safety
    /// `at` is zero, valid for writes of a `Self`, aligned for it, and holds none.
    unsafe fn write_in(at: NonNull<Self>, sample: SampleKept) {
        let at = at.as_ptr();
        // SAFETY: the caller's: the one field written is written once through a pointer to it, not
        // null as it is inside the place, and the others are left zero, which each is empty in.
        unsafe {
            core::ptr::addr_of_mut!((*at).sample).write(sample);
            left_empty(core::ptr::addr_of_mut!((*at).core));
            left_empty(core::ptr::addr_of_mut!((*at).core_hold));
            #[cfg(feature = "advanced-lent-storage")]
            left_empty(core::ptr::addr_of_mut!((*at).storage));
            left_empty(core::ptr::addr_of_mut!((*at).losses));
            left_empty(core::ptr::addr_of_mut!((*at).miss_row));
        }
        // Every field is named here, so a field added and not named above fails to compile.
        let _every_field_written = |kept: &Self| {
            let Self {
                sample: _,
                core: _,
                core_hold: _,
                #[cfg(feature = "advanced-lent-storage")]
                    storage: _,
                losses: _,
                miss_row: _,
            } = kept;
        };
    }
}

// Every part is taken out by what holds it, and the engine is the lender's.
impl crate::object_slot::KeptPast for AdvSubKept {}

/// An advanced subscriber reaches its session's engine through its place, whose lender keeps the
/// one count, its owner's and every holder's after it alike.
impl crate::object_slot::SessionEntity for AdvSubState {
    type Placed = AdvSubPlace;
}

/// The engine of the session of the advanced subscriber whose place `state` begins, which stands
/// while the place does, as the place's lender reaches it.
///
/// # Safety
/// `state` begins an [`AdvSubPlace`], which stands for `'a`.
unsafe fn place_engine<'a>(state: *const AdvSubState) -> &'a crate::session::EngineUnder {
    // SAFETY: the caller's: the engine stands while the place does.
    unsafe { crate::object_slot::entity_engine(state) }
}

/// Where the advanced subscriber whose place `state` begins keeps its subscription's row for its
/// miss listeners (`AdvSubKept::miss_row`), read past its owner while the place stands.
///
/// # Safety
/// `state` begins an [`AdvSubPlace`], which stands for `'a`: its owner holds it, or a hold or a
/// keep counted in it does.
unsafe fn miss_row_of<'a>(state: *const AdvSubState) -> &'a AtomicU64 {
    // SAFETY: the caller's: the kept part stands with the place.
    unsafe { &(*crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(state)).miss_row }
}

/// How a C advanced subscriber's entities are declared: by the steps of this crate's plain doors,
/// as zenoh-pico declares its advanced subscriber out of its plain subscriber, liveliness subscriber
/// and token (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `z_result_t ze_declare_advanced_subscriber(const z_loaned_session_t *zs, ze_owned_advanced_subscriber_t *sub,`).
/// Each entity's key is declared as its plain entry point declares it, and the session's record of
/// the entity holds what names it from its declaration on, so nothing is kept for it here and a
/// refusal of any of them refuses the subscriber, as zenoh-pico's does.
struct PlainEntities<'a> {
    /// The caller's key: what the subscription is announced on, and what the heartbeat's key is
    /// joined to (`z_keyexpr_join`).
    caller: *const z_loaned_keyexpr_t,
    /// What every entity of the subscriber is declared on.
    of: crate::door::PartsOf<'a>,
    /// The links every entity of the subscriber is declared on: the set its session's config gives
    /// the subscriber's key, or every link. The entities are one subscriber's, so none is told
    /// where the subscription is not.
    links: EntityLinks,
    /// The code of the plain declaration refused, which ends the subscriber's: what the subscriber
    /// answers, as the host's error carries no code of this ABI.
    refused: core::cell::Cell<ZResult>,
}

impl<'a> PlainEntities<'a> {
    /// The entities of a subscriber on the caller's key `caller`, declared as `of` states on the
    /// links of `links`.
    ///
    /// # Safety
    /// `caller` is null or a live loan for as long as these stand.
    unsafe fn new(
        caller: *const z_loaned_keyexpr_t,
        of: crate::door::PartsOf<'a>,
        links: EntityLinks,
    ) -> Self {
        Self {
            caller,
            of,
            links,
            refused: core::cell::Cell::new(Z_ERR_GENERIC),
        }
    }

    /// The caller's key when this crate keeps it, whose declaration an entity's key shares when it
    /// covers the same prefix.
    fn existing(&self) -> Option<&DeclaredKeyexpr> {
        // SAFETY: the caller's key is null or a live loan while this stands (`Self::new`).
        unsafe { declared_of(self.caller) }
    }
}

impl Declarer<crate::session::EngineUnder> for PlainEntities<'_> {
    // Out of line: each entity of a subscriber, its token's included, is declared through this one
    // body.
    #[inline(never)]
    fn entity(
        &self,
        engine: &crate::session::EngineUnder,
        keyexpr: &str,
        role: EntityRole,
        order: ListenerAsk<wz_capi_port::OrderCallback<crate::session::Callbacks>>,
    ) -> Result<EntityRow, HostError> {
        // The host's own reach of the one engine the entities are of.
        debug_assert!(core::ptr::eq::<crate::session::Engine>(
            &**engine,
            EngineHold::as_ref(self.of.engine)
        ));
        crate::door::declare_part(
            facts_of(role),
            crate::door::PartsOf {
                // Every other entity is on a key made of the subscriber's own.
                derived: !matches!(role, EntityRole::Subscriber),
                ..self.of
            },
            keyexpr,
            self.existing(),
            crate::session::RowAsk::Listener(&mut Some(order)),
            self.links,
        )
        .map(|(row, _)| row)
        .map_err(|code| {
            self.refused.set(code);
            HostError::Refused("the session refused a declaration the subscriber is made of")
        })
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
    sample.with_view(|view| crate::pubsub::hand_sample(&kept.sample.closure, view));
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
/// program's callbacks, as each of zenoh-pico's is, for a question that names no session. A
/// listener retracted inside one is retracted in the column's turn its call runs in, and its
/// closure goes as the call returns.
fn in_callback_scope(mut tell: wz_session_core::thin_call::Step<'_>) {
    crate::ffi::InCallback::run(|| tell.call());
}

impl AdvSubState {
    /// Point the cached view at the key the subscriber keeps.
    fn bind(&mut self) {
        let keyexpr = self.keyexpr();
        self.loaned_keyexpr =
            crate::abi::z_loaned_keyexpr_t::borrowed(keyexpr.as_ptr(), keyexpr.len());
    }

    /// The subscriber, which every state a handle names holds.
    fn subscriber(&self) -> &EngineSubscriber<crate::session::EngineUnder> {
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
    guarded(|| {
        declare_advanced_subscriber(
            zs,
            subscriber,
            keyexpr,
            callback,
            options,
            #[cfg(feature = "advanced-lent-storage")]
            None,
            #[cfg(feature = "link-history-gate")]
            false,
        )
    })
}

/// The body of every door that declares an owned advanced subscriber: pico's, and the one whose
/// subscriber holds samples back in bytes the program lends (`storage`, given back on every
/// refusal and once the subscriber's part is gone; refused with `Z_EINVAL` when shorter than
/// `zext_advanced_subscriber_storage_size(1, 0)`), and that gates each new link on its history
/// where `link_history` asks it (`link-history-gate`; `Z_EINVAL` where `options` ask no
/// history).
///
/// # Safety
/// The doors' arguments, as `ze_declare_advanced_subscriber` takes them.
// Out of line: the advanced subscriber's two doors declare through this one body.
#[inline(never)]
pub(crate) unsafe fn declare_advanced_subscriber(
    zs: *const z_loaned_session_t,
    subscriber: *mut ze_owned_advanced_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
    #[cfg(feature = "advanced-lent-storage")] storage: Option<
        crate::history_storage::HistoryStorage,
    >,
    #[cfg(feature = "link-history-gate")] link_history: bool,
) -> ZResult {
    if subscriber.is_null() || callback.is_null() {
        crate::pubsub::z_closure_sample_drop(callback);
        return Z_ERR_NULL;
    }
    *subscriber = ze_owned_advanced_subscriber_t::null_value();
    match declare_subscriber_state(
        zs,
        keyexpr,
        callback,
        options,
        false,
        #[cfg(feature = "advanced-lent-storage")]
        storage,
        #[cfg(feature = "link-history-gate")]
        link_history,
    ) {
        Ok((state, engine)) => {
            write_block(subscriber.cast(), state, engine);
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
unsafe fn take_sample_closure(callback: *mut z_moved_closure_sample_t) -> CClosure {
    let owned = &mut (*callback)._this;
    let closure = CClosure::uncounted(owned.context, owned.call, owned.drop);
    *owned = z_owned_closure_sample_t::null_value();
    closure
}

/// What an advanced subscriber's declaration answers for the cause its host refused it by, where
/// `entity` is the code a plain declaration it is made of was refused with, the generic error where
/// none was.
///
/// Out of line: the declaration reaches it on its refusal path alone.
#[cold]
#[inline(never)]
fn subscriber_refusal_code(refused: &HostError, entity: ZResult) -> ZResult {
    match refused {
        // A bound that asks for nothing is the caller's, as upstream's own builder refuses it.
        HostError::HistoryBoundZero { .. } => Z_EINVAL,
        // A link's gate waits on the history, which the caller's options do not ask.
        #[cfg(feature = "link-history-gate")]
        HostError::LinkGateWithoutHistory => Z_EINVAL,
        // The engine's own refusal, as a plain entity's door answers its cause.
        HostError::Declined(refusal) => {
            crate::refusal::refusal_code(*refusal, crate::refusal::Door::Entity)
        }
        // A plain declaration the subscriber is made of, refused with its own code, as
        // zenoh-pico's subscriber answers it
        // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `_Z_CLEAN_RETURN_IF_ERR(z_declare_subscriber(zs, &sub->_val._subscriber, keyexpr,`);
        // the generic error for what the host refused itself.
        _ => entity,
    }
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
/// before it answers, `Z_EINVAL` for bytes too short for a hold-back of one record. With none lent
/// it holds them back in the bytes its place ends in.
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
    #[cfg(feature = "advanced-lent-storage")] storage: Option<
        crate::history_storage::HistoryStorage,
    >,
    #[cfg(feature = "link-history-gate")] link_history: bool,
) -> Result<(*mut AdvSubState, crate::session::EngineWeak), ZResult> {
    // Consume the moved closure FIRST (consume-on-all-paths).
    let closure = take_sample_closure(callback);
    // The lent bytes are checked before anything is taken; a refusal drops their give-back, which
    // releases them.
    #[cfg(feature = "advanced-lent-storage")]
    let lent = match storage {
        Some(storage) => {
            // SAFETY: the caller's: the bytes are the library's until their release, which runs
            // only once the part that reads them is gone (`give_back_core`).
            let hold_back = unsafe { HoldBack::lent(storage.lent.span(), storage.overflow) };
            Some((hold_back.ok_or(Z_EINVAL)?, storage.back))
        }
        None => None,
    };

    // A session opened without histories takes none: the closure and the lent bytes taken above
    // are released as this returns.
    #[cfg(feature = "open-named")]
    if crate::behaviours::withheld(zs, crate::behaviours::HISTORIES) {
        return Err(crate::result::ZEXT_ERR_BEHAVIOUR_UNNAMED);
    }

    // A closed session takes no declaration; the closure consumed above runs its drop. The set
    // the subscriber's own row of the closed key set names is read with its key, and every entity
    // of it takes it.
    #[cfg(feature = "entity-link-table")]
    let mut set = LinkRestriction::Any;
    let (handle, ke) = crate::session::declaration_prologue(
        zs,
        keyexpr,
        crate::session::OnClosed::Refuse,
        Some(crate::session::Told::Declaration),
        #[cfg(feature = "entity-link-table")]
        (
            Some(wz_session_core::key_gate::EntityKind::Subscriber),
            &mut set,
        ),
    )?;
    #[cfg(feature = "entity-link-table")]
    let links = EntityLinks::of(set);
    #[cfg(not(feature = "entity-link-table"))]
    let links = EntityLinks::ANY;
    let engine = engine_held(handle);
    let slot = crate::object_slot::Slot::<AdvSubPlace>::take_entity(
        engine,
        crate::object_slot::Kind::AdvancedSubscriber,
    )
    .ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    // Bytes the program lent go back with the part's place, before its hold (`give_back_core`).
    #[cfg(feature = "advanced-lent-storage")]
    let (hold_back, lent_back) = match lent {
        Some((hold_back, back)) => (hold_back, Some(back)),
        None => (hold_back_in_place(&slot), None),
    };
    #[cfg(not(feature = "advanced-lent-storage"))]
    let hold_back = hold_back_in_place(&slot);
    let entity_keys = handle.ext.entity_keys();
    let write_state = |at: NonNull<AdvSubState>| {
        // SAFETY: the place `write_at` hands is valid for writes of the state and holds none.
        unsafe {
            at.as_ptr().write(AdvSubState {
                subscriber: core::mem::MaybeUninit::uninit(),
                loaned_keyexpr: crate::abi::z_loaned_keyexpr_t::borrowed(core::ptr::null(), 0),
                entity_keys,
            })
        }
    };
    let write_kept = |at: NonNull<AdvSubKept>| {
        let sample = SampleKept::new(closure, background.then(|| engine.clone()));
        // SAFETY: as above.
        unsafe { AdvSubKept::write_in(at, sample) };
    };
    let write = |at: *mut AdvSubPlace| {
        // SAFETY: the slot hands a zeroed place valid for writes of an `AdvSubPlace`, holding none;
        // the two writers write its state and what it keeps whole.
        unsafe { crate::object_slot::Answering::write_at(at, write_state, write_kept) }
    };
    // SAFETY: `write` leaves a whole `AdvSubPlace` in the place it is handed.
    let state = unsafe { slot.fill_in_place(write) }.cast::<AdvSubState>();
    // SAFETY: `state` was filled for an `AdvSubPlace` just above, and its owner holds it.
    let kept = unsafe { crate::object_slot::kept_at::<AdvSubState, AdvSubKept>(state) };
    // The closure keeps no count of its own: the part holds the callback, and the part's hold of
    // the place, taken below, outlives it, so the place stands until the host lets go of it.
    // SAFETY: as above; nothing calls the callback before the part is made, the hold taken with it,
    // and a C sample closure is called from any thread (`CClosure` is `Sync` for it), and from
    // inside one of its own calls, as zenoh-pico's subscriber calls it; `hand_adv_sample` reads the
    // place shared.
    let on_sample = unsafe {
        OnSample::lent(
            hand_adv_sample,
            state.cast::<c_void>(),
            Some(let_go_adv_sample),
        )
    };
    // The host's part is made in the place, which holds the place once for it, as a closure does:
    // the engine's let-go of the subscription's column gives the hold back, so the place goes back
    // after the part, and the close waits for it.
    // SAFETY: as above; the hold is written before the part is made, beside it in the place, which
    // it keeps standing until it is given back, once, by the part's let-go or the refusal.
    let core = unsafe {
        (*kept)
            .core_hold
            .write(crate::object_slot::count_in_place::<AdvSubState, AdvSubKept>(state).hold());
        // The place is zero, so nothing held before is dropped here.
        #[cfg(feature = "advanced-lent-storage")]
        core::ptr::addr_of_mut!((*kept).storage).write(lent_back.into());
        LentCore::new(
            core::ptr::NonNull::new_unchecked(core::ptr::addr_of_mut!((*kept).core)),
            give_back_core,
            kept.cast::<c_void>(),
        )
    };
    let core = core.holding_back_in(hold_back);
    // SAFETY: the count lies in the place beside the part, which stands until after the part and
    // every holder of it are gone, as the core does.
    let core = unsafe {
        core.counting_losses_in(NonNull::new_unchecked(core::ptr::addr_of_mut!(
            (*kept).losses
        )))
    };
    // pico builds this subscriber from plain entities, each declaring and naming its key the way
    // its own entry point does, derived from the caller's key.
    // SAFETY: the caller's key is a live loan for this call, past the declaration below.
    let entities = unsafe {
        PlainEntities::new(
            keyexpr,
            crate::write_filter::PicoSession::of(handle).parts(),
            links,
        )
    };
    let opts = advanced_subscriber_options(options).with_source_sweep(handle.ext.sweeps_sources);
    #[cfg(feature = "link-history-gate")]
    let opts = if link_history {
        opts.with_link_history()
    } else {
        opts
    };
    // The subscriber is declared in the state's place, which was filled with none.
    // SAFETY: as above; nothing else reaches the field until the state is handed out.
    let place = unsafe { &mut *core::ptr::addr_of_mut!((*state).subscriber) };
    // SAFETY: the subscriber and every part of it lie in the place, which its owner's release, or
    // the engine's last holder, retires before the engine goes.
    let under = unsafe { crate::session::under(engine) };
    let declared = EngineSubscriber::declare_in(
        place,
        &under,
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
            Ok((state, EngineHold::weak(engine)))
        }
        Err(refused) => {
            // The refusal dropped the sample callback, which let the closure go, and the host's
            // part, whose place goes back once nothing holds it; the owner lets go of the place
            // with the state.
            retire_state(state);
            Err(subscriber_refusal_code(&refused, entities.refused.get()))
        }
    }
}

/// Where the subscriber placed in `slot` holds samples back when the program lent it no bytes: those
/// its place ends in.
fn hold_back_in_place(slot: &crate::object_slot::Slot<AdvSubPlace>) -> HoldBack {
    // SAFETY: the slot is a place of a subscriber's its session lent, whose bytes past the object are
    // reached by the subscriber's part alone, which goes before the place does (`give_back_core`).
    unsafe {
        let (span, late) = crate::object_slot::SUBSCRIBER_PLACE.span(slot.base());
        HoldBack::in_place(span, late)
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
        #[cfg(feature = "advanced-lent-storage")]
        drop((*kept).storage.take());
        drop((*kept).core_hold.assume_init_read());
    }
}

/// Let go of an advanced subscriber: everything it declared is retracted, which lets the host let
/// go of its sample callback after the last call; every miss listener it owns, background and
/// handled, is retracted first, as zenoh-pico clears its miss handlers at the undeclare, in the
/// column's turn, so outside a callback the release waits for a call running one (pico's
/// `_z_sync_group_wait`) and inside one its closure goes as its call returns; and the place goes
/// back with the last of the handle, the listeners' handles and the closures. Answers what the
/// undeclarations of its subscriptions found (`EngineSubscriber::undeclare`).
///
/// # Safety
/// `state` is a live handle [`declare_subscriber_state`] made, let go of once.
unsafe fn free_advanced_subscriber(state: *mut AdvSubState) -> wz_capi_port::Retraction {
    // The undeclaration joins the engine's let-goes last, so the closures it let go of were
    // dropped when it returns.
    let found = (*state).subscriber.assume_init_read().undeclare();
    retire_state(state);
    found
}

/// What lets go of a live advanced subscriber's block, its family's drop and its undeclaration
/// ([`free_advanced_subscriber`]) under a hold of its session: the state its block names let go
/// of, answering as zenoh-pico's undeclaration does, `Z_ERR_SESSION_CLOSED` for one its session's
/// close had ended and for one whose session went, which retired it, and whose block lets go of
/// its weak hold alone (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `z_result_t ret = z_undeclare_subscriber(z_subscriber_move(&sub->_subscriber));`).
///
/// # Safety
/// `block` is a live advanced subscriber's owned block, let go of once.
unsafe fn release_advanced_subscriber(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: a live block, read out once.
    let AdvBlock { state, engine } = unsafe { block.cast::<AdvBlock<AdvSubState>>().read() };
    let Some(held) = engine.hold() else {
        return Z_ERR_SESSION_CLOSED;
    };
    // SAFETY: the caller's: the engine held keeps the state's place standing.
    let found = unsafe { free_advanced_subscriber(state) };
    crate::session::undeclared(&held, crate::entity_handle::retraction_code(found))
}

/// Retire the advanced subscriber at `state` for the engine's last holder, which found its place
/// standing: undeclared as its owner's release undeclares it where its owner still holds it, then
/// its place given back whatever still counts in it (`crate::object_slot::retire_orphan`).
///
/// # Safety
/// `state` begins an [`AdvSubPlace`] the engine's last holder took as an orphan, its engine whole
/// and closed, retired once, here.
pub(crate) unsafe fn retire_orphan_subscriber(state: *mut AdvSubState) {
    // SAFETY: the caller's.
    unsafe {
        if crate::object_slot::owner_holds::<AdvSubState, AdvSubKept>(state) {
            let _ = (*state).subscriber.assume_init_read().undeclare();
            crate::object_slot::drop_entity(state);
        }
        crate::object_slot::give_back_orphan::<AdvSubState, AdvSubKept>(state);
    }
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

/// The word of an owned listener's handle that names it in its subscriber's table
/// ([`ListenerName::word`]): a number, never read through.
fn name_word(name: ListenerName) -> *mut c_void {
    core::ptr::null_mut::<u8>()
        .wrapping_add(name.word())
        .cast::<c_void>()
}

/// The name [`name_word`] holds.
fn name_of(word: *mut c_void) -> ListenerName {
    ListenerName::from_word(word as usize)
}

/// Install a sample-miss listener (pico
/// `ze_advanced_subscriber_declare_sample_miss_listener`). Consumes the moved
/// closure on every path. A null subscriber and one undeclared or dropped are refused with
/// `Z_ERR_ENTITY_UNKNOWN`, pico's one code for both
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `if (subscriber == NULL || _Z_RC_IS_NULL(&subscriber->_state)) {`), as they are by its
/// background form and by the detection of publishers; one whose session closed is refused with
/// `Z_ERR_CANCELLED` (same file @ `return Z_ERR_CANCELLED;`).
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_declare_sample_miss_listener(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    listener: *mut ze_owned_sample_miss_listener_t,
    callback: *mut ze_moved_closure_miss_t,
) -> ZResult {
    declare_miss_listener_on(subscriber, Some(listener), callback)
}

/// What both miss listener doors declare, the form as data: `out` is the handle the owned form
/// writes, which it refuses null; the background form has none, and its listener leaves with the
/// subscriber, whose undeclare retracts every row it owns and waits for a call still running one.
/// Consumes the moved closure on every path.
///
/// # Safety
/// As the doors': `subscriber` null or a live loaned advanced subscriber, `callback` null or a valid
/// moved miss closure, `out`'s handle null or writable.
// Out of line: each door would inline the closure's checks and the row's declaration.
#[inline(never)]
unsafe fn declare_miss_listener_on(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    out: Option<*mut ze_owned_sample_miss_listener_t>,
    callback: *mut ze_moved_closure_miss_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        // Consume the moved closure FIRST. Its row is what an undeclare waits on, so it is counted
        // in nothing.
        let parts = take_miss_listener(callback);

        if let Some(listener) = out {
            if listener.is_null() {
                return Z_ERR_NULL;
            }
            *listener = ze_owned_sample_miss_listener_t::null_value();
        }
        // The state as its place was filled, as the row and the keep are read past it; none of a
        // subscriber whose session went, which retired it.
        let (state, engine) = match reach_block::<AdvSubState>(subscriber.cast()) {
            Reached::Vacant => return Z_ERR_ENTITY_UNKNOWN,
            Reached::Gone => return crate::result::Z_ERR_CANCELLED,
            Reached::Live(state, engine) => (state.cast_const(), engine),
        };
        let name = match declare_miss_row(state, parts) {
            Ok(name) => name,
            Err(code) => return code,
        };
        if let Some(listener) = out {
            // The handle keeps the subscriber's place, whose kept part holds the subscription's row,
            // in its one word, its name in the next, and a weak hold of its session in the last,
            // so it reaches the place no more once the engine's last holder retired it; the
            // subscriber's undeclare does not wait for it.
            (*listener).handle = crate::object_slot::keep_entity::<AdvSubState, AdvSubKept>(state)
                .into_place()
                .as_ptr();
            (*listener)._pad = [name_word(name), core::ptr::null_mut()];
            core::ptr::addr_of_mut!((*listener)._pad[1])
                .cast::<crate::session::EngineWeak>()
                .write(EngineHold::weak(&engine));
        }
        Z_OK
    })
}

/// Take the closure out of a moved miss closure, leaving the gravestone —
/// the consume-on-every-path step both listener forms open with — as the
/// callback of a listener row ([`miss_listener`]).
///
/// # Safety
/// `callback` must be non-null and point at a valid moved miss closure.
unsafe fn take_miss_listener(callback: *mut ze_moved_closure_miss_t) -> MissCallback {
    let owned = &mut (*callback)._this;
    let listener = miss_listener(owned.context, owned.call, owned.drop);
    *owned = ze_owned_closure_miss_t::null_value();
    listener
}

/// A listener's function for a closure that holds no function: the listener is declared and
/// never calls the program, and its `drop(context)` runs as it goes.
unsafe extern "C" fn no_miss_call(_event: *const c_void, _context: *mut c_void) {}

/// A C miss closure as a listener's callback: its function over a `ze_miss_t`, called with the
/// event the subscriber's hand-out hands it, laid out as a `ze_miss_t`
/// ([`wz_ext_pubsub::advanced_subscriber::MissEvent`]), its context, and its drop, run once by the
/// listener.
fn miss_listener(
    context: *mut c_void,
    call: ze_closure_miss_callback_t,
    on_drop: z_closure_drop_callback_t,
) -> MissCallback {
    let function: MissCallFn = match call {
        // SAFETY: two `extern "C"` functions whose arguments differ only in the type a raw pointer
        // points at are called alike (pointers to sized types are ABI-compatible), and the row
        // calls this one with the `ze_miss_t` it reads alone.
        Some(call) => unsafe {
            core::mem::transmute::<unsafe extern "C" fn(*const ze_miss_t, *mut c_void), MissCallFn>(
                call,
            )
        },
        None => no_miss_call,
    };
    // SAFETY: the C program's contract for a closure it hands the session: the function may be
    // called with the context from the session's threads, from inside one of its own calls too, as
    // zenoh-pico's subscriber calls it, and the drop runs once, after the last call, which the
    // listener holds to.
    unsafe { MissCallback::raw(function, context, on_drop) }
}

/// Declare `listener` a miss listener of the advanced subscriber whose state is `state`, in the
/// table its part holds: its name, or the code it is refused with, its closure let go of here,
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` one past the subscriber's `MAX_SAMPLE_MISS_LISTENERS`, as
/// zenoh-pico refuses what its heap cannot hold, and `Z_ERR_CANCELLED` once its session
/// closed, which alone retracts the subscription of a live subscriber: pico's code for a
/// subscriber whose close began, the cell
/// `ze_advanced_subscriber_declare_sample_miss_listener 1 live-empty`.
///
/// # Safety
/// `state` is a live advanced subscriber's state, whose owner holds its place.
unsafe fn declare_miss_row(
    state: *const AdvSubState,
    listener: MissCallback,
) -> Result<ListenerName, ZResult> {
    // SAFETY: the caller's: the owner holds the place and its subscriber.
    let subscriber = unsafe { (*state).subscriber() };
    if let Some(row) = subscriber.subscription_row() {
        // Written before any handle names the listener, which reads it past the owner.
        // SAFETY: as above.
        unsafe { miss_row_of(state) }.store(row.bits(), Ordering::Release);
    }
    subscriber
        .declare_miss_callback(listener)
        .map_err(|refused| match refused {
            MissRefused::Full(callback) => {
                drop(callback);
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            }
            MissRefused::Gone => crate::result::Z_ERR_CANCELLED,
        })
}

/// Zero an owned sample-miss listener.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_sample_miss_listener_null(
    listener: *mut ze_owned_sample_miss_listener_t,
) {
    crate::abi::owned_row!(
        null ze_owned_sample_miss_listener_t,
        ze_internal_sample_miss_listener_null,
    );
    if !listener.is_null() {
        *listener = ze_owned_sample_miss_listener_t::null_value();
    }
}

/// `true` iff the listener is live.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_sample_miss_listener_check(
    listener: *const ze_owned_sample_miss_listener_t,
) -> bool {
    crate::abi::owned_row!(
        check ze_owned_sample_miss_listener_t,
        ze_internal_sample_miss_listener_check,
    );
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
    crate::abi::owned_row!(take ze_owned_sample_miss_listener_t, ze_sample_miss_listener_take);
    crate::abi::obj_move(
        dst.cast(),
        src.cast(),
        <ze_owned_sample_miss_listener_t>::facts(),
    );
}

/// Retract a sample-miss listener (pico `ze_undeclare_sample_miss_listener`). One that names no
/// subscriber, a gravestone or a null pointer, is refused `Z_EINVAL`, as pico refuses it
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `z_result_t _ze_sample_miss_listener_drop(_ze_sample_miss_listener_t *listener) {`).
#[no_mangle]
pub unsafe extern "C" fn ze_undeclare_sample_miss_listener(
    listener: *mut ze_moved_sample_miss_listener_t,
) -> ZResult {
    crate::abi::owned_row!(
        drop ze_owned_sample_miss_listener_t,
        ze_undeclare_sample_miss_listener
    );
    guarded(|| {
        crate::abi::obj_retire(
            listener.cast(),
            Z_EINVAL,
            <ze_owned_sample_miss_listener_t>::facts(),
        )
    })
}

/// The release of a live sample-miss listener, given its block, which the rule's one drop body
/// runs.
///
/// # Safety
/// `block` is a live listener's block, let go of once.
unsafe fn release_miss_listener(block: *mut u8) -> ZResult {
    let listener = block.cast::<ze_owned_sample_miss_listener_t>();
    let [name, _] = (*listener)._pad;
    let state = (*listener).handle.cast::<AdvSubState>();
    // The weak hold of the session written with the handle, read out once. A listener whose
    // session went finds its subscriber's place retired with it, and its keep with the place.
    let engine = core::ptr::addr_of!((*listener)._pad[1])
        .cast::<crate::session::EngineWeak>()
        .read();
    let Some(held) = engine.hold() else {
        return Z_OK;
    };
    // A live listener's handle is a keep of its subscriber's place parted into its word
    // (`KeptIn::into_place`), taken back once, here, and let go of after the listener is
    // retracted in its subscription's column's turn: outside a callback of that column the
    // retraction returns once no call runs its closure and its `drop(context)` has run, inside
    // its own call the closure goes as the call returns. A listener its subscriber's undeclare
    // retracted first is named by no row now, and nothing happens.
    let kept = crate::object_slot::adopt_keep::<AdvSubState, AdvSubKept>(state);
    let row = EntityRow::from_bits(miss_row_of(state).load(Ordering::Acquire));
    retract_miss_callback(place_engine(state), row, name_of(name));
    drop(kept);
    drop(held);
    Z_OK
}

crate::abi::impl_type_facts!(ze_owned_sample_miss_listener_t, block release_miss_listener);

/// Drop a sample-miss listener (pico `ze_sample_miss_listener_drop`): its undeclaration, the
/// answer not returned.
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_drop(
    listener: *mut ze_moved_sample_miss_listener_t,
) {
    crate::abi::owned_row!(drop ze_owned_sample_miss_listener_t, ze_sample_miss_listener_drop);
    crate::abi::obj_drop(listener.cast(), <ze_owned_sample_miss_listener_t>::facts());
}

// --- losses no listener is told of -------------------------------------------

/// What an advanced subscriber lost that no miss listener was told of yet, as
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
    /// The samples of no source lost since the subscriber was declared, and of holes no miss listener
    /// was told of yet, and one for each history of the subscriber's that came short, where no numbers
    /// tell what it left out. Saturates.
    pub unattributed: u64,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_advanced_subscriber_losses_t, unattributed) == 8);
    assert!(size_of::<zext_advanced_subscriber_losses_t>() == 16);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_advanced_subscriber_losses_t);

/// The samples an advanced subscriber lost that no miss listener was told of yet: a sample of no
/// source (a timestamped source's, or one with neither) that it had no room to hold back and no cache
/// gave again, or that the engine could no longer hand on, and those of a sequenced source's hole met
/// while no miss listener stood, until the first declared after is told them. wz's own door, declared
/// in `zext.h`.
///
/// One history of the subscriber's that came short counts one, and not one for each query that asked
/// for it. Where the numbers of its publishers tell all that is missing, the miss listeners are told
/// and this counts none. One asked for later, of a late publisher or of a link that is back, that comes
/// short too is another, and counts one more.
///
/// `Z_OK` and the count; `Z_ERR_NULL` for a NULL `out` or subscriber; `Z_EINVAL` for a
/// `struct_size` short of the base; `Z_ERR_SESSION_CLOSED` for a subscriber whose session went,
/// which retired it. A refusal writes nothing.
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
        // SAFETY: the caller's: a live loan, whose place stands while its engine is held.
        let (state, _engine) = match unsafe { reach_block::<AdvSubState>(subscriber.cast()) } {
            Reached::Vacant => return Z_ERR_NULL,
            Reached::Gone => return crate::result::Z_ERR_SESSION_CLOSED,
            Reached::Live(state, engine) => (state, engine),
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
    // A null handle asks for the background form, as pico's own null one does.
    let out = (!liveliness_subscriber.is_null()).then_some(liveliness_subscriber);
    detect_publishers_on(subscriber, out, callback, options)
}

/// What both detection doors declare, the form as data: a liveliness subscriber on the
/// publisher-detection key of `subscriber`'s key, made as the plain liveliness subscriber is. `out`
/// is the handle the owned form writes; the background form has none, so it refuses a closed
/// session, and its closure holds the session's engine until the row lets go of it. No place of
/// the session's is taken for it.
/// Consumes the moved closure on every path.
///
/// R2959 — upstream builds this listener with the plain `z_liveliness_declare_subscriber`
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `z_liveliness_declare_subscriber(&sess_rc, liveliness_subscriber, z_keyexpr_loan(&keyexpr), callback, &opt);`),
/// so it gets that call's whole-key declaration and interest on it.
///
/// # Safety
/// As the doors': `subscriber` null or a live loaned advanced subscriber, `callback` null or a
/// valid moved closure, `options` null or valid, `out`'s handle writable.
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

        // The engine held for the call; a subscriber whose session went was retired with it.
        let (state, engine) = match reach_block::<AdvSubState>(subscriber.cast()) {
            Reached::Vacant => return Z_ERR_ENTITY_UNKNOWN,
            Reached::Gone => return crate::result::Z_ERR_SESSION_CLOSED,
            Reached::Live(state, engine) => (&*state, engine),
        };
        if out.is_none() {
            if let Some(code) = crate::session::shut_code(&engine) {
                return code;
            }
        }
        let mut key = wz_ext_pubsub::advanced_ke::AdvKey::new();
        let Some(ke) =
            wz_ext_pubsub::advanced_ke::publisher_detection_key(state.keyexpr(), &mut key)
        else {
            return Z_ERR_GENERIC;
        };
        let history = !options.is_null() && (*options).history;
        // The background form's closure holds the session's engine until the row lets it go.
        let session = match out {
            Some(_) => None,
            None => Some(EngineHold::into_let_go(engine.clone())),
        };
        // Its closure lies in its row, as a session's own liveliness subscriber's does, and its
        // handle is that one's ([`crate::entity_handle::EntityHandle`]); a background one keeps
        // none, its row letting the closure go.
        match crate::liveliness::declare_liveliness_subscriber_in(
            &engine,
            state.entity_keys,
            ke,
            closure,
            history,
            session,
        ) {
            Ok(row) => {
                if let Some(handle) = out {
                    handle
                        .cast::<crate::entity_handle::EntityHandle>()
                        .write(crate::entity_handle::EntityHandle::declared(&engine, row));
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
// listener are three words on any host; the publisher and the subscriber are a handle and a weak
// hold of their session, the publisher's key loan after them, padded to the 64-bit measurement and
// alone elsewhere, where `csrc/pico_layout_pins.c` holds them against pico's header.
const _: () = {
    use core::mem::size_of;
    const WORD: usize = size_of::<*mut c_void>();
    assert!(size_of::<ze_miss_t>() == 24);
    assert!(size_of::<ze_owned_closure_miss_t>() == 3 * WORD);
    assert!(
        size_of::<ze_owned_advanced_publisher_t>()
            == crate::abi::element_bytes_holding(224, 3 * WORD)
    );
    assert!(
        size_of::<ze_owned_advanced_subscriber_t>()
            == crate::abi::element_bytes_holding(152, 2 * WORD)
    );
    assert!(size_of::<ze_owned_sample_miss_listener_t>() == 3 * WORD);
    // A listener's block holds its session's weak hold in its last word.
    assert!(size_of::<crate::session::EngineWeak>() == WORD);
};

// The option structs, as the 64-bit host lays them out. They mix pointers, `size_t`, `bool`,
// enums and `uint64_t`, whose alignment a 32-bit ABI decides (4 on 32-bit x86 Linux, 8 on
// Windows), so their 32-bit sizes are not these halved; the `repr(C)` mirrors of the header's
// fields take them from the target (the crate root says how a 32-bit build is held).
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::size_of;
    // The embedded `z_publisher_options_t` gains `allowed_destination` with
    // `locality-options-sub` (24 -> 32 B), which moves everything after it.
    assert!(
        size_of::<ze_advanced_publisher_options_t>()
            == if cfg!(feature = "locality-options-sub") {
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

/// Publish a DELETE through an advanced publisher (pico `ze_advanced_publisher_delete`): the plain
/// write's one body with the publisher's block handed in, answering the underlying send's result
/// as upstream returns it from both entry points (`src/api/advanced_publisher.c:407,423`, one
/// `_z_publisher_*_impl` call each). A delete with no peer to hear it is `Z_OK`, as a put with
/// none is: the write filter holds it back and the send that follows is not an error.
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher; `options` must be null or a valid
/// delete-options struct, its timestamp null or a live one.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete(
    pub_: *const ze_loaned_advanced_publisher_t,
    options: *const ze_advanced_publisher_delete_options_t,
) -> ZResult {
    guarded(|| {
        crate::pubsub::write_family(
            WriteSource::Advanced(pub_),
            core::ptr::null_mut(),
            WriteOf::advanced_delete(options),
            DoorRetry::NONE,
            None,
        )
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
        with_advanced_publisher_filter(publisher, |filter| {
            crate::matching::status_on_filter(filter, matching_status)
        })
    })
}

/// Watch an advanced publisher's matching status (pico
/// `ze_advanced_publisher_declare_matching_listener`).
///
/// # Safety
/// `publisher` must be null or a live loaned advanced publisher; `listener`
/// must be valid and writable; `callback` must be a valid moved closure, which
/// is consumed on every path.
// Out of line: the background door is a jump to it.
#[inline(never)]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_declare_matching_listener(
    publisher: *const ze_loaned_advanced_publisher_t,
    listener: *mut crate::matching::z_owned_matching_listener_t,
    callback: *mut crate::matching::z_moved_closure_matching_status_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        with_advanced_publisher_filter(publisher, |filter| {
            crate::matching::declare_on_filter(filter.ok(), publisher.cast(), listener, callback)
        })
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
/// `body` is run on the filter, its session's engine held for the call, or on the code a matching
/// door answers where there is none: `Z_ERR_NULL` for a null pointer or a vacant block and
/// `Z_ERR_SESSION_CLOSED` for a publisher whose session went, as a plain publisher's are
/// (`crate::write_filter::with_filter`).
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher.
unsafe fn with_advanced_publisher_filter<R>(
    pub_: *const ze_loaned_advanced_publisher_t,
    body: impl FnOnce(Result<crate::write_filter::FilterOn<'_>, ZResult>) -> R,
) -> R {
    // SAFETY: the caller's.
    match unsafe { reach_block::<AdvPubState>(pub_.cast()) } {
        Reached::Vacant => body(Err(crate::abi::vacant_code(pub_, crate::result::Z_EINVAL))),
        Reached::Gone => body(Err(Z_ERR_SESSION_CLOSED)),
        // SAFETY: the engine held keeps the state's place standing for the call.
        Reached::Live(state, engine) => body(Ok(unsafe { &(*state).publisher }.filter_on(&engine))),
    }
}

/// Declare a miss listener that lives as long as its subscriber (pico
/// `ze_advanced_subscriber_declare_background_sample_miss_listener`).
///
/// The BACKGROUND form: the same closure joins the same set as the owned
/// form's, and there is no handle to retract it with, so it leaves when the
/// subscriber's own state does. It is not the owned door with a null listener,
/// which that door refuses: the two share the body that is told which form it
/// declares.
///
/// # Safety
/// `subscriber` must be null or a live loaned advanced subscriber; `callback`
/// must be a valid moved miss closure, consumed on every path.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_declare_background_sample_miss_listener(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    callback: *mut ze_moved_closure_miss_t,
) -> ZResult {
    declare_miss_listener_on(subscriber, None, callback)
}

/// The `eid` of a loaned advanced publisher and the engine whose session's zid it is said of, for
/// [`crate::session::ze_advanced_publisher_id`] (R311y559).
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher.
pub(crate) unsafe fn advanced_publisher_identity(
    pub_: *const ze_loaned_advanced_publisher_t,
) -> Option<(EngineHold, wz_session_core::wire_id::EntityId)> {
    // The wrapped publisher's entity id, as pico's `ze_advanced_publisher_id` is
    // `z_publisher_id` of the publisher it wraps.
    // SAFETY: the caller's.
    let Reached::Live(state, engine) = (unsafe { reach_block::<AdvPubState>(pub_.cast()) }) else {
        return None;
    };
    // SAFETY: the engine held keeps the state's place standing for the call.
    let eid = unsafe { &(*state).publisher }.entity_id(&engine);
    Some((engine, eid))
}

/// The loan of the key of the publisher a loaned advanced publisher wraps, in the words of its
/// filter's row ([`crate::write_filter::WriteFilter::lend`]): the wrapped publisher's own key,
/// declaration and all, as pico's `z_publisher_keyexpr(&pub->_publisher)` is, so a put made on
/// the loan aliases; lent past its session, as that is.
///
/// # Safety
/// As [`advanced_publisher_identity`].
pub(crate) unsafe fn advanced_publisher_keyexpr(
    pub_: *const ze_loaned_advanced_publisher_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    if pub_.is_null() {
        return core::ptr::null();
    }
    // SAFETY: the caller's: a publisher's block, its loan written with it, or a null one. The loan
    // lies in the memory of the session, which the block's weak hold keeps.
    unsafe { core::ptr::addr_of!((*pub_.cast::<AdvPubBlock>()).key).read() }
}

/// The `eid` of a loaned advanced subscriber and the engine whose session's zid it is said of, for
/// [`crate::session::ze_advanced_subscriber_id`] (R311y559).
///
/// # Safety
/// `sub` must be null or a live loaned advanced subscriber.
pub(crate) unsafe fn advanced_subscriber_identity(
    sub: *const ze_loaned_advanced_subscriber_t,
) -> Option<(EngineHold, wz_session_core::wire_id::EntityId)> {
    // SAFETY: the caller's.
    let Reached::Live(state, engine) = (unsafe { reach_block::<AdvSubState>(sub.cast()) }) else {
        return None;
    };
    // SAFETY: the engine held keeps the state's place standing for the call.
    let eid = unsafe { &*state }.subscriber().id().eid();
    Some((engine, eid))
}

/// The cached keyexpr borrow behind a loaned advanced subscriber; null once its session closed, as
/// a subscriber's.
///
/// # Safety
/// As [`advanced_subscriber_identity`].
pub(crate) unsafe fn advanced_subscriber_keyexpr(
    sub: *const ze_loaned_advanced_subscriber_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    // SAFETY: the caller's.
    match unsafe { reach_block::<AdvSubState>(sub.cast()) } {
        // SAFETY: the engine held keeps the state's place standing for the call; the borrow lies
        // in the place, which stands while the subscriber does.
        Reached::Live(state, engine) if !engine.has_ended() => unsafe {
            core::ptr::addr_of!((*state).loaned_keyexpr)
        },
        _ => core::ptr::null(),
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
        match declare_subscriber_state(
            zs,
            keyexpr,
            callback,
            options,
            true,
            #[cfg(feature = "advanced-lent-storage")]
            None,
            #[cfg(feature = "link-history-gate")]
            false,
        ) {
            Ok((state, _)) => {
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

    /// A sample-miss listener that names no subscriber is refused, as zenoh-pico refuses it: a
    /// gravestone, and a null pointer. Turned red by a door that answers either `Z_OK`.
    #[test]
    fn an_undeclaration_of_no_sample_miss_listener_is_refused() {
        // SAFETY: a listener's null value is all zero bits.
        let mut listener: ze_owned_sample_miss_listener_t = unsafe { core::mem::zeroed() };
        // SAFETY: a gravestone and a null pointer, which the door reads nothing through.
        unsafe {
            assert_eq!(
                ze_undeclare_sample_miss_listener(ze_sample_miss_listener_move(&mut listener)),
                Z_EINVAL
            );
            assert_eq!(
                ze_undeclare_sample_miss_listener(core::ptr::null_mut()),
                Z_EINVAL
            );
        }
    }

    /// A heartbeat of no period is refused where miss detection asks one of either mode, and is
    /// nothing where no heartbeat is asked, where detection is off, and for NULL options; with a
    /// period each mode is read as its own. The door refuses it before it reads its session, as
    /// zenoh-pico validates its options first. A mode its enum does not name is refused where
    /// detection is on, which zenoh-pico declares and beats nothing for: cell
    /// `ze_declare_advanced_publisher 0 scene-unnamed-heartbeat-mode`. Turned red by an
    /// `advanced_publisher_options` that reads a zero period or an unnamed mode as no heartbeat, or
    /// a door that reads the session before its options.
    #[test]
    fn a_heartbeat_of_no_period_is_refused_before_the_session_is_read() {
        // SAFETY: a zeroed options struct is a valid writable target for the
        // default fill, which overwrites every field before any read.
        let mut options: ze_advanced_publisher_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        // SAFETY: the options are live and initialised on this frame, or null.
        let heartbeat = |options: *const ze_advanced_publisher_options_t| unsafe {
            advanced_publisher_options(options).map(|asked| asked.heartbeat)
        };
        assert_eq!(heartbeat(core::ptr::null()), Ok(None));
        for (mode, enabled, period_ms, expected) in [
            (
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
                true,
                0,
                Err(Z_EINVAL),
            ),
            (
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC,
                true,
                0,
                Err(Z_EINVAL),
            ),
            (
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
                false,
                0,
                Ok(None),
            ),
            (ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE, true, 0, Ok(None)),
            (ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE, true, 7, Ok(None)),
            (
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
                true,
                7,
                Ok(Some((7, false))),
            ),
            (
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC,
                true,
                7,
                Ok(Some((7, true))),
            ),
            (3, true, 7, Err(Z_EINVAL)),
            (
                ze_advanced_publisher_heartbeat_mode_t::MAX,
                true,
                7,
                Err(Z_EINVAL),
            ),
            (3, false, 7, Ok(None)),
        ] {
            options.sample_miss_detection.is_enabled = enabled;
            options.sample_miss_detection.heartbeat_mode = mode;
            options.sample_miss_detection.heartbeat_period_ms = period_ms;
            assert_eq!(
                heartbeat(&options),
                expected,
                "{mode} {enabled} {period_ms}"
            );
        }
        options.sample_miss_detection.is_enabled = true;
        options.sample_miss_detection.heartbeat_mode =
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC;
        options.sample_miss_detection.heartbeat_period_ms = 0;
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: the publisher's block and the options are live, and no session or key is.
        let mut declared = |options: *const ze_advanced_publisher_options_t| unsafe {
            ze_declare_advanced_publisher(
                core::ptr::null(),
                &mut publisher,
                core::ptr::null(),
                options,
            )
        };
        assert_eq!(declared(&options), Z_EINVAL);
        assert_eq!(declared(core::ptr::null()), Z_ERR_NULL);
    }

    /// A cache of no samples is refused where a cache is asked, and is nothing where none is. The
    /// door refuses it before it reads its session, so nothing was declared, leaves the handle null
    /// whatever it held, and the thread's record tells the code. zenoh-pico refuses it too, once its
    /// publisher was declared and as the generic error: cell
    /// `ze_declare_advanced_publisher 0 scene-cache-of-no-samples`. Turned red by a depth of 0 read
    /// as another depth, or a door that reads the session before its options.
    #[test]
    fn a_cache_of_no_samples_is_refused_before_the_session_is_read() {
        // SAFETY: a zeroed options struct is a valid writable target for the
        // default fill, which overwrites every field before any read.
        let mut options: ze_advanced_publisher_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        for (enabled, max_samples, expected) in [
            (true, 0, Err(Z_EINVAL)),
            (true, 1, Ok(Some(1))),
            (true, 7, Ok(Some(7))),
            (false, 0, Ok(None)),
        ] {
            options.cache.is_enabled = enabled;
            options.cache.max_samples = max_samples;
            // SAFETY: the options are live and initialised on this frame.
            let depth = unsafe { advanced_publisher_options(&options) }
                .map(|asked| asked.cache.map(|cache| cache.max_samples));
            assert_eq!(depth, expected, "{enabled} {max_samples}");
        }
        options.cache.is_enabled = true;
        #[cfg(feature = "call-cause")]
        let failed_before = crate::call_cause::last().serial;
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        publisher.handle = core::ptr::NonNull::dangling().as_ptr();
        // SAFETY: the publisher's block and the options are live, and no session or key is.
        let code = unsafe {
            ze_declare_advanced_publisher(
                core::ptr::null(),
                &mut publisher,
                core::ptr::null(),
                &options,
            )
        };
        assert_eq!(code, Z_EINVAL);
        assert!(
            publisher.handle.is_null(),
            "a refused publisher hands nothing back"
        );
        #[cfg(feature = "call-cause")]
        {
            let told = crate::call_cause::last();
            assert_eq!(told.serial, failed_before.wrapping_add(1));
            assert_eq!(told.result, Z_EINVAL);
        }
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
        let mapped =
            unsafe { advanced_publisher_options(&options) }.expect("no heartbeat is asked");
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

    /// Each entity of an advanced subscriber is declared by the facts of the plain kind it is, as
    /// zenoh-pico builds its advanced subscriber from its plain subscriber, liveliness subscriber
    /// and token. Turned red by a role mapped to another kind's facts in `facts_of`.
    #[test]
    fn each_entity_is_declared_by_its_plain_kinds_facts() {
        for (role, facts) in [
            (EntityRole::Subscriber, crate::pubsub::SUBSCRIBER_FACTS),
            (EntityRole::Heartbeat, crate::pubsub::SUBSCRIBER_FACTS),
            (
                EntityRole::LatePublishers,
                crate::liveliness::LIVELINESS_SUBSCRIBER_FACTS,
            ),
            (EntityRole::Token, crate::liveliness::TOKEN_FACTS),
        ] {
            assert_eq!(
                *facts_of(role),
                facts,
                "{role:?} is declared by another kind's facts"
            );
        }
    }

    /// The losses door refuses a struct short of the base `Z_EINVAL` and one of no subscriber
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

    /// An advanced publisher whose own row of the closed key set names a set takes it, and so
    /// does every part of it on its `@adv` key: its token, its cache's queryable and its
    /// heartbeat's publisher, whatever their own rows name. A publisher whose row names none keeps
    /// none, and so does each part of it, though their rows name a set (the CONTROL). The `@adv`
    /// keys hold the session's zid and each publisher's id, and a session of a stated zid counts
    /// its ids from a place it draws (`entities_from` of the engine). So a first session of the same
    /// zid, over an entropy source of the program's that gives both sessions the same bytes,
    /// declares the same publishers in the same order to learn the keys, for the second's key set.
    /// Turned red by a door that reads no row (`ze_declare_advanced_publisher`), a part declared
    /// on every link (`Block::begin`, `Block::declare_rest`) or a part that reads its own row.
    #[cfg(all(
        feature = "entity-link-table",
        feature = "link-set-reads",
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "entropy-source",
        feature = "time-base"
    ))]
    #[test]
    fn an_advanced_publisher_and_every_part_of_it_take_the_set_of_its_own_row() {
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::ffi::CStr;

        use crate::config::Z_CONFIG_SESSION_ZID_KEY;
        use crate::entity_kind::{
            ZEXT_ENTITY_LIVELINESS_TOKEN, ZEXT_ENTITY_PUBLISHER, ZEXT_ENTITY_QUERYABLE,
        };
        use crate::link_sets::tests::sessions::{key, state, World};
        use crate::link_sets::zext_link_set_t;
        use crate::link_table::tests::sessions::configure_with;
        use crate::session::{engine_held, session_handle, EngineHold};
        use crate::{z_session_loan, zp_config_insert};
        use wz_session_core::link_restriction::LinkRestriction;

        static SETS: [zext_link_set_t; 1] = [zext_link_set_t { slots: 1 << 1 }];
        const ZID: &CStr = c"2d000000-0000-0000-0000-000000000000";
        const ON_A_SET: &str = "demo/adv/table/p";
        const ON_NONE: &str = "demo/adv/other";
        const SAME_BYTES: u64 = 0x5eed_0ad5;
        let one = LinkRestriction::only([1]).expect("one slot");
        // SAFETY: the config of a world's next open, loaned mutably.
        let with_zid = |config: *mut crate::z_loaned_config_t| unsafe {
            assert_eq!(
                zp_config_insert(config, Z_CONFIG_SESSION_ZID_KEY, ZID.as_ptr()),
                Z_OK
            );
        };
        // SAFETY: every pointer is to a live value of this frame, the sets outliving the sessions;
        // each owned block starts null and is let go of once below.
        unsafe {
            let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options.cache.is_enabled = true;
            options.cache.max_samples = 2;
            options.publisher_detection = true;
            options.sample_miss_detection.is_enabled = true;
            options.sample_miss_detection.heartbeat_mode =
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
            options.sample_miss_detection.heartbeat_period_ms = 60_000;
            // Declare each publisher and let it go, in turn, answering what `each` reads of it.
            let declare_each =
                |session: &crate::z_owned_session_t,
                 each: &mut dyn FnMut(&str, *mut AdvPubState, &EngineHold)| {
                    let zs = z_session_loan(session);
                    let engine =
                        engine_held(session_handle(zs).expect("an open session has its handle"))
                            .clone();
                    for text in [ON_A_SET, ON_NONE] {
                        let on = key(text);
                        let mut publisher = ze_owned_advanced_publisher_t::null_value();
                        assert_eq!(
                            ze_declare_advanced_publisher(zs, &mut publisher, &on, &options),
                            Z_OK,
                            "the publisher on {text}"
                        );
                        each(text, publisher.handle.cast::<AdvPubState>(), &engine);
                        assert_eq!(
                            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(
                                &mut publisher
                            )),
                            Z_OK
                        );
                    }
                    drop(engine);
                };

            let world = World::new();
            world.on_program_entropy(SAME_BYTES);
            world.configure_next_open(move |config| {
                state(config, c"on");
                with_zid(config);
            });
            let session = world.listening();
            let mut adv_keys: Vec<String> = Vec::new();
            declare_each(&session, &mut |text, state, engine| {
                let eid = (*state).publisher.entity_id(engine);
                adv_keys.push(crate::advanced_block::sequenced_adv_key(engine, text, eid));
            });
            world.end([session]);

            let mut entities = Vec::from([
                (ZEXT_ENTITY_PUBLISHER, 1, ON_A_SET),
                (ZEXT_ENTITY_PUBLISHER, 0, ON_NONE),
            ]);
            for (adv_key, named) in adv_keys.iter().zip([0, 1]) {
                for kind in [
                    ZEXT_ENTITY_PUBLISHER,
                    ZEXT_ENTITY_QUERYABLE,
                    ZEXT_ENTITY_LIVELINESS_TOKEN,
                ] {
                    entities.push((kind, named, adv_key.as_str()));
                }
            }
            let world = World::new();
            world.on_program_entropy(SAME_BYTES);
            configure_with(&world, c"on", &entities, &SETS, with_zid);
            let session = world.listening();
            declare_each(&session, &mut |text, state, engine| {
                let expected = if text == ON_A_SET {
                    one
                } else {
                    LinkRestriction::Any
                };
                assert_eq!(
                    (*state).publisher.filter_on(engine).link_set(),
                    Some(expected),
                    "the publisher on {text}"
                );
                assert_eq!(
                    crate::advanced_block::part_sets(&(*state).block, state, engine),
                    [Some(expected); 3],
                    "every part of the publisher on {text}"
                );
            });
            world.end([session]);
        }
    }

    /// Sessions of a closed key set that names a publisher or a subscriber by its own key alone. What
    /// the library declares beside it is on a key that holds the session's zid and an id the program
    /// cannot tell before the entity stands, so the entity's own row is to admit it.
    #[cfg(all(
        feature = "entity-link-table",
        feature = "link-set-reads",
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod closed_set {
        use core::ffi::CStr;
        use core::sync::atomic::{AtomicUsize, Ordering};

        use super::*;
        use crate::config::Z_CONFIG_SESSION_ZID_KEY;
        use crate::entity_kind::{
            ZEXT_ENTITY_LIVELINESS_TOKEN, ZEXT_ENTITY_PUBLISHER, ZEXT_ENTITY_QUERYABLE,
            ZEXT_ENTITY_SUBSCRIBER,
        };
        use crate::link_sets::tests::sessions::{count_sample, key, state, World};
        use crate::link_sets::zext_link_set_t;
        use crate::link_table::tests::sessions::{configure_with, Entity};
        use crate::result::ZEXT_ERR_KEY_OUTSIDE_SET;
        use crate::session::{engine_held, session_handle};
        use crate::{
            z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_owned_session_t,
            z_owned_subscriber_t, z_session_loan, z_subscriber_drop, z_subscriber_move,
            zp_config_insert,
        };
        use wz_session_core::link_restriction::LinkRestriction;

        /// The set of the row that names one: the links of slot 1.
        static SETS: [zext_link_set_t; 1] = [zext_link_set_t { slots: 1 << 1 }];
        const ZID: &CStr = c"2e000000-0000-0000-0000-000000000000";
        const HELD: &str = "demo/closed/held";
        const OUTSIDE: &str = "demo/closed/outside";
        /// The own key of the publisher on [`HELD`] in another life of its session of [`ZID`]: the
        /// id in it is of that life.
        const EARLIER: &str = "demo/closed/held/@adv/pub/0000000000000000000000000000002e/7/_";

        /// Have the next session `world` opens be over a closed key set of `entities`, or an open one
        /// where there are none, and of the zid `zid`, or one it draws.
        fn state_next(world: &World, entities: &[Entity<'_>], zid: Option<&'static CStr>) {
            // SAFETY: the sets are static, and the config is the world's next open's, loaned.
            let with_zid = move |config: *mut crate::z_loaned_config_t| unsafe {
                if let Some(zid) = zid {
                    assert_eq!(
                        zp_config_insert(config, Z_CONFIG_SESSION_ZID_KEY, zid.as_ptr()),
                        Z_OK
                    );
                }
            };
            if entities.is_empty() {
                world.configure_next_open(move |config| {
                    // SAFETY: as above.
                    unsafe { state(config, c"on") };
                    with_zid(config);
                });
                return;
            }
            // SAFETY: as above.
            unsafe { configure_with(world, c"on", entities, &SETS, with_zid) };
        }

        /// The options of a publisher that declares every part it may: its cache's queryable, its
        /// token and its heartbeat's publisher, whose keys hold its id as its samples are numbered.
        fn with_every_part() -> ze_advanced_publisher_options_t {
            let mut options = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC);
            options.cache.is_enabled = true;
            options.cache.max_samples = 2;
            options.publisher_detection = true;
            options.sample_miss_detection.heartbeat_period_ms = 100;
            options
        }

        /// An advanced publisher whose key the set names is declared with every part, each on the
        /// links the publisher's own row names; one on a key the set does not name is refused by the
        /// set's code (the CONTROL). Turned red by a part put to the key set on its own key, and by a
        /// door that asks the set nothing of an advanced publisher.
        #[test]
        fn a_set_that_names_an_advanced_publisher_admits_every_part_of_it() {
            let world = World::new();
            state_next(&world, &[(ZEXT_ENTITY_PUBLISHER, 1, HELD)], Some(ZID));
            let session = world.listening();
            let options = with_every_part();
            let declared = |on: &'static str| {
                let mut publisher = ze_owned_advanced_publisher_t::null_value();
                // SAFETY: every pointer is to a live value for the call.
                let code = unsafe {
                    let zs = z_session_loan(&*session);
                    ze_declare_advanced_publisher(zs, &mut publisher, &key(on), &options)
                };
                (code, publisher)
            };
            assert_eq!(declared(OUTSIDE).0, ZEXT_ERR_KEY_OUTSIDE_SET, "CONTROL");
            let (code, mut publisher) = declared(HELD);
            assert_eq!(code, Z_OK, "a part of the publisher is refused");
            // SAFETY: a live publisher of a live session, retracted once.
            unsafe {
                let handle = session_handle(z_session_loan(&*session)).expect("an open session");
                let engine = engine_held(handle).clone();
                let made = publisher.handle.cast::<AdvPubState>();
                let one = LinkRestriction::only([1]).expect("one slot");
                assert_eq!(
                    crate::advanced_block::part_sets(&(*made).block, made, &engine),
                    [Some(one); 3],
                    "every part stands on the publisher's own set"
                );
                assert_eq!(
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
                    Z_OK
                );
            }
            world.end([session]);
        }

        /// An advanced subscriber whose key the set names is declared with its heartbeat's
        /// subscription and its token; one on a key the set does not name is refused by the set's
        /// code (the CONTROL). Turned red by a part put to the key set on its own key.
        #[test]
        fn a_set_that_names_an_advanced_subscriber_admits_every_part_of_it() {
            let world = World::new();
            state_next(&world, &[(ZEXT_ENTITY_SUBSCRIBER, 0, HELD)], Some(ZID));
            let session = world.listening();
            let dropped = AtomicUsize::new(0);
            let declared = |on: &'static str, detected: bool, heartbeat: bool| {
                let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
                let mut callback = counted_sample_closure(&dropped);
                // SAFETY: the options are plain data, filled by their default; every other pointer is
                // to a live value for the call, which takes the closure.
                let code = unsafe {
                    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
                    ze_advanced_subscriber_options_default(&mut options);
                    options.subscriber_detection = detected;
                    options.recovery.is_enabled = heartbeat;
                    options.recovery.last_sample_miss_detection.is_enabled = heartbeat;
                    let zs = z_session_loan(&*session);
                    ze_declare_advanced_subscriber(
                        zs,
                        &mut subscriber,
                        &key(on),
                        &mut callback,
                        &mut options,
                    )
                };
                (code, subscriber)
            };
            let refused = declared(OUTSIDE, false, false).0;
            assert_eq!(refused, ZEXT_ERR_KEY_OUTSIDE_SET, "CONTROL");
            for (detected, heartbeat) in
                [(false, false), (true, false), (false, true), (true, true)]
            {
                let (code, mut subscriber) = declared(HELD, detected, heartbeat);
                assert_eq!(code, Z_OK, "a token: {detected}, a heartbeat: {heartbeat}");
                // SAFETY: a live subscriber, retracted once.
                let ended = unsafe {
                    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
                };
                assert_eq!(ended, Z_OK);
            }
            world.end([session]);
            assert_eq!(
                dropped.load(Ordering::SeqCst),
                5,
                "each closure let go of once"
            );
        }

        /// A subscriber on `on` that counts in `count` what it hears.
        fn counting(
            session: &z_owned_session_t,
            on: &'static str,
            count: &AtomicUsize,
        ) -> z_owned_subscriber_t {
            // SAFETY: every pointer is to a live value for the call, and the count outlives the
            // subscriber, which the caller drops first.
            unsafe {
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                let context = core::ptr::from_ref(count).cast_mut().cast();
                assert_eq!(
                    z_closure_sample(&mut closure, Some(count_sample), None, context),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(session),
                        &mut subscriber,
                        &key(on),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK,
                    "the subscriber on {on}"
                );
                subscriber
            }
        }

        /// The key the heartbeats of every publisher on [`HELD`] are heard on.
        fn heartbeats() -> &'static str {
            wz_ext_pubsub::advanced_ke::publisher_detection_ke(HELD).leak()
        }

        /// The rows of a receiver that hears a publisher on [`HELD`] and its heartbeats, and names no
        /// publisher's own key.
        fn hearing() -> [Entity<'static>; 2] {
            [
                (ZEXT_ENTITY_SUBSCRIBER, 0, HELD),
                (ZEXT_ENTITY_SUBSCRIBER, 0, heartbeats()),
            ]
        }

        /// What the subscribers [`hearing`] names count.
        #[derive(Default)]
        struct Counts {
            samples: AtomicUsize,
            heartbeats: AtomicUsize,
        }

        impl Counts {
            fn subscribers(&self, session: &z_owned_session_t) -> [z_owned_subscriber_t; 2] {
                [
                    counting(session, HELD, &self.samples),
                    counting(session, heartbeats(), &self.heartbeats),
                ]
            }
        }

        /// An advanced publisher on [`HELD`] of `session`, declared with every part.
        fn publishing(session: &z_owned_session_t, what: &str) -> ze_owned_advanced_publisher_t {
            let mut publisher = ze_owned_advanced_publisher_t::null_value();
            // SAFETY: every pointer is to a live value for the call.
            let code = unsafe {
                let zs = z_session_loan(session);
                ze_declare_advanced_publisher(zs, &mut publisher, &key(HELD), &with_every_part())
            };
            assert_eq!(code, Z_OK, "the publisher, {what}");
            publisher
        }

        /// One sample of `publisher` and then its heartbeats reach the subscribers `counts` counts:
        /// the one on the samples' key hears its sample and no heartbeat. Then each entity goes.
        fn heard(
            world: &World,
            mut publisher: ze_owned_advanced_publisher_t,
            subscribers: [z_owned_subscriber_t; 2],
            counts: &Counts,
            what: &str,
        ) {
            world.turns_to_rest();
            assert_eq!(put_through_door(&publisher), Z_OK);
            let samples = || counts.samples.load(Ordering::SeqCst);
            world.turns_until("the sample", || samples() == 1);
            let beats = || counts.heartbeats.load(Ordering::SeqCst);
            assert!(world.turn_until(|| beats() >= 2), "the heartbeats, {what}");
            assert_eq!(samples(), 1, "a heartbeat is no sample of the key, {what}");
            // SAFETY: each is live and let go of once.
            unsafe {
                assert_eq!(
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
                    Z_OK
                );
                for mut subscriber in subscribers {
                    z_subscriber_drop(z_subscriber_move(&mut subscriber));
                }
            }
        }

        /// The heartbeats of a publisher of a session over a closed set of `puts`, an open one for
        /// none, reach the subscriber of a session over one of `hears`.
        fn heartbeats_reach(puts: &[Entity<'_>], hears: &[Entity<'_>]) {
            let what = std::format!("from {puts:?} to {hears:?}");
            let world = World::new();
            state_next(&world, hears, None);
            let receiver = world.listening();
            let counts = Counts::default();
            let subscribers = counts.subscribers(&receiver);
            state_next(&world, puts, Some(ZID));
            let sender = world.dialling();
            heard(
                &world,
                publishing(&sender, &what),
                subscribers,
                &counts,
                &what,
            );
            world.end([sender, receiver]);
        }

        /// The heartbeats of a publisher reach a receiver whose closed set does not name the
        /// publisher's own key. The CONTROL is the same receiver over an open set. Turned red by a
        /// receiver that admits a heartbeat by its whole text alone, or that hands it to the
        /// subscribers of the samples' key.
        #[test]
        fn heartbeats_reach_a_closed_receiver_that_names_the_samples_key() {
            heartbeats_reach(&[], &[]);
            heartbeats_reach(&[], &hearing());
        }

        /// As above with the publisher's session over a closed set too: one that names the publisher
        /// alone, and one that names the own key an earlier life of the publisher declared its cache's
        /// queryable and its token on, which means the same.
        #[test]
        fn heartbeats_reach_a_receiver_from_a_publisher_of_a_closed_set() {
            let alone = [(ZEXT_ENTITY_PUBLISHER, 0, HELD)];
            let earlier = [
                (ZEXT_ENTITY_PUBLISHER, 0, HELD),
                (ZEXT_ENTITY_QUERYABLE, 0, EARLIER),
                (ZEXT_ENTITY_LIVELINESS_TOKEN, 0, EARLIER),
            ];
            for puts in [&alone[..], &earlier[..]] {
                heartbeats_reach(puts, &[]);
                heartbeats_reach(puts, &hearing());
            }
        }

        /// The tokens of an advanced publisher and of an advanced subscriber of a session over a closed
        /// set reach the liveliness subscriber of one over a closed set, each set naming the
        /// entities' own key alone. The CONTROL is the pair over open sets. Turned red by a peer that
        /// takes only the declarations its set names by their whole text.
        #[test]
        fn the_tokens_of_advanced_entities_reach_a_peer_of_a_closed_set() {
            let names = [
                (ZEXT_ENTITY_PUBLISHER, 0, HELD),
                (ZEXT_ENTITY_SUBSCRIBER, 0, HELD),
            ];
            for (set, sort) in [(&[][..], "open"), (&names[..], "closed")] {
                let world = World::new();
                state_next(&world, set, None);
                let watcher = world.listening();
                let (tokens, dropped) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let mut watching: z_owned_subscriber_t;
                // SAFETY: every pointer is to a live value for the call, and the count outlives the
                // subscriber, which is dropped below.
                unsafe {
                    watching = core::mem::zeroed();
                    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                    let context = core::ptr::from_ref(&tokens).cast_mut().cast();
                    assert_eq!(
                        z_closure_sample(&mut closure, Some(count_sample), None, context),
                        Z_OK
                    );
                    assert_eq!(
                        crate::liveliness::z_liveliness_declare_subscriber(
                            z_session_loan(&*watcher),
                            &mut watching,
                            &key("demo/closed/held/@adv/**"),
                            z_closure_sample_move(&mut closure),
                            core::ptr::null_mut(),
                        ),
                        Z_OK
                    );
                }
                state_next(&world, set, Some(ZID));
                let session = world.dialling();
                let mut publisher = publishing(&session, sort);
                world.turns_until("the publisher's token", || {
                    tokens.load(Ordering::SeqCst) == 1
                });
                let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
                let mut callback = counted_sample_closure(&dropped);
                // SAFETY: the options are plain data, filled by their default; every other pointer is
                // to a live value for the call, which takes the closure.
                let declared = unsafe {
                    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
                    ze_advanced_subscriber_options_default(&mut options);
                    options.subscriber_detection = true;
                    ze_declare_advanced_subscriber(
                        z_session_loan(&*session),
                        &mut subscriber,
                        &key(HELD),
                        &mut callback,
                        &mut options,
                    )
                };
                assert_eq!(declared, Z_OK, "the subscriber over an {sort} set");
                world.turns_until("the subscriber's token", || {
                    tokens.load(Ordering::SeqCst) == 2
                });
                // SAFETY: each is live and let go of once.
                unsafe {
                    assert_eq!(
                        ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(
                            &mut subscriber
                        )),
                        Z_OK
                    );
                    assert_eq!(
                        ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
                        Z_OK
                    );
                    z_subscriber_drop(z_subscriber_move(&mut watching));
                }
                world.end([session, watcher]);
            }
        }

        /// A receiver whose closed set also names the very key the publisher's heartbeats come on
        /// hears what one whose set does not name it hears. Turned red by a heartbeat delivered
        /// otherwise where its whole text is of the set.
        #[test]
        fn a_set_that_names_a_publishers_own_key_too_means_the_same() {
            for named in [false, true] {
                let what = std::format!("the publisher's own key named: {named}");
                let world = World::new();
                state_next(&world, &[], Some(ZID));
                let sender = world.listening();
                let publisher = publishing(&sender, &what);
                // SAFETY: the publisher and its session are live.
                let own = unsafe {
                    let handle = session_handle(z_session_loan(&*sender)).expect("an open session");
                    let engine = engine_held(handle);
                    let eid = (*publisher.handle.cast::<AdvPubState>())
                        .publisher
                        .entity_id(engine);
                    crate::advanced_block::sequenced_adv_key(engine, HELD, eid)
                };
                let mut hears = alloc::vec::Vec::from(hearing());
                if named {
                    hears.push((ZEXT_ENTITY_SUBSCRIBER, 0, own.as_str()));
                }
                state_next(&world, &hears, None);
                let receiver = world.dialling();
                let counts = Counts::default();
                let subscribers = counts.subscribers(&receiver);
                heard(&world, publisher, subscribers, &counts, &what);
                world.end([receiver, sender]);
            }
        }
    }

    /// An advanced publisher lies in a place of its session's from its declaration to its
    /// undeclare, and a session with every place held refuses one with nothing declared and no
    /// handle written. Turned red by a publisher that takes memory of its own instead of a place,
    /// or keeps its place past its undeclare.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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

    /// A session of a host's library holds more advanced publishers and subscribers at once than a
    /// microcontroller's image keeps, a cache and a miss detection of its own to each publisher and a
    /// hold-back to each subscriber: every one is declared, takes a put and is undeclared, its closure
    /// let go of once. Turned red by a host's count of either under the pairs held here.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_session_holds_many_advanced_publishers_and_subscribers() {
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        use wz_session_core::caps;

        /// Pairs of a publisher and a subscriber, each pair on a key of its own: a host's, or as many
        /// as a build whose caches are a microcontroller's admits.
        const PAIRS: usize = if caps::ADVANCED_CACHE_BYTES >= 1 << 20 {
            32
        } else {
            caps::MAX_ADVANCED_SUBSCRIBERS
        };
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: an options struct is plain data, filled with pico's defaults here.
        let mut asked: ze_advanced_subscriber_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `asked` is live.
        unsafe { ze_advanced_subscriber_options_default(&mut asked) };
        asked.recovery.is_enabled = true;
        let mut options = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE);
        options.cache.is_enabled = true;
        let dropped: [AtomicUsize; PAIRS] = core::array::from_fn(|_| AtomicUsize::new(0));
        let held: Vec<_> = dropped
            .iter()
            .enumerate()
            .map(|(pair, dropped)| {
                let key = std::ffi::CString::new(format!("demo/adv/many/{pair}")).expect("no NUL");
                // SAFETY: a view is plain data, and the text outlives the declarations.
                let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
                // SAFETY: as above.
                let viewed =
                    unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut view, key.as_ptr()) };
                assert_eq!(viewed, Z_OK);
                let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
                let mut callback = counted_sample_closure(dropped);
                // SAFETY: every pointer is live for the declaration, which copies the key and takes
                // the closure.
                let code = unsafe {
                    ze_declare_advanced_subscriber(
                        loaned,
                        &mut subscriber,
                        crate::keyexpr::z_view_keyexpr_loan(&view),
                        &mut callback,
                        &mut asked,
                    )
                };
                assert_eq!(code, Z_OK, "subscriber {pair}");
                let publisher = declared_advanced_publisher(loaned, &key, &options);
                (publisher, subscriber)
            })
            .collect();
        for (publisher, _) in &held {
            assert_eq!(put_through_door(publisher), Z_OK);
        }
        for (mut publisher, mut subscriber) in held {
            // SAFETY: both are live and owned here, and given up by these calls.
            unsafe {
                assert_eq!(
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
                    Z_OK
                );
                assert_eq!(
                    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
                    Z_OK
                );
            }
        }
        assert!(dropped
            .iter()
            .all(|dropped| dropped.load(Ordering::SeqCst) == 1));
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The `@adv` key a publisher's metadata ends is declared as it is made of keys already judged,
    /// as zenoh-pico declares it, one a zenoh-pico peer's canonizer stops on included. Turned red
    /// by a judgement of the `@adv` key where it is declared (`advanced_block.rs`,
    /// `Block::begin`).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_adv_key_is_declared_as_it_is_made() {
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
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut meta, c"**/c/*".as_ptr()),
                Z_OK
            );
            let mut options = core::mem::MaybeUninit::<ze_advanced_publisher_options_t>::uninit();
            ze_advanced_publisher_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.publisher_detection = true;
            options.publisher_detection_metadata = crate::keyexpr::z_view_keyexpr_loan(&meta);
            let mut publisher = ze_owned_advanced_publisher_t::null_value();
            let code = ze_declare_advanced_publisher(
                loaned,
                &mut publisher,
                crate::keyexpr::z_view_keyexpr_loan(&key),
                &options,
            );
            assert_eq!(code, Z_OK);
            let code = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
            assert_eq!(code, Z_OK);
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A cached advanced publisher's cache is data of its place, which the cache's queryable keeps
    /// while it stands and reads the session's cache memory through: the publisher's engine counts
    /// are the place's lender's and two of the publisher's key (each kept text holds the engine):
    /// the declaration the cache keeps, retracted after the cache's samples as zenoh-pico's is, and
    /// the text the answer names its samples with, in the place's kept part, since a query on its
    /// way reads it after the publisher is retracted. None of them counts the engine, which the
    /// place lies in, and the undeclare gives the place back.
    ///
    /// # Control
    ///
    /// A cache's hold, an answer's text or a lender that counts the engine (`PlacedHold::of` or
    /// `PlacedKey::of` keeping its count) reds the first assertion; a queryable whose keep of the place is never let go of
    /// reds the second.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
            EngineHold::holders(&engine),
            before,
            "the place's lender, the key the cache keeps and the text its answer names reach the \
             engine without a count, as the memory's reach does"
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

    /// A session's advanced publishers keep the samples their caches were declared for, whatever
    /// their size: deep caches of short samples, as many caches as a session holds, and a shallow one
    /// of long samples. Turned red by a memory of the caches that holds fewer
    /// (`ADVANCED_CACHE_BYTES`).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn the_caches_of_a_session_keep_the_samples_they_were_declared_for() {
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        const KEYS: [&core::ffi::CStr; 8] = [
            c"demo/adv/deep/0",
            c"demo/adv/deep/1",
            c"demo/adv/deep/2",
            c"demo/adv/deep/3",
            c"demo/adv/deep/4",
            c"demo/adv/deep/5",
            c"demo/adv/deep/6",
            c"demo/adv/deep/7",
        ];
        // The publishers, the depth of each one's cache and the bytes of each sample.
        const CASES: [(usize, usize, usize); 4] = [
            (2, 100, 2_048),
            (1, 100, 1_000),
            (KEYS.len(), 10, 1_000),
            (1, 10, 100_000),
        ];

        for (count, depth, bytes) in CASES {
            let mut session = listening_on_loopback();
            // SAFETY: the session is live and owned by this frame.
            let loaned = unsafe { z_session_loan(&session) };
            // SAFETY: the options are plain data, filled by their default before they are read.
            let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
            // SAFETY: as above.
            unsafe { ze_advanced_publisher_options_default(&mut options) };
            options.cache.is_enabled = true;
            options.cache.max_samples = depth;
            let publishers: Vec<_> = KEYS[..count]
                .iter()
                .map(|key| declared_advanced_publisher(loaned, key, &options))
                .collect();
            let sample = vec![7; bytes];
            for _ in 0..depth {
                for publisher in &publishers {
                    assert_eq!(put_bytes_through_door(publisher, &sample), Z_OK);
                }
            }
            for mut publisher in publishers {
                // SAFETY: the publisher is live until its undeclare below.
                let kept =
                    unsafe { crate::advanced_block::cached_samples(publisher.handle.cast()) };
                assert_eq!(
                    kept, depth,
                    "{count} publishers of {depth} samples of {bytes} bytes"
                );
                // SAFETY: the publisher is live and owned here, and given up by this call.
                let code = unsafe {
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher))
                };
                assert_eq!(code, Z_OK);
            }
            // SAFETY: the session is live and owned here, and given up by this call.
            unsafe { z_session_drop(z_session_move(&mut session)) };
        }
    }

    /// One publisher keeps more than the caches' own bytes hold while no subscriber holds the places it
    /// borrows, and every subscriber declared once it filled them all is declared at once, for the oldest
    /// samples alone. Turned red by a cache held to `ADVANCED_CACHE_BYTES` while its session's
    /// subscribers' bytes lie idle, or a subscriber refused a place the samples lie in.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn one_publisher_keeps_its_samples_where_no_subscriber_is_until_one_is_declared() {
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };
        use wz_session_core::caps::{
            ADVANCED_CACHE_BYTES, ADVANCED_SUBSCRIBER_PENDING_BYTES, MAX_ADVANCED_SUBSCRIBERS,
        };

        const BYTES: usize = 20_000;
        const SUBSCRIBERS: usize = if MAX_ADVANCED_SUBSCRIBERS < 8 {
            MAX_ADVANCED_SUBSCRIBERS
        } else {
            8
        };
        let own = ADVANCED_CACHE_BYTES / BYTES;
        let most = own + MAX_ADVANCED_SUBSCRIBERS * (ADVANCED_SUBSCRIBER_PENDING_BYTES / BYTES);
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: the options are plain data, filled by their default before they are read.
        let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.cache.is_enabled = true;
        options.cache.max_samples = 2 * most;
        let mut publisher = declared_advanced_publisher(loaned, c"demo/adv/alone", &options);
        let kept = |publisher: &ze_owned_advanced_publisher_t| {
            // SAFETY: the publisher is live until its undeclare below.
            unsafe { crate::advanced_block::cached_samples(publisher.handle.cast()) }
        };
        let sample = vec![7; BYTES];
        for _ in 0..2 * own {
            assert_eq!(put_bytes_through_door(&publisher, &sample), Z_OK);
        }
        assert_eq!(
            kept(&publisher),
            2 * own,
            "twice what the caches' own holds"
        );
        for _ in 0..most {
            assert_eq!(put_bytes_through_door(&publisher, &sample), Z_OK);
        }
        let full = kept(&publisher);
        assert!(
            full > most - most / 32 && full < 2 * own + most,
            "{full} of {most}"
        );

        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/held".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        let drops = std::sync::atomic::AtomicUsize::new(0);
        let mut subscribers: Vec<_> = (0..SUBSCRIBERS)
            .map(|index| {
                let mut callback = counted_sample_closure(&drops);
                let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
                // SAFETY: every pointer is live; null options are pico's defaults.
                let code = unsafe {
                    ze_declare_advanced_subscriber(
                        loaned,
                        &mut subscriber,
                        crate::keyexpr::z_view_keyexpr_loan(&view),
                        &mut callback,
                        core::ptr::null_mut(),
                    )
                };
                assert_eq!(code, Z_OK, "subscriber {index}");
                subscriber
            })
            .collect();
        let left = kept(&publisher);
        let place = ADVANCED_SUBSCRIBER_PENDING_BYTES / BYTES + 2;
        assert!(
            left < full && full - left <= SUBSCRIBERS * place,
            "{full} {left}"
        );
        for subscriber in &mut subscribers {
            // SAFETY: the subscriber is live and owned here, and given up by this call.
            let code = unsafe {
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(subscriber))
            };
            assert_eq!(code, Z_OK);
        }
        for _ in 0..full - left {
            assert_eq!(put_bytes_through_door(&publisher, &sample), Z_OK);
        }
        assert_eq!(kept(&publisher), full, "the places are borrowed again");
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// One publisher keeps samples longer than the bytes one subscriber holds back, and one longer than
    /// the caches' own bytes, where no subscriber is, and every subscriber declared above them is
    /// declared. Turned red by a cache that borrows each place for itself alone.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn one_publisher_keeps_samples_longer_than_a_subscriber_holds_back() {
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };
        use wz_session_core::caps::{
            ADVANCED_CACHE_BYTES, ADVANCED_SUBSCRIBER_PENDING_BYTES, MAX_ADVANCED_SUBSCRIBERS,
        };

        const BYTES: usize = ADVANCED_SUBSCRIBER_PENDING_BYTES / 20 * 21;
        const LONGEST: usize = ADVANCED_CACHE_BYTES + ADVANCED_CACHE_BYTES / 32;
        const SUBSCRIBERS: usize = MAX_ADVANCED_SUBSCRIBERS / 8;
        let most = ADVANCED_CACHE_BYTES / BYTES
            + (MAX_ADVANCED_SUBSCRIBERS - SUBSCRIBERS) * ADVANCED_SUBSCRIBER_PENDING_BYTES / BYTES;
        let few = most / 4;
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: the options are plain data, filled by their default before they are read.
        let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.cache.is_enabled = true;
        options.cache.max_samples = 2 * most;
        let mut publisher = declared_advanced_publisher(loaned, c"demo/adv/long", &options);
        let kept = || {
            // SAFETY: the publisher is live until its undeclare below.
            unsafe { crate::advanced_block::cached_samples(publisher.handle.cast()) }
        };
        // Lent: the process's payloads have no room for a copy so long.
        let put = |bytes: &[u8]| {
            let mut payload = z_moved_bytes_t {
                _this: crate::abi::z_owned_bytes_t::null_value(),
            };
            // SAFETY: the payload is writable, the bytes stand past the put, whose payload is moved once,
            // and null options are pico's defaults.
            unsafe {
                let lent = crate::platform::z_bytes_from_static_buf(
                    &mut payload._this,
                    bytes.as_ptr(),
                    bytes.len(),
                );
                assert_eq!(lent, Z_OK);
                ze_advanced_publisher_put(
                    ze_advanced_publisher_loan(&publisher),
                    &mut payload,
                    core::ptr::null_mut(),
                )
            }
        };
        let sample = vec![7; BYTES];
        let longest = vec![9; LONGEST];
        for _ in 0..few {
            assert_eq!(put(&sample), Z_OK);
        }
        assert_eq!(kept(), few);

        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/held".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        let drops = std::sync::atomic::AtomicUsize::new(0);
        for round in 0..2 {
            let mut subscribers: Vec<_> = (0..SUBSCRIBERS)
                .map(|index| {
                    let mut callback = counted_sample_closure(&drops);
                    let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
                    // SAFETY: every pointer is live; null options are pico's defaults.
                    let code = unsafe {
                        ze_declare_advanced_subscriber(
                            loaned,
                            &mut subscriber,
                            crate::keyexpr::z_view_keyexpr_loan(&view),
                            &mut callback,
                            core::ptr::null_mut(),
                        )
                    };
                    assert_eq!(code, Z_OK, "subscriber {index}");
                    subscriber
                })
                .collect();
            if round == 0 {
                assert_eq!(kept(), few, "the first places are the last ones borrowed");
            }
            for subscriber in &mut subscribers {
                // SAFETY: the subscriber is live and owned here, and given up by this call.
                let code = unsafe {
                    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(subscriber))
                };
                assert_eq!(code, Z_OK);
            }
            for _ in 0..2 * most {
                assert_eq!(put(&sample), Z_OK);
            }
            assert!(kept() >= most - 1, "{} of {most}", kept());
            // One longer than all of the caches' own. The oldest go in their order, which may pass the
            // end of the run and the caches' own before as many lie together.
            let before = kept();
            assert_eq!(put(&longest), Z_OK);
            assert!(
                before - kept() < 3 * (LONGEST / BYTES + 1),
                "{before} {}",
                kept()
            );
        }
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A cached publisher's cache reads a query's `_time` as its session's `advanced-time-grammar`
    /// policy says: as zenoh-pico's cache where it is off, as by default, and with zenoh's whole
    /// grammar where the session states it on; a build without the capability refuses it on.
    /// Turned red by a cache that reads the build's grammar whatever its session says
    /// (`time_grammar` in `ze_declare_advanced_publisher`).
    #[cfg(all(feature = "peer", feature = "config-policy"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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

    /// An advanced publisher holds its session's engine weakly, as zenoh-pico's does: its place, its
    /// publisher, its beacon and its liveliness token reach the engine without a count, which the
    /// engine's last holder makes sound by retiring them first, and only its owned block holds a
    /// weak hold. Turned red by a lender, a beacon or a token that counts the engine
    /// (`crate::session::under` replaced by a clone), or an undeclare that leaves one held.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
            EngineHold::holders(&engine),
            before,
            "neither the place's lender nor the state nor the token counts the engine"
        );
        // SAFETY: the publisher is live and owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        assert_eq!(
            EngineHold::holders(&engine),
            before,
            "the undeclare leaves none held"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Declare an advanced publisher on `key` of the session `loaned` with `options`, answering its
    /// owned handle.
    #[cfg(feature = "peer")]
    pub(super) fn declared_advanced_publisher(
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

    /// One put of a byte through the door of the advanced publisher `publisher`, with its default
    /// options, and what the door answered.
    #[cfg(feature = "peer")]
    fn put_through_door(publisher: &ze_owned_advanced_publisher_t) -> ZResult {
        put_bytes_through_door(publisher, b"x")
    }

    /// [`put_through_door`] of `bytes`.
    #[cfg(feature = "peer")]
    fn put_bytes_through_door(publisher: &ze_owned_advanced_publisher_t, bytes: &[u8]) -> ZResult {
        let mut owned = crate::abi::z_owned_bytes_t::null_value();
        // SAFETY: `owned` is writable and the bytes readable.
        let copied =
            unsafe { crate::bytes::z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len()) };
        assert_eq!(copied, Z_OK);
        let mut payload = z_moved_bytes_t { _this: owned };
        // SAFETY: the loan names the live publisher, the payload is moved once, and null options
        // are pico's defaults.
        unsafe {
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(publisher),
                &mut payload,
                core::ptr::null_mut(),
            )
        }
    }

    /// Options with miss detection on, and a heartbeat of `mode` an hour apart, so no run of its
    /// job falls inside a test.
    #[cfg(feature = "peer")]
    pub(super) fn sequenced_options(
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
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
        let held = unsafe { &*state };
        assert_eq!(held.block.next_number(), Some(0));
        assert!(!held.block.has_job(), "no heartbeat asked, no job");
        for _ in 0..2 {
            assert_eq!(put_through_door(&publisher), Z_OK);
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
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_sporadic_beacon_sends_only_when_the_counter_moved() {
        use crate::session::{
            listening_on_loopback_with, z_session_drop, z_session_loan, z_session_move,
        };

        // The heartbeat's publisher is a second publisher of the session, past the one a session
        // opens with unless its config states more, as zenoh-pico's heartbeat publisher is a
        // second `z_declare_publisher`.
        let mut session = listening_on_loopback_with(|config| {
            // A build that does not read the key gives every session the build's bound.
            if cfg!(feature = "config-limits") {
                // SAFETY: `config` is the live config the open is about to consume.
                let stated = unsafe {
                    crate::config::zp_config_insert(
                        config,
                        crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                        c"MAX_PUBLISHERS=2".as_ptr(),
                    )
                };
                assert_eq!(stated, Z_OK);
            }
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
            let held = unsafe { &*state };
            assert!(held.block.has_job(), "the heartbeat's job stands");
            // SAFETY: as above.
            let beat = || unsafe { crate::advanced_block::beat_at(state) };
            let put = || put_through_door(&publisher);
            assert_eq!(beat(), !sporadic, "nothing published yet");
            assert_eq!(put(), Z_OK);
            assert!(beat(), "a sample was published (sporadic: {sporadic})");
            assert_eq!(beat(), !sporadic, "nothing published since the last beacon");
            assert_eq!(put(), Z_OK);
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
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    unsafe extern "C" fn count_release(_bytes: *mut c_void, context: *mut c_void) {
        // SAFETY: the context is the `AtomicUsize` the test keeps alive past every release.
        let count = unsafe { &*(context as *const std::sync::atomic::AtomicUsize) };
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A storage bundle lending `words` to a history whose full cache handles a new sample by
    /// `overflow`, its release counted in `released`.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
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
            reserved: [0; core::mem::size_of::<usize>() - 1],
        }
    }

    /// The publisher options that lend `storage`.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    fn lending_publisher(
        storage: crate::history_storage::zext_history_storage_t,
    ) -> crate::history_storage::zext_advanced_publisher_options_t {
        crate::history_storage::zext_advanced_publisher_options_t {
            storage,
            ..crate::history_storage::zext_advanced_publisher_options_t::DEFAULT
        }
    }

    /// The subscriber options that lend `storage`.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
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
    /// lent publisher whose cache lies in the session's cache memory, or an undeclare that does not
    /// release the bytes.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
        let put = || put_through_door(&publisher);
        assert_eq!(put(), Z_OK);
        assert_eq!(put(), Z_OK);
        assert_eq!(
            put(),
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "the cache has no room for a third"
        );
        assert_eq!(
            held.block.next_number(),
            Some(2),
            "the refused put took no number"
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
    /// cache or with one of no samples, a null handle, a session with every place held; options the
    /// size rule refuses are not released, as their members are not read, and a storage of null
    /// bytes with a release named lends nothing and is refused unreleased; null options declare as
    /// pico's door does, releasing nothing. Turned red by a refusal path that returns with the
    /// program's bytes still the library's, or a release called for bytes never lent.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
        cached.cache.max_samples = 0;
        assert_eq!(declare(&mut publisher, &cached), Z_EINVAL);
        assert_eq!(
            released.load(Ordering::SeqCst),
            4,
            "a cache of no samples keeps none in them"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A publisher refused as its plain publisher is declared, its cache made over the bytes the
    /// program lent, gives the bytes back once and its place with them: on a closed session, whose
    /// declaration answers so. Turned red by a refusal that leaves the cache made before it, or by
    /// the bytes released twice.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_publisher_a_closed_session_refuses_gives_back_its_lent_bytes_and_its_place() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::history_storage::{zext_declare_advanced_publisher, ZEXT_HISTORY_EVICT_OLDEST};
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_close, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let free = || {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        // SAFETY: the session is live and owned by this frame.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
        let places = free();
        assert!(places > 0, "a closed session keeps its places");

        let released = AtomicUsize::new(0);
        let mut words = vec![u64::MAX; 128];
        let ext = lending_publisher(lent_storage(
            &mut words,
            ZEXT_HISTORY_EVICT_OLDEST,
            &released,
        ));
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/closed".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        let mut cached = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE);
        cached.cache.is_enabled = true;
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live, the session a closed one.
        let code = unsafe {
            zext_declare_advanced_publisher(
                z_session_loan(&session),
                &mut publisher,
                crate::keyexpr::z_view_keyexpr_loan(&view),
                &cached,
                &ext,
            )
        };
        assert_eq!(code, crate::result::Z_ERR_SESSION_CLOSED);
        assert!(
            publisher.handle.is_null(),
            "a refused publisher hands nothing back"
        );
        assert!(
            words.iter().any(|word| *word != u64::MAX),
            "CONTROL: the cache was made in the lent bytes before the refusal"
        );
        assert_eq!(released.load(Ordering::SeqCst), 1, "released once");
        assert_eq!(free(), places, "the refused publisher's place came back");
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A publisher whose cache's queryable is refused, on a session with no queryable left, answers
    /// that queryable's own code and holds nothing: its place, its cache's bytes in the session's
    /// memory and the bytes a program lent come back, and once a queryable is free the same
    /// declaration stands. Turned red by a refusal that leaves the cache no queryable stands for,
    /// or the keep parted for that queryable.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_publisher_whose_cache_queryable_is_refused_gives_everything_back() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::history_storage::{zext_declare_advanced_publisher, ZEXT_HISTORY_EVICT_OLDEST};
        use crate::object_slot::{Kind, Slot};
        use crate::query::PlainQueryable;
        use crate::session::{
            listening_on_loopback, session_handle, z_session_drop, z_session_loan, z_session_move,
            EngineHold,
        };
        use wz_session_core::link_restriction::EntityLinks;

        /// Answers no query.
        unsafe fn answers_nothing(
            _: *mut c_void,
            _: &wz_session_core::query_sink::QueryRef<'_>,
            _: wz_capi_port::QueryRow,
        ) {
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let pico = PicoSession::of(handle);
        let free = || {
            let claimed: alloc::vec::Vec<Slot<u64>> = core::iter::from_fn(|| {
                Slot::<u64>::take_entity(pico.engine(), Kind::AdvancedPublisher)
            })
            .collect();
            claimed.len()
        };
        let memory = EngineHold::as_ref(pico.engine())
            .claim_place((), crate::session_places::PicoPlaces::cache_memory)
            .expect("the session keeps cache memory");
        let (places, bytes) = (free(), memory.get().free());

        // Every queryable the session has for a cache taken.
        let mut fillers = alloc::vec::Vec::new();
        let refusal = loop {
            // SAFETY: the function reads no context and lets nothing go.
            let sink = unsafe {
                crate::callbacks::PicoQueryable::raw(answers_nothing, core::ptr::null_mut(), None)
            };
            match PlainQueryable::declare_cache(pico, "demo/filler", sink, EntityLinks::ANY) {
                Ok(queryable) => fillers.push(queryable),
                Err(code) => break code,
            }
            assert!(fillers.len() < 4096, "a session's queryables are bounded");
        };

        let plain = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE);
        let mut cached = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE);
        cached.cache.is_enabled = true;
        let undeclare = |mut publisher: ze_owned_advanced_publisher_t| {
            // SAFETY: the publisher is live and owned here, and given up by this call.
            let code = unsafe {
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher))
            };
            assert_eq!(code, Z_OK);
        };
        // CONTROL: only the cache's queryable has no room.
        undeclare(declared_advanced_publisher(
            loaned,
            c"demo/adv/no_queryable",
            &plain,
        ));

        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/no_queryable".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live.
        let code = unsafe {
            ze_declare_advanced_publisher(
                loaned,
                &mut publisher,
                crate::keyexpr::z_view_keyexpr_loan(&view),
                &cached,
            )
        };
        assert_eq!(code, refusal, "the queryable's own code");
        assert!(publisher.handle.is_null(), "nothing is handed back");
        assert_eq!(memory.get().free(), bytes, "the cache's bytes came back");
        assert_eq!(free(), places, "the place came back");

        let released = AtomicUsize::new(0);
        let mut words = vec![u64::MAX; 128];
        let ext = lending_publisher(lent_storage(
            &mut words,
            ZEXT_HISTORY_EVICT_OLDEST,
            &released,
        ));
        // SAFETY: every pointer is live.
        let code = unsafe {
            zext_declare_advanced_publisher(
                loaned,
                &mut publisher,
                crate::keyexpr::z_view_keyexpr_loan(&view),
                &cached,
                &ext,
            )
        };
        assert_eq!(code, refusal, "over lent bytes as well");
        assert!(publisher.handle.is_null(), "nothing is handed back");
        assert_eq!(released.load(Ordering::SeqCst), 1, "released once");
        assert_eq!(free(), places, "the place came back");

        fillers
            .pop()
            .expect("a session has a queryable for a cache")
            .retract(pico.engine());
        undeclare(declared_advanced_publisher(
            loaned,
            c"demo/adv/no_queryable",
            &cached,
        ));
        for filler in fillers {
            filler.retract(pico.engine());
        }
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The history clock set on a session stamps its advanced publishers' samples: a fresh
    /// session's first sample takes the clock's time, ordered by the session's times, and the
    /// door gives the stamps back to the node clock when unset. Turned red by a door that sets
    /// the clock on another holder of the session's time than its publishers read.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
        let code = unsafe {
            zext_session_set_history_clock(loaned, Some(at_ten), None, core::ptr::null_mut())
        };
        assert_eq!(code, Z_OK);
        let put = || put_through_door(&publisher);
        assert_eq!(put(), Z_OK);
        assert_eq!(
            handle.ext.time.give(0),
            Some((10u64 << 32) + 1),
            "the sample took the clock's time"
        );
        // SAFETY: as above.
        let code =
            unsafe { zext_session_set_history_clock(loaned, None, None, core::ptr::null_mut()) };
        assert_eq!(code, Z_OK);
        assert_eq!(put(), Z_OK);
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

    /// A close of a session closed already, all of its door past its engine's close, waits for no
    /// thread that holds the session's lock, which a program's thread may be stopped in; the history
    /// clock went with the first close. Turned red by a door that reaches what it lets go of through
    /// the session's places.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_close_lets_go_of_the_history_clock_beside_a_holder_of_the_session() {
        use crate::history_storage::zext_session_set_history_clock;
        use crate::session::{
            engine_ref, listening_on_loopback, session_handle, z_close, z_loaned_session_t,
            z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn at_ten(secs: *mut u64, nanos: *mut u32, _: *mut c_void) -> i8 {
            // SAFETY: the library hands writable places.
            unsafe {
                *secs = 10;
                *nanos = 0;
            }
            Z_OK
        }
        let drops = AtomicUsize::new(0);
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame, and the count outlives it.
        unsafe {
            let code = zext_session_set_history_clock(
                z_session_loan(&session),
                Some(at_ten),
                Some(count_sample_drop),
                core::ptr::from_ref(&drops).cast_mut().cast(),
            );
            assert_eq!(code, Z_OK);
            let loaned = z_session_loan_mut(&mut session);
            assert_eq!(z_close(loaned, core::ptr::null()), Z_OK);
            assert_eq!(drops.load(Ordering::SeqCst), 1, "let go of by the close");
            let handle = session_handle(loaned).expect("closed, and not dropped");
            // A take of the lock this thread has never ends, or fails where the build marks its holder.
            let code = engine_ref(handle)
                .with_places(loaned, |_, loaned: *mut z_loaned_session_t| {
                    z_close(loaned, core::ptr::null())
                });
            assert_eq!(code, Some(Z_OK));
            z_session_drop(z_session_move(&mut session));
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    /// Counts the drops of the sample closure whose context is an `AtomicUsize`.
    #[cfg(feature = "peer")]
    unsafe extern "C" fn count_sample_drop(context: *mut c_void) {
        // SAFETY: the context is the `AtomicUsize` the test keeps alive past every drop.
        let count = unsafe { &*(context as *const std::sync::atomic::AtomicUsize) };
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A moved sample closure that calls nothing and counts its drop in `dropped`.
    #[cfg(feature = "peer")]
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
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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

    /// An advanced subscriber takes no byte of the memory its session's caches keep their samples in,
    /// which is as long as the session was planned for its caches alone, while it is declared and after.
    /// Turned red by a declaration that holds samples back in the caches' memory.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_advanced_subscriber_takes_no_byte_of_its_sessions_caches_memory() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_close, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move,
        };
        use std::sync::atomic::AtomicUsize;
        use wz_session_core::cache_arena::{table_bytes, CacheTable};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many bytes of the session's cache memory are free.
        let free = |engine: &EngineHold| {
            let memory = EngineHold::as_ref(engine)
                .claim_place((), crate::session_places::PicoPlaces::cache_memory);
            memory.expect("the session keeps one").get().free()
        };

        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/held".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let before = free(&engine);
        let planned = table_bytes(wz_session_core::caps::ADVANCED_CACHE_BYTES);
        let lent = crate::object_slot::SUBSCRIBER_PLACE.layout().size()
            * wz_session_core::caps::MAX_ADVANCED_SUBSCRIBERS;
        let control = CacheTable::control_bytes(planned + lent);
        assert_eq!(before, planned - control);
        let drops = AtomicUsize::new(0);
        for _ in 0..2 {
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
            assert_eq!(free(&engine), before, "the caches' alone");
            // SAFETY: the subscriber is live and owned here, and given up by this call.
            let code = unsafe {
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
            };
            assert_eq!(code, Z_OK);
            assert_eq!(free(&engine), before);
        }
        drop(engine);

        // SAFETY: the session is live and owned here.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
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
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
            // A build that does not read the key gives every session the build's bound.
            if cfg!(feature = "config-limits") {
                // SAFETY: `config` is the live config the open is about to consume.
                let stated = unsafe {
                    crate::config::zp_config_insert(
                        config,
                        crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                        c"MAX_SUBSCRIPTIONS=2,MAX_DECLARED_KEYEXPRS=4".as_ptr(),
                    )
                };
                assert_eq!(stated, Z_OK);
            }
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

    /// An advanced subscriber reaches its session's engine without a count, as zenoh-pico's holds
    /// it weakly: its place's lender, which its listener rows are reached through after its owner
    /// let go, and its subscriber, which retracts its entities, reach it through the place the
    /// engine's last holder retires first, and its undeclare leaves none held.
    ///
    /// # Control
    ///
    /// A lender or a subscriber that counts the engine (`crate::session::under` replaced by a
    /// clone) reds the first assertion.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
            EngineHold::holders(&engine),
            before,
            "neither the place's lender nor the subscriber's rows count the engine"
        );
        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(code, Z_OK);
        assert_eq!(EngineHold::holders(&engine), before, "and none after");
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
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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

    /// An advanced publisher kept past its session keeps none of its engine, as zenoh-pico's holds
    /// its session weakly: the session's drop drops the engine, whose last holder retires the
    /// publisher's place first, its cache's key and its beacon with it, and then every door
    /// answers what pico's does with no session: a put and a delete `Z_ERR_SESSION_CLOSED`, a
    /// matching status `Z_ERR_SESSION_CLOSED`, a matching listener `Z_ERR_GENERIC`, its key and
    /// the empty id, and the undeclaration `Z_OK`, leaving the block null.
    ///
    /// # Control
    ///
    /// A place's lender, a cache key or a beacon that counts the engine keeps it standing past the
    /// session's drop, and reds the first assertion; a block that reaches its state with no hold of
    /// its session reads a place the last holder retired.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_advanced_publisher_kept_past_its_session_answers_what_pico_does() {
        use crate::matching::{
            z_closure_matching_status, z_closure_matching_status_move, z_matching_status_t,
            z_owned_closure_matching_status_t,
        };
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_close, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move, ze_advanced_publisher_id,
            ze_advanced_publisher_keyexpr, EngineHold,
        };

        unsafe extern "C" fn ignore(_status: *const z_matching_status_t, _context: *mut c_void) {}

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = EngineHold::weak(engine_held(handle));
        let mut options = sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC);
        options.cache.is_enabled = true;
        options.publisher_detection = true;
        let mut publisher = declared_advanced_publisher(loaned, c"demo/adv/past", &options);
        // SAFETY: every pointer is live or null as each door takes it; the publisher is let go of
        // once, through its moved owned value.
        unsafe {
            let loaned_pub = ze_advanced_publisher_loan(&publisher);
            assert!(
                !ze_advanced_publisher_keyexpr(loaned_pub).is_null(),
                "CONTROL: the publisher lends its key while its session stands"
            );
            let id = ze_advanced_publisher_id(loaned_pub);
            assert_eq!(
                id.zid.id,
                crate::zid::z_info_zid(loaned).id,
                "the session's zid"
            );
            assert_ne!(id.eid, 0, "the publisher's own eid");
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK
            );
            assert_eq!(
                crate::keyexpr::keyexpr_str(ze_advanced_publisher_keyexpr(loaned_pub)),
                Some("demo/adv/past"),
                "a closed session's publisher keeps its key"
            );
            let id = ze_advanced_publisher_id(loaned_pub);
            assert_eq!((id.zid.id, id.eid), ([0; 16], 0), "and has the null id");
            z_session_drop(z_session_move(&mut session));
            assert!(
                engine.hold().is_none(),
                "the session's drop dropped its engine"
            );
            let mut payload = crate::z_owned_bytes_t::null_value();
            let copied = crate::bytes::z_bytes_copy_from_buf(&mut payload, b"late".as_ptr(), 4);
            assert_eq!(copied, Z_OK);
            assert_eq!(
                ze_advanced_publisher_put(
                    loaned_pub,
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null_mut()
                ),
                Z_ERR_SESSION_CLOSED
            );
            assert_eq!(
                ze_advanced_publisher_delete(loaned_pub, core::ptr::null()),
                Z_ERR_SESSION_CLOSED
            );
            let mut status = z_matching_status_t { matching: true };
            assert_eq!(
                ze_advanced_publisher_get_matching_status(loaned_pub, &mut status),
                Z_ERR_SESSION_CLOSED
            );
            let mut closure: z_owned_closure_matching_status_t = core::mem::zeroed();
            assert_eq!(
                z_closure_matching_status(&mut closure, Some(ignore), None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                ze_advanced_publisher_declare_matching_listener(
                    loaned_pub,
                    core::ptr::null_mut(),
                    z_closure_matching_status_move(&mut closure),
                ),
                crate::result::Z_ERR_GENERIC
            );
            assert_eq!(
                crate::keyexpr::keyexpr_str(ze_advanced_publisher_keyexpr(loaned_pub)),
                Some("demo/adv/past"),
                "the publisher's key is its own"
            );
            let id = ze_advanced_publisher_id(loaned_pub);
            assert_eq!((id.zid.id, id.eid), ([0; 16], 0), "the empty id");
            assert_eq!(
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
                Z_OK
            );
            assert!(publisher.handle.is_null(), "the block is null");
        }
    }

    /// An advanced subscriber kept past its session keeps none of its engine, as zenoh-pico's
    /// holds its session weakly: the session's drop drops the engine, whose last holder retires
    /// the subscriber's place first, though a miss listener's handle still keeps it, letting its
    /// sample closure go; then its losses, a new miss listener and its undeclaration answer
    /// `Z_ERR_SESSION_CLOSED` as pico's do with no session, it lends no key, and the listener's
    /// undeclaration, which finds its place retired, answers `Z_OK`.
    ///
    /// # Control
    ///
    /// A lender or a subscriber that counts the engine keeps it standing past the session's drop,
    /// and reds the first assertion; a listener whose release takes back its keep with no hold of
    /// the session (`let Some(held) = engine.hold()` in `release_miss_listener`) gives back a
    /// place the last holder already gave back.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_advanced_subscriber_kept_past_its_session_answers_what_pico_does() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_close, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move, ze_advanced_subscriber_id,
            ze_advanced_subscriber_keyexpr, EngineHold,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn no_miss(_miss: *const ze_miss_t, _context: *mut c_void) {}

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = EngineHold::weak(engine_held(handle));
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/past".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&drops);
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        let mut listener = ze_owned_sample_miss_listener_t::null_value();
        let on_miss = || ze_moved_closure_miss_t {
            _this: ze_owned_closure_miss_t {
                context: core::ptr::null_mut(),
                call: Some(no_miss),
                drop: None,
            },
        };
        // SAFETY: every pointer is live or null as each door takes it; null options are pico's
        // defaults; each handle is let go of once, through its moved owned value.
        unsafe {
            let code = ze_declare_advanced_subscriber(
                loaned,
                &mut subscriber,
                ke,
                &mut callback,
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_OK);
            let loaned_sub = ze_advanced_subscriber_loan(&subscriber);
            let mut first = on_miss();
            assert_eq!(
                ze_advanced_subscriber_declare_sample_miss_listener(
                    loaned_sub,
                    &mut listener,
                    &mut first
                ),
                Z_OK
            );
            assert!(
                !ze_advanced_subscriber_keyexpr(loaned_sub).is_null(),
                "CONTROL: the subscriber lends its key while its session stands"
            );
            let id = ze_advanced_subscriber_id(loaned_sub);
            assert_eq!(
                id.zid.id,
                crate::zid::z_info_zid(loaned).id,
                "the session's zid"
            );
            assert_ne!(id.eid, 0, "the subscriber's own eid");
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK
            );
            assert!(
                ze_advanced_subscriber_keyexpr(loaned_sub).is_null(),
                "a closed session's subscriber lends no key"
            );
            let id = ze_advanced_subscriber_id(loaned_sub);
            assert_eq!((id.zid.id, id.eid), ([0; 16], 0), "and has the null id");
            z_session_drop(z_session_move(&mut session));
            assert!(
                engine.hold().is_none(),
                "the session's drop dropped its engine"
            );
            assert_eq!(
                drops.load(Ordering::SeqCst),
                1,
                "the last holder let the sample closure go"
            );
            let mut out = zext_advanced_subscriber_losses_t {
                reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                struct_size: core::mem::size_of::<zext_advanced_subscriber_losses_t>(),
                unattributed: 7,
            };
            assert_eq!(
                zext_advanced_subscriber_get_losses(loaned_sub, &mut out),
                crate::result::Z_ERR_SESSION_CLOSED
            );
            let mut second = on_miss();
            let mut late = ze_owned_sample_miss_listener_t::null_value();
            assert_eq!(
                ze_advanced_subscriber_declare_sample_miss_listener(
                    loaned_sub,
                    &mut late,
                    &mut second
                ),
                crate::result::Z_ERR_CANCELLED
            );
            assert!(late.handle.is_null(), "no listener is written");
            assert!(
                ze_advanced_subscriber_keyexpr(loaned_sub).is_null(),
                "no key is lent"
            );
            let id = ze_advanced_subscriber_id(loaned_sub);
            assert_eq!((id.zid.id, id.eid), ([0; 16], 0), "the empty id");
            assert_eq!(
                ze_undeclare_sample_miss_listener(ze_sample_miss_listener_move(&mut listener)),
                Z_OK
            );
            assert!(listener.handle.is_null(), "the listener's block is null");
            assert_eq!(
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
                crate::result::Z_ERR_SESSION_CLOSED
            );
            assert!(
                subscriber.handle.is_null(),
                "the subscriber's block is null"
            );
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1, "and no closure twice");
    }

    /// A background advanced subscriber, whose owner let go of its place at its declaration,
    /// goes with its session's engine: the session's drop leaves no holder, the engine's last
    /// holder closes the session and gives the place back whatever still counts in it, and the
    /// sample closure is let go of once.
    ///
    /// # Control
    ///
    /// A place's lender or a subscriber that counts the engine keeps it past the session's drop,
    /// and reds the first assertion; a place given back twice (by the close and by the walk of
    /// the orphans) faults or reds the count of the closure's drops.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_background_advanced_subscriber_goes_with_its_sessions_engine() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, EngineHold,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = EngineHold::weak(engine_held(handle));
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/background".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&drops);
        // SAFETY: every pointer is live; null options are pico's defaults.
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
            drops.load(Ordering::SeqCst),
            0,
            "CONTROL: the closure stands"
        );
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
        assert!(
            engine.hold().is_none(),
            "the session's drop dropped its engine"
        );
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the closure was let go of once"
        );
    }

    /// A miss listener undeclared from inside its own call: the undeclare answers `Z_OK` and
    /// returns, the closure's drop runs once the call has, and the next hole is told to nobody.
    /// Turned red (the test never returns) by a walk that calls the listeners under a lock their
    /// retraction takes, as the pico preset's session held its listener rows.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_miss_listener_undeclared_from_its_own_call_returns() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::sample::{Sample, SourceInfo};

        /// What the listener's closure reads: its own handle, which its first call undeclares,
        /// and the calls and drops it saw.
        struct Own {
            listener: ze_owned_sample_miss_listener_t,
            calls: AtomicUsize,
            drops: AtomicUsize,
        }

        unsafe extern "C" fn undeclare_self(_miss: *const ze_miss_t, context: *mut c_void) {
            let own = context.cast::<Own>();
            // SAFETY: the context is the test's `Own`, which outlives the listener.
            unsafe { (*own).calls.fetch_add(1, Ordering::SeqCst) };
            // SAFETY: as above; the handle is live until this call moves it out.
            let code = unsafe {
                ze_undeclare_sample_miss_listener(ze_sample_miss_listener_move(
                    core::ptr::addr_of_mut!((*own).listener),
                ))
            };
            assert_eq!(code, Z_OK);
        }

        unsafe extern "C" fn count_drop(context: *mut c_void) {
            // SAFETY: as `undeclare_self`'s.
            unsafe {
                (*context.cast::<Own>())
                    .drops
                    .fetch_add(1, Ordering::SeqCst)
            };
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/self".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let sample_drops = AtomicUsize::new(0);
        let mut callback = counted_sample_closure(&sample_drops);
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

        let own = Box::into_raw(Box::new(Own {
            listener: ze_owned_sample_miss_listener_t::null_value(),
            calls: AtomicUsize::new(0),
            drops: AtomicUsize::new(0),
        }));
        let mut on_miss = ze_moved_closure_miss_t {
            _this: ze_owned_closure_miss_t {
                context: own.cast::<c_void>(),
                call: Some(undeclare_self),
                drop: Some(count_drop),
            },
        };
        // SAFETY: the subscriber is live, the closure a valid moved one, and the handle is
        // written into the `Own` its closure reads.
        let code = unsafe {
            ze_advanced_subscriber_declare_sample_miss_listener(
                ze_advanced_subscriber_loan(&subscriber),
                core::ptr::addr_of_mut!((*own).listener),
                &mut on_miss,
            )
        };
        assert_eq!(code, Z_OK);

        // SAFETY: the subscriber is live and owned here.
        let state = unsafe {
            crate::abi::handle_at::<ze_loaned_advanced_subscriber_t, AdvSubState>(
                ze_advanced_subscriber_loan(&subscriber),
            )
        }
        .expect("a live subscriber names its state");
        // SAFETY: as above.
        let row = unsafe { (*state).subscriber() }
            .subscription_row()
            .expect("its subscription stands");
        let walk = |sn: u32| {
            let mut sample = Sample::new_put("demo/adv/self", vec![0u8]);
            sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
            wz_capi_port::SessionApi::walk_column(
                EngineHold::as_ref(&engine),
                row,
                wz_capi_port::column::Entry::Sample(&sample.record()),
            );
        };
        walk(0);
        walk(4);
        // SAFETY: the `Own` stands until this frame frees it below.
        let after_first = unsafe { (*own).drops.load(Ordering::SeqCst) };
        walk(8);
        // SAFETY: as above.
        let seen = unsafe {
            (
                (*own).calls.load(Ordering::SeqCst),
                after_first,
                (*own).drops.load(Ordering::SeqCst),
                ze_internal_sample_miss_listener_check(core::ptr::addr_of!((*own).listener)),
            )
        };
        let (calls, after_first, drops, live) = seen;
        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(code, Z_OK);
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
        // SAFETY: the listener's closure was let go of, so nothing reads the `Own` now.
        drop(unsafe { Box::from_raw(own) });
        assert_eq!(calls, 1, "told the first hole, and not the second");
        assert_eq!(
            after_first, 1,
            "its closure let go of once its call returned"
        );
        assert_eq!(drops, 1);
        assert!(!live, "its handle undeclared");
    }

    /// An advanced subscriber's background publisher detection lies in its row, which holds the
    /// closure and is let go of by the time the session's close returns; one asked for once the
    /// session is closed is refused with its closure dropped. Turned red by a detection whose
    /// closure the close does not let go of, or one taken on a closed session.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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

    /// Both detection doors run the one body, which consumes the moved closure before any refusal:
    /// a null callback is refused with `Z_ERR_NULL` and nothing run, and a null subscriber (both
    /// forms, `Z_ERR_ENTITY_UNKNOWN`) or a null handle to write (the owned form, `Z_ERR_NULL`) is
    /// refused after the closure's `drop(context)` ran once and the moved closure was left null.
    /// Turned red by a refusal in `detect_publishers_on` moved above the closure's consumption,
    /// which leaves the closure undropped.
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
                Z_ERR_ENTITY_UNKNOWN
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
                Z_ERR_ENTITY_UNKNOWN,
                "a null handle asks for the background form"
            );
            assert_eq!(drops.load(Ordering::SeqCst), 2);

            let mut callback = moved();
            assert_eq!(
                ze_advanced_subscriber_detect_publishers_background(
                    core::ptr::null(),
                    &mut callback,
                    core::ptr::null_mut(),
                ),
                Z_ERR_ENTITY_UNKNOWN
            );
            assert_eq!(drops.load(Ordering::SeqCst), 3);
            assert!(handle.handle.is_null(), "no refusal writes the handle");
        }
    }

    /// A storage bundle lending `words` to a subscriber's hold-back whose full ring handles a new
    /// sample by `overflow`, sized for `samples` samples of 64 bytes, its release counted in
    /// `released`.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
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

    /// A subscriber declared over lent bytes keeps their give-back in its place while declared, and
    /// gives them back once at its undeclare, with its closure. That what it holds back lies in
    /// them is read where samples are held (`tests/it/files/advanced_subscriber_lent_hold_back.rs`).
    /// Turned red by a declaration that keeps no give-back, or an undeclare that does not release
    /// the bytes.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_subscriber_over_lent_bytes_keeps_them_and_gives_them_back_at_its_undeclare() {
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
    /// session with every place held, a null handle; options the size rule refuses, under a null
    /// handle too, and a storage of null bytes with a release named, are not released. Turned red by
    /// a refusal that returns with the program's bytes still the library's, a release called for
    /// bytes never lent, or a closure not consumed.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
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
        assert_eq!(drops.load(Ordering::SeqCst), 3);

        let held: alloc::vec::Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::AdvancedSubscriber))
                .collect();
        assert_eq!(
            declare(&mut subscriber, &lending_subscriber(whole)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(released.load(Ordering::SeqCst), 4, "no place for it");
        assert_eq!(drops.load(Ordering::SeqCst), 4);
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
        assert_eq!(drops.load(Ordering::SeqCst), 5);
        assert_eq!(declare(core::ptr::null_mut(), &unsized_), Z_EINVAL);
        assert_eq!(released.load(Ordering::SeqCst), 4);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            6,
            "consumed with no handle to write"
        );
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
        assert_eq!(drops.load(Ordering::SeqCst), 7);
        assert!(subscriber.handle.is_null());
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A gate of each link asked of options that ask no history is refused with `Z_EINVAL`, its
    /// closure consumed and no handle written; asked with the history, the subscriber is declared
    /// and undeclared as any other. Turned red by the host's refusal answered as another code
    /// (`HostError::LinkGateWithoutHistory` not mapped), or by the gate never handed to the host
    /// (`with_link_history` not applied), which declares the first.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "link-history-gate"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_link_gate_is_declared_with_the_history_and_refused_without_it() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::history_storage::{
            zext_advanced_subscriber_options_t, zext_declare_advanced_subscriber,
        };
        use crate::result::Z_EINVAL;
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let viewed = unsafe {
            crate::keyexpr::z_view_keyexpr_from_str(&mut view, c"demo/adv/sub/gated".as_ptr())
        };
        assert_eq!(viewed, Z_OK);
        // SAFETY: the view is live for the rest of the frame.
        let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };
        let ext = zext_advanced_subscriber_options_t {
            link_history: 1,
            ..zext_advanced_subscriber_options_t::DEFAULT
        };
        let drops = AtomicUsize::new(0);
        let declare = |subscriber: &mut ze_owned_advanced_subscriber_t,
                       options: *mut ze_advanced_subscriber_options_t| {
            let mut callback = counted_sample_closure(&drops);
            // SAFETY: every pointer is live, `options` null or the frame's.
            unsafe {
                zext_declare_advanced_subscriber(
                    loaned,
                    subscriber,
                    ke,
                    &mut callback,
                    options,
                    &ext,
                )
            }
        };
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        assert_eq!(
            declare(&mut subscriber, core::ptr::null_mut()),
            Z_EINVAL,
            "no history asked"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure consumed");
        assert!(subscriber.handle.is_null());

        // SAFETY: options are plain data, written whole by their default below.
        let mut options: ze_advanced_subscriber_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is the frame's.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        options.history.is_enabled = true;
        assert_eq!(declare(&mut subscriber, &mut options), Z_OK);
        assert!(!subscriber.handle.is_null());
        // SAFETY: the subscriber is live and owned here, and given up by this call.
        let code = unsafe {
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
        };
        assert_eq!(code, Z_OK);
        assert_eq!(drops.load(Ordering::SeqCst), 2, "with the closure");
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A gate of each link asked of publisher options that enable no cache is refused with
    /// `Z_EINVAL` and no handle written, as the gate names the cache's queryable; asked with the
    /// cache, the publisher is declared, its gate stated on the session's engine, and undeclared as
    /// any other, and a second gated publisher of the session is declared beside it. Turned red by
    /// the cache check missing (the gate then refused by the engine, a code other than
    /// `Z_EINVAL`), or a gate the engine refuses (`gate_write_filter_links` not carried out),
    /// which declares neither.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "link-history-gate"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publisher_link_gate_is_declared_with_the_cache_and_refused_without_it() {
        use crate::history_storage::{
            zext_advanced_publisher_options_t, zext_declare_advanced_publisher,
        };
        use crate::result::Z_EINVAL;
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        let ext = zext_advanced_publisher_options_t {
            link_history_ms: 500,
            ..zext_advanced_publisher_options_t::DEFAULT
        };
        let declare = |publisher: &mut ze_owned_advanced_publisher_t,
                       key: &core::ffi::CStr,
                       options: &ze_advanced_publisher_options_t| {
            // SAFETY: a view is plain data, and the text is a live C string.
            let mut view: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
            // SAFETY: as above.
            let viewed =
                unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut view, key.as_ptr()) };
            assert_eq!(viewed, Z_OK);
            // SAFETY: the view is live for the declaration, which copies the key, and every
            // other pointer is the frame's.
            unsafe {
                zext_declare_advanced_publisher(
                    loaned,
                    publisher,
                    crate::keyexpr::z_view_keyexpr_loan(&view),
                    options,
                    &ext,
                )
            }
        };
        // SAFETY: the options are plain data, filled by their default before they are read.
        let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        let mut first = ze_owned_advanced_publisher_t::null_value();
        assert_eq!(
            declare(&mut first, c"demo/adv/pub/gated", &options),
            Z_EINVAL,
            "no cache to gate on"
        );
        assert!(first.handle.is_null());

        options.cache.is_enabled = true;
        options.cache.max_samples = 2;
        assert_eq!(declare(&mut first, c"demo/adv/pub/gated", &options), Z_OK);
        assert!(!first.handle.is_null());
        let mut second = ze_owned_advanced_publisher_t::null_value();
        assert_eq!(
            declare(&mut second, c"demo/adv/pub/gated/too", &options),
            Z_OK,
            "a second gated publisher"
        );
        for publisher in [&mut first, &mut second] {
            // SAFETY: the publisher is live and owned here, and given up by this call.
            let code =
                unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(publisher)) };
            assert_eq!(code, Z_OK);
        }
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The size the subscriber's door answers is a ring of the samples and the queues it stages
    /// beside it wherever the bytes start, and refused past the address space. Turned red by a size that is not the
    /// hold-back's own.
    #[cfg(feature = "advanced-lent-storage")]
    #[test]
    fn the_subscriber_storage_size_is_its_ring_and_its_queues() {
        use crate::history_storage::{
            zext_advanced_subscriber_storage_size, ZEXT_HISTORY_STORAGE_ALIGN,
        };
        for (samples, bytes) in [(1, 0), (4, 64), (32, 256)] {
            let mut span = 0;
            // SAFETY: the out is a live local.
            unsafe {
                assert_eq!(
                    zext_advanced_subscriber_storage_size(samples, bytes, &mut span),
                    Z_OK
                );
            }
            let laid = wz_ext_pubsub::advanced_subscriber::hold_back_bytes(samples, bytes).unwrap();
            assert_eq!(span, laid + ZEXT_HISTORY_STORAGE_ALIGN - 1);
        }
        let mut span = 7;
        // SAFETY: as above.
        let code = unsafe { zext_advanced_subscriber_storage_size(usize::MAX, 1, &mut span) };
        assert_eq!((code, span), (Z_ERR_SYSTEM_OUT_OF_MEMORY, 0));
    }
}

/// The engine's last holder on a thread of the host: a put the test holds inside its door while
/// the test's thread drops the session.
#[cfg(all(test, feature = "peer", feature = "link-tcp"))]
mod last_holder_tests {
    use super::tests::{declared_advanced_publisher, sequenced_options};
    use super::*;

    /// What the history clock of the put the test holds open reads: the put tells it entered the
    /// clock, and waits there until the test let it go.
    struct PutGate {
        entered: std::sync::mpsc::SyncSender<()>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    /// A history clock that holds its put inside the publisher's door until the test lets it go,
    /// its session's engine held by the door the whole time.
    unsafe extern "C" fn held_put_clock(
        secs: *mut u64,
        nanos: *mut u32,
        context: *mut c_void,
    ) -> i8 {
        // SAFETY: the context is the test's `PutGate`, which outlives the put.
        let gate = unsafe { &*context.cast::<PutGate>() };
        let _ = gate.entered.send(());
        let released = gate.release.lock().expect("the gate's lock").recv();
        assert!(released.is_ok(), "the test let the put go");
        // SAFETY: the library hands writable places.
        unsafe {
            *secs = 10;
            *nanos = 0;
        }
        Z_OK
    }

    /// A put under way when its session is dropped keeps the engine to its end, and its door's
    /// hold is then the engine's last: the put's own thread closes the session at no count and
    /// retires the publisher's place, which the program still holds, before the engine goes; the
    /// program's undeclaration after answers `Z_OK` and leaves the block null. The put is held
    /// inside the door by the session's history clock, so the order is the test's, not the
    /// scheduler's.
    ///
    /// # Control
    ///
    /// A place's lender that counts the engine keeps it past the put, and reds the assertion on the
    /// put's thread; a last holder that retires no orphan, or one that retires it with the engine
    /// already gone, faults or hangs.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_put_running_past_its_sessions_drop_is_the_engines_last_holder() {
        use crate::history_storage::zext_session_set_history_clock;
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, EngineHold,
        };
        use std::sync::mpsc::{sync_channel, TryRecvError};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = EngineHold::weak(engine_held(handle));
        let mut publisher = declared_advanced_publisher(
            loaned,
            c"demo/adv/held-put",
            &sequenced_options(ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE),
        );
        let (entered, entered_rx) = sync_channel(1);
        let (release_tx, release) = sync_channel(1);
        let gate = PutGate {
            entered,
            release: std::sync::Mutex::new(release),
        };
        // SAFETY: the session is live; the gate outlives every read, as the put is joined below.
        let code = unsafe {
            zext_session_set_history_clock(
                loaned,
                Some(held_put_clock),
                None,
                core::ptr::from_ref(&gate).cast_mut().cast(),
            )
        };
        assert_eq!(code, Z_OK);
        // The loan crosses to the put's thread as an address: the block stands in this frame
        // until the undeclaration below, after the join.
        // SAFETY: the publisher is live.
        let loan = unsafe { ze_advanced_publisher_loan(&publisher) } as usize;
        std::thread::scope(|scope| {
            let put = scope.spawn(|| {
                let mut payload = crate::z_owned_bytes_t::null_value();
                // SAFETY: the payload is a live owned value, the buffer four live bytes.
                let copied = unsafe {
                    crate::bytes::z_bytes_copy_from_buf(&mut payload, b"held".as_ptr(), 4)
                };
                assert_eq!(copied, Z_OK);
                // SAFETY: the loan names the live publisher; null options are pico's defaults.
                let code = unsafe {
                    ze_advanced_publisher_put(
                        loan as *const ze_loaned_advanced_publisher_t,
                        crate::bytes::z_bytes_move(&mut payload),
                        core::ptr::null_mut(),
                    )
                };
                assert!(
                    engine.hold().is_none(),
                    "the put's hold was the engine's last, let go of on the put's thread"
                );
                code
            });
            assert_eq!(entered_rx.recv(), Ok(()), "the put entered its door");
            // SAFETY: the session is live and owned here, and given up by this call.
            unsafe { z_session_drop(z_session_move(&mut session)) };
            assert!(
                engine.hold().is_some(),
                "the put under way holds the engine past the session's drop"
            );
            release_tx.send(()).expect("the put waits at the gate");
            let code = put.join().expect("the put's thread ends");
            assert!(
                code == Z_OK || code == Z_ERR_SESSION_CLOSED,
                "the put answers as a put on a session closed under it: {code}"
            );
        });
        assert_eq!(
            entered_rx.try_recv(),
            Err(TryRecvError::Empty),
            "one put read the clock once"
        );
        // SAFETY: the publisher's block is owned here, and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
        assert!(publisher.handle.is_null(), "the block is null");
    }

    /// The encoding moved in the plain options inside a publisher's is taken on every refusal: no
    /// handle to write, no session, and the lending door's own options refused. Turned red by an
    /// encoding taken once the session is read, or by the lending door's refusal returning first.
    #[test]
    fn a_refused_advanced_publisher_takes_its_moved_encoding() {
        use crate::encoding::{z_encoding_from_str, z_owned_encoding_t};

        let refused = |declare: &dyn Fn(*const ze_advanced_publisher_options_t) -> ZResult| {
            let mut encoding = z_owned_encoding_t::null_value();
            // SAFETY: a live encoding block and a NUL-terminated text.
            let made = unsafe { z_encoding_from_str(&mut encoding, c"text/plain;s".as_ptr()) };
            assert_eq!(made, Z_OK);
            assert!(!crate::encoding::spent(&encoding), "CONTROL: it holds one");
            // SAFETY: a zeroed options value the default writes over.
            let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
            // SAFETY: a live options value.
            unsafe { ze_advanced_publisher_options_default(&mut options) };
            options.publisher_options.encoding = core::ptr::from_mut(&mut encoding).cast();
            let code = declare(&options);
            assert!(
                crate::encoding::spent(&encoding),
                "taken by the refusal {code}"
            );
            code
        };
        // SAFETY: a null session, handle and key; live options.
        let no_handle = refused(&|options| unsafe {
            ze_declare_advanced_publisher(
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
                options,
            )
        });
        assert_eq!(no_handle, Z_ERR_NULL);
        // SAFETY: a null session and key; a handle of this frame and live options.
        let no_session = refused(&|options| unsafe {
            let mut out: ze_owned_advanced_publisher_t = core::mem::zeroed();
            ze_declare_advanced_publisher(core::ptr::null(), &mut out, core::ptr::null(), options)
        });
        assert_ne!(no_session, Z_OK);
        #[cfg(feature = "advanced-lent-storage")]
        {
            // SAFETY: as above; the lending options state a size short of their struct.
            let unsized_ = refused(&|options| unsafe {
                let mut out: ze_owned_advanced_publisher_t = core::mem::zeroed();
                let mut ext: crate::history_storage::zext_advanced_publisher_options_t =
                    core::mem::zeroed();
                ext.struct_size = 1;
                crate::history_storage::zext_declare_advanced_publisher(
                    core::ptr::null(),
                    &mut out,
                    core::ptr::null(),
                    options,
                    &ext,
                )
            });
            assert_eq!(unsized_, crate::result::Z_EINVAL);
        }
    }
}
