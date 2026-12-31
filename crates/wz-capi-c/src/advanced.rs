// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ze_advanced_*` — the ADVANCED pub/sub plane at the zenoh-c ABI.
//!
//! ## Why this module exists ONLY on the unstable arms
//!
//! Every type and function below is `#if defined(Z_FEATURE_UNSTABLE_API)` in
//! upstream's header (`zenoh_commons.h:1003`, `1069`, `1163`, `1228`, `5674`,
//! `6011`, `6029`). A build without that define does not declare them at all,
//! so exporting them there would put symbols in the cdylib that no program
//! compiled against that header can name — a surface with nothing to check it.
//! The crate mirrors upstream's `#if` with a `cfg` on the module in
//! [`crate`](crate), which is also why the layout table splits into a base half
//! and an unstable half: on the no-unstable arm there is no upstream size to
//! compare against.
//!
//! ## Nothing here is new protocol — the mechanism is the SHARED core
//!
//! wz already owns advanced pub/sub
//! ([`wz_ext_pubsub::advanced_publisher`] / [`wz_ext_pubsub::advanced_subscriber`],
//! graded against zenoh-ext), and either engine already fans a declaration out per face and
//! replays it onto every future face. The sibling
//! `wz-capi-pico` binds the same core through pico's spelling
//! (`crates/wz-capi-pico/src/advanced.rs`). This module is the zenoh-c spelling
//! of that same plane: different struct sizes, different symbol names, one
//! implementation underneath.
//!
//! The per-face fan-out is load-bearing rather than uniform here. An advanced
//! publisher declares its OWN `@adv` cache queryable and `@adv` liveliness token
//! on the session it binds to, so a per-face declaration is the only shape in
//! which a subscriber's recovery GET can reach the cache at all.
//!
//! Neither end is the registry's any more. The subscriber is the neutral
//! `wz-ext-pubsub`'s `EngineSubscriber`, hosted over the engine's port exactly as the pico
//! ABI's is (`docs/advanced-pubsub-on-a-neutral-core.md`), and the publisher is the session's
//! plain declarations and that crate's block (`advanced_plane`). The engine does the per-face fan-out of the
//! entities of both, so nothing here declares per face, and one publisher has one cache and
//! one token however many peers the session has.
//!
//! ## The two ABIs' option structs are NOT the same shape
//!
//! pico's `ze_advanced_subscriber_options_t` embeds a one-byte dummy for its
//! subscriber options; zenoh-c's embeds a real
//! [`z_subscriber_options_t`](crate::sub::z_subscriber_options_t) whose single
//! `allowed_origin` field is four bytes. So the two are 80 and 88 bytes
//! respectively and neither file may copy the other's numbers. Every struct here
//! is therefore MIRRORED FIELD FOR FIELD from upstream's header and Rust computes
//! the layout — the same discipline [`crate::publisher`] documents, and the
//! reason the layout gate can measure them against a C compiler instead of
//! against a transcription.
//!
//! ## The miss listeners are declared AFTER the subscriber
//!
//! Upstream's `z_advanced_sub.c` declares the subscriber first and
//! `ze_advanced_subscriber_declare_background_sample_miss_listener` second, and
//! any number of listeners may follow. The C subscriber's one miss callback
//! reports into one [`ListenerSet`] that belongs to the C handle, and each C
//! listener is one entry in it.
//!
//! R2814 — that set replaced a single slot a listener "installed into": a
//! second listener replaced the first, and dropping the first then silenced the
//! second. The slot existed because the wz subscriber took exactly one miss
//! callback at declare; wz's subscriber now has a registry of its own, and this
//! ABI's fan-in is a set for the same reason.

use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::num::NonZeroU32;
use std::ptr::NonNull;
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
use std::sync::Arc;
use std::time::Duration;

use wz_ext_pubsub::advanced_cache::{CacheConfig, RepliesConfig};
use wz_ext_pubsub::advanced_publisher::{
    AdvancedPublisherError, AdvancedPublisherOptions, AdvancedPutOptions, MissDetectionConfig,
    Sequencing,
};
use wz_ext_pubsub::advanced_subscriber::{
    AdvancedSubscriberOptions, HistoryConfig, PeriodicJobs, RecoveryConfig, SubscriberDetection,
};
use wz_session_core::bounded::{heap_box, heap_text_copy, CapacityFull};
use wz_session_core::kept::Shared;
use wz_session_core::policy::SendWithoutLink;
use wz_session_core::publish_options::PublishEncoding;
use wz_session_core::qos::QosLevels;
use wz_session_core::sample::{EncodingHint, TimestampHint};

use crate::abi::{
    z_closure_drop_callback_t, z_loaned_keyexpr_t, z_loaned_session_t, z_moved_bytes_t,
    z_moved_closure_sample_t, z_owned_subscriber_t, Handle,
};
use crate::advanced_plane::SampleRefused;
use crate::bytes::{take_outbound, take_payload, Outbound, Payload};
use crate::declared::{leave, Declared};
use crate::entity::z_entity_global_id_t;
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults, Preset};
use crate::publisher::{z_publisher_options_t, z_publisher_put_options_t, PUBLISHER_SET};
use crate::result::{
    delete_code, publish_refusal, ZResult, WZ_CAPI_C_E_UNSUPPORTED, Z_EGENERIC, Z_EINVAL, Z_ENULL,
    Z_EUNAVAILABLE, Z_OK,
};
use crate::session::{session_handle, EngineHold};
use crate::sized::{read_in, SizedIn};
use crate::sub::{
    let_go_placed, placed, z_subscriber_options_t, CClosure, StatePlace, SubscriberState,
    SUBSCRIBER_SET,
};
use crate::zid::{z_id_t, Z_ID_SIZE};

use wz_capi_port::{ListenerAsk, Refusal, WireKey};
use wz_ext_pubsub::advanced_subscriber::miss_listeners::MissCallback;
use wz_ext_pubsub::advanced_subscriber::{
    Callbacks, Delivery, EngineSubscriber, HostError, MissEvent, OnSample,
};
use wz_session_core::listener_set::ListenerSet;
use wz_session_core::sink::SampleRef;

/// `true` when this build targets a zenoh-c compiled WITH
/// `Z_FEATURE_SHARED_MEMORY`. The advanced PUBLISHER is one of the types that
/// moves with it — measured by upstream's own opaque-type generator under
/// zenoh-c's pinned toolchain (`scripts/check-capi-c-opaque-arms.sh`), with the
/// delta carried as data in `crate::abi_origin::WZ_CAPI_C_ABI_COMPOSITION` —
/// and the advanced SUBSCRIBER is not.
const SHM: bool = cfg!(feature = "zenoh-c-shared-memory");

/// `ze_owned_advanced_publisher_t` / `ze_loaned_advanced_publisher_t`.
const ADV_PUB_SIZE: usize = if SHM { 248 } else { 240 };
/// `ze_owned_advanced_subscriber_t` — unmoved by either axis.
const ADV_SUB_SIZE: usize = 176;
/// `ze_owned_sample_miss_listener_t` — three pointers.
const MISS_LISTENER_SIZE: usize = 24;

// ---------------------------------------------------------------------------
// the miss closure
// ---------------------------------------------------------------------------

/// zenoh-c `ze_miss_t` (`zenoh_commons.h:1112-1121`) — 24 bytes at align 4.
#[repr(C)]
pub struct ze_miss_t {
    /// The source of the missed samples.
    pub source: z_entity_global_id_t,
    /// How many samples were missed.
    pub nb: u32,
}

/// The C callback a miss closure carries (`zenoh_commons.h:1132`).
pub type ze_closure_miss_callback_t =
    Option<unsafe extern "C" fn(miss: *const ze_miss_t, context: *mut c_void)>;

/// Owned miss closure (zenoh-c `ze_owned_closure_miss_t`) — TRANSPARENT
/// upstream, so it matches field for field, exactly as the sample closure does.
#[repr(C)]
pub struct ze_owned_closure_miss_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: ze_closure_miss_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned miss closure — the same three fields; `ze_closure_miss_loan` is a
/// pointer cast upstream.
#[repr(C)]
pub struct ze_loaned_closure_miss_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: ze_closure_miss_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved miss closure (zenoh-c `ze_moved_closure_miss_t`).
#[repr(C)]
pub struct ze_moved_closure_miss_t {
    pub(crate) _this: ze_owned_closure_miss_t,
}

crate::abi::owned_type!(closure ze_owned_closure_miss_t, ze_moved_closure_miss_t, ze_closure_miss_callback_t);

impl ze_owned_closure_miss_t {
    /// The gravestone: no context, no callbacks.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            context: std::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

/// The Rust-side wrapper a miss listener holds — this plane's instantiation of
/// the shared [`crate::ffi::CClosure`] drop-once mechanism.
pub(crate) type CMissClosure = FfiClosure<ze_closure_miss_callback_t>;

// A miss is raised on the session's drive task alone, while an inbound sample is decoded; the
// closure's contract (`crate::ffi::CClosure`) does not rest on that.

/// Construct a miss closure from its parts (zenoh-c `ze_closure_miss`,
/// `zenoh_commons.h:5965-5968`).
///
/// Note upstream's argument ORDER — `(this_, call, drop, context)` — which is not
/// the struct's field order; the `z_closure` macro dispatches here.
///
/// # Safety
/// `this_` must be valid and writable. `call` / `drop` must be null or valid C
/// function pointers, and `context` is opaque to wz.
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss(
    this_: *mut ze_owned_closure_miss_t,
    call: ze_closure_miss_callback_t,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = ze_owned_closure_miss_t {
                context,
                call,
                drop,
            }
        };
    });
}

/// Zero an owned miss closure (zenoh-c `ze_internal_closure_miss_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned miss closure.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_closure_miss_null(this_: *mut ze_owned_closure_miss_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = ze_owned_closure_miss_t::null_value() };
    }
}

/// `true` iff the owned miss closure carries a callback (zenoh-c
/// `ze_internal_closure_miss_check`).
///
/// # Safety
/// `this_` must be null or a valid owned miss closure.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_closure_miss_check(
    this_: *const ze_owned_closure_miss_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::check_owned(this_) }
    })
}

/// Borrow a miss closure (zenoh-c `ze_closure_miss_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned miss closure.
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_loan(
    this_: *const ze_owned_closure_miss_t,
) -> *const ze_loaned_closure_miss_t {
    this_ as *const ze_loaned_closure_miss_t
}

/// Invoke a miss closure directly (zenoh-c `ze_closure_miss_call`,
/// `zenoh_commons.h:5976-5977`). A gravestone closure is a documented no-op.
///
/// # Safety
/// `closure` must be null or a valid loaned miss closure; `miss` must be null or
/// a valid miss value.
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_call(
    closure: *const ze_loaned_closure_miss_t,
    miss: *const ze_miss_t,
) {
    guard_val((), || {
        if closure.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let (call, ctx) = unsafe { ((*closure).call, (*closure).context) };
        let Some(call) = call else {
            return;
        };
        // SAFETY: the caller's contract; an unwind across `extern "C"` is UB.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            call(miss, ctx);
        }));
    });
}

/// Drop a miss closure that was never installed (zenoh-c
/// `ze_closure_miss_drop`): run the C `drop(context)` and null the struct.
///
/// # Safety
/// `closure_` must be null or a valid moved miss closure.
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_drop(closure_: *mut ze_moved_closure_miss_t) {
    crate::abi::owned_row!(
        drop ze_owned_closure_miss_t,
        ze_moved_closure_miss_t,
        ze_internal_closure_miss_null,
        ze_internal_closure_miss_check,
        ze_closure_miss_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::retire(closure_, |v| crate::abi::release_closure(v.context, v.drop)) };
        Z_OK
    });
}

// ---------------------------------------------------------------------------
// advanced publisher
// ---------------------------------------------------------------------------

/// zenoh-c `ze_advanced_publisher_heartbeat_mode_t` — a plain C enum, so an
/// `int`.
pub type ze_advanced_publisher_heartbeat_mode_t = std::ffi::c_int;
/// `ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE` = 0, also the default.
pub const ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE: ze_advanced_publisher_heartbeat_mode_t = 0;
/// `ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC` = 1.
pub const ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC: ze_advanced_publisher_heartbeat_mode_t = 1;
/// `ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC` = 2.
pub const ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC: ze_advanced_publisher_heartbeat_mode_t = 2;

/// zenoh-c `ze_advanced_publisher_cache_options_t` (`zenoh_commons.h:1004-1025`).
#[repr(C)]
pub struct ze_advanced_publisher_cache_options_t {
    /// Must be `true` for the cache to exist.
    pub is_enabled: bool,
    /// How many samples to keep per resource.
    pub max_samples: usize,
    /// Congestion control applied to cache replies.
    pub congestion_control: crate::publisher::z_congestion_control_t,
    /// Priority of cache replies.
    pub priority: crate::publisher::z_priority_t,
    /// Bypass batching for cache replies.
    pub is_express: bool,
}

/// zenoh-c `ze_advanced_publisher_sample_miss_detection_options_t`
/// (`zenoh_commons.h:1048-1062`).
#[repr(C)]
pub struct ze_advanced_publisher_sample_miss_detection_options_t {
    /// Must be `true` to add sequence numbers.
    pub is_enabled: bool,
    /// Whether and how to beacon last-sample presence.
    pub heartbeat_mode: ze_advanced_publisher_heartbeat_mode_t,
    /// Beacon period, when `heartbeat_mode` is not NONE.
    pub heartbeat_period_ms: u64,
}

/// zenoh-c `ze_advanced_publisher_options_t` (`zenoh_commons.h:1069-1093`).
#[repr(C)]
pub struct ze_advanced_publisher_options_t {
    /// The base publisher options.
    pub publisher_options: z_publisher_options_t,
    /// Cache settings.
    pub cache: ze_advanced_publisher_cache_options_t,
    /// Sample-miss-detection settings.
    pub sample_miss_detection: ze_advanced_publisher_sample_miss_detection_options_t,
    /// Announce this publisher through liveliness.
    pub publisher_detection: bool,
    /// Optional metadata keyexpr appended to the liveliness token.
    pub publisher_detection_metadata: *const z_loaned_keyexpr_t,
}

/// zenoh-c `ze_advanced_publisher_put_options_t` (`zenoh_commons.h:1100-1105`).
#[repr(C)]
pub struct ze_advanced_publisher_put_options_t {
    /// The base put options.
    pub put_options: z_publisher_put_options_t,
}

/// zenoh-c `ze_advanced_publisher_delete_options_t`
/// (`zenoh_commons.h:1031-1037`) — one embedded `z_publisher_delete_options_t`,
/// which is `{ const z_timestamp_t* timestamp; }`.
#[repr(C)]
pub struct ze_advanced_publisher_delete_options_t {
    /// The timestamp of the delete, null for the publisher's own.
    pub timestamp: *const c_void,
}

/// Fill default cache options (zenoh-c
/// `ze_advanced_publisher_cache_options_default`, `zenoh_commons.h:5674`).
///
/// `is_enabled` is `true` HERE and cleared by
/// [`ze_advanced_publisher_options_default`] — upstream calls this one and then
/// overrides the flag, so a program that calls it directly (upstream's
/// `z_advanced_pub.c:55` does) gets the ENABLED form. The two defaults
/// disagreeing is upstream's shape, not a mistake here.
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_cache_options_default(
    this_: *mut ze_advanced_publisher_cache_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), CACHE_DEFAULTS) };
}

/// What [`ze_advanced_publisher_cache_options_default`] writes: enabled, one sample, a push's
/// levels and no express.
const CACHE_SET: &[Preset] = &[
    preset!(ze_advanced_publisher_cache_options_t, is_enabled: bool = true),
    preset!(ze_advanced_publisher_cache_options_t, max_samples: usize = 1),
    preset!(
        ze_advanced_publisher_cache_options_t,
        congestion_control: crate::publisher::z_congestion_control_t =
            crate::publisher::Z_CONGESTION_CONTROL_DROP
    ),
    preset!(
        ze_advanced_publisher_cache_options_t,
        priority: crate::publisher::z_priority_t = crate::publisher::Z_PRIORITY_DATA
    ),
];

/// The defaults [`ze_advanced_publisher_cache_options_default`] writes ([`CACHE_SET`]).
const CACHE_DEFAULTS: Defaults = defaults!(ze_advanced_publisher_cache_options_t, CACHE_SET);

/// Fill default sample-miss-detection options (zenoh-c
/// `ze_advanced_publisher_sample_miss_detection_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_sample_miss_detection_options_default(
    this_: *mut ze_advanced_publisher_sample_miss_detection_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), MISS_DETECTION_DEFAULTS) };
}

/// What [`ze_advanced_publisher_sample_miss_detection_options_default`] writes: enabled, no
/// heartbeat.
const MISS_DETECTION_SET: &[Preset] = &[
    preset!(ze_advanced_publisher_sample_miss_detection_options_t, is_enabled: bool = true),
    preset!(
        ze_advanced_publisher_sample_miss_detection_options_t,
        heartbeat_mode: ze_advanced_publisher_heartbeat_mode_t =
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE
    ),
];

/// The defaults [`ze_advanced_publisher_sample_miss_detection_options_default`] writes
/// ([`MISS_DETECTION_SET`]).
const MISS_DETECTION_DEFAULTS: Defaults = defaults!(
    ze_advanced_publisher_sample_miss_detection_options_t,
    MISS_DETECTION_SET
);

/// Fill default advanced-publisher options (zenoh-c
/// `ze_advanced_publisher_options_default`, `zenoh_commons.h:5783`).
///
/// Both sub-option blocks are filled by their own default and then have
/// `is_enabled` cleared — upstream's exact sequence, and the reason the two
/// defaults disagree with each other.
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_options_default(
    this_: *mut ze_advanced_publisher_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), ADVANCED_PUBLISHER_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_options_default`] writes: each embedded block as its own
/// default writes it, the cache and the miss detection then disabled, no detection of the
/// publisher and no metadata.
const ADVANCED_PUBLISHER_DEFAULTS: Defaults = defaults!(
    ze_advanced_publisher_options_t,
    within [
        (core::mem::offset_of!(ze_advanced_publisher_options_t, publisher_options), PUBLISHER_SET),
        (core::mem::offset_of!(ze_advanced_publisher_options_t, cache), CACHE_SET),
        (core::mem::offset_of!(ze_advanced_publisher_options_t, sample_miss_detection), MISS_DETECTION_SET),
    ],
    &[
        preset!(ze_advanced_publisher_options_t, cache.is_enabled: bool = false),
        preset!(ze_advanced_publisher_options_t, sample_miss_detection.is_enabled: bool = false),
    ]
);

/// Fill default advanced-publisher put options (zenoh-c
/// `ze_advanced_publisher_put_options_default`, `zenoh_commons.h:5809`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_put_options_default(
    this_: *mut ze_advanced_publisher_put_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), ADVANCED_PUBLISHER_PUT_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_put_options_default`] writes: its put options as their
/// own default writes them, every field null.
const ADVANCED_PUBLISHER_PUT_DEFAULTS: Defaults = defaults!(ze_advanced_publisher_put_options_t);

/// Fill default advanced-publisher delete options.
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete_options_default(
    this_: *mut ze_advanced_publisher_delete_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), ADVANCED_PUBLISHER_DELETE_DEFAULTS) };
}

/// The defaults [`ze_advanced_publisher_delete_options_default`] writes: a null timestamp.
const ADVANCED_PUBLISHER_DELETE_DEFAULTS: Defaults =
    defaults!(ze_advanced_publisher_delete_options_t);

/// Owned advanced publisher (zenoh-c `ze_owned_advanced_publisher_t`,
/// `zenoh_opaque.h:933-935`). Handle in slot 0, zero-padded to upstream's size.
#[repr(C)]
pub struct ze_owned_advanced_publisher_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; ADV_PUB_SIZE - std::mem::size_of::<Handle>()],
}

/// Loaned advanced publisher — the same layout, so `loan` is a pointer cast.
#[repr(C)]
pub struct ze_loaned_advanced_publisher_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; ADV_PUB_SIZE - std::mem::size_of::<Handle>()],
}

/// Moved advanced publisher (zenoh-c `ze_moved_advanced_publisher_t`).
#[repr(C)]
pub struct ze_moved_advanced_publisher_t {
    pub(crate) _this: ze_owned_advanced_publisher_t,
}

crate::abi::owned_type!(handle ze_owned_advanced_publisher_t, ze_moved_advanced_publisher_t);

impl ze_owned_advanced_publisher_t {
    /// The gravestone value: a null handle and zeroed padding.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; ADV_PUB_SIZE - std::mem::size_of::<Handle>()],
        }
    }
}

/// Behind a `ze_owned_advanced_publisher_t` handle: the publisher, on this
/// session or node. Dropping it retracts its entities in the order the reference
/// library does, so an implicit `z_drop` and an explicit
/// `ze_undeclare_advanced_publisher` take the identical path.
struct AdvPubState {
    /// What the matching listeners declared in the background on this publisher stand on, let go of
    /// before it.
    matching: crate::matching::MatchingFilter,
    publisher: crate::advanced_plane::SessionPublisher,
    /// What its session answers a sample its link failed (`send-without-link`), read as it is
    /// declared: a put of it is made without the session's handle.
    unsent: SendWithoutLink,
    /// The identity of the session the publisher is declared on, which its samples and its token
    /// name.
    zid: [u8; 16],
    /// The key this publisher was declared under, lent where the publisher's block keeps it, so
    /// [`ze_advanced_publisher_keyexpr`] can answer.
    keyexpr: crate::abi::z_loaned_keyexpr_t,
}

impl AdvPubState {
    /// The publisher's entity id.
    fn eid(&self) -> u32 {
        self.publisher.eid()
    }
}

/// Read the state behind a loaned advanced publisher.
///
/// # Safety
/// `this_` must be null, or a valid loaned advanced publisher whose handle slot
/// holds a live `AdvPubState` pointer.
unsafe fn adv_pub_state<'a>(
    this_: *const ze_loaned_advanced_publisher_t,
) -> Option<&'a AdvPubState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `Box<AdvPubState>` this crate leaked.
    Some(unsafe { &*(handle as *const AdvPubState) })
}

/// R311y568 — what an advanced publisher's matching is read from, for
/// [`crate::matching`]'s three advanced entry points.
///
/// A getter rather than making [`AdvPubState`] visible: the matching plane needs
/// exactly these facts, and exposing the state would let it reach the
/// registry id, which is the field whose misuse would double-undeclare.
///
/// # Safety
/// As [`adv_pub_state`].
pub(crate) unsafe fn adv_pub_match_host(
    this_: *const ze_loaned_advanced_publisher_t,
) -> Option<AdvMatchHost> {
    // SAFETY: the caller's contract, delegated.
    let state = unsafe { adv_pub_state(this_) }?;
    Some(state.publisher.match_host())
}

/// [`adv_pub_match_host`], and what the publisher's background listeners stand on.
///
/// # Safety
/// As [`adv_pub_state`].
pub(crate) unsafe fn adv_pub_matching<'a>(
    this_: *const ze_loaned_advanced_publisher_t,
) -> Option<(AdvMatchHost, &'a crate::matching::MatchingFilter)> {
    // SAFETY: the caller's contract, delegated.
    let state = unsafe { adv_pub_state(this_) }?;
    Some((state.publisher.match_host(), &state.matching))
}

/// What an advanced publisher's matching reads: the session's engine and the write filter of the
/// plain publisher the advanced one sends through, which counts its subscribers.
pub(crate) struct AdvMatchHost {
    pub(crate) engine: EngineHold,
    pub(crate) keyexpr: String,
    /// Where the publisher sends.
    pub(crate) destination: wz_session_core::locality::Locality,
    /// `None` for a publisher that asks nobody.
    pub(crate) filter: Option<wz_capi_port::FilterId>,
}

impl AdvMatchHost {
    /// What the advanced publisher's matching is asked of: the subscribers of its key where it
    /// sends, as the plain publisher it sends through counts them.
    pub(crate) fn subject(&self) -> crate::matching::MatchSubject<'_> {
        crate::matching::MatchSubject {
            engine: self.engine.clone(),
            plane: wz_capi_port::FilterPlane::Subscribers,
            key: &self.keyexpr,
            locality: self.destination,
            #[cfg(feature = "os-host")]
            filter: self.filter,
        }
    }
}

/// What a program's `ze_advanced_publisher_options_t` states of its publisher: the wz options, and
/// the encoding a put that states none carries. The moved encoding is taken out of `options`
/// whatever the rest reads. `Z_EINVAL` for a value of an enum field the enum does not name.
///
/// # Safety
/// `options` must be null or a valid options struct whose moved encoding is null or valid.
unsafe fn taken_publisher_options(
    options: *mut ze_advanced_publisher_options_t,
) -> Result<(AdvancedPublisherOptions, Option<EncodingHint>), ZResult> {
    let plain = match options.is_null() {
        true => std::ptr::null_mut(),
        // SAFETY: the caller's contract: a field of a live struct.
        false => unsafe { &raw mut (*options).publisher_options },
    };
    // The plain publisher's own reading of its options, which takes the encoding.
    // SAFETY: the caller's contract.
    let plain = unsafe { crate::publisher::resolve_publisher_options(plain) }?;
    // SAFETY: the caller's contract.
    let mut stated = unsafe { advanced_publisher_options(options) }?;
    let levels = QosLevels::of_options(&plain);
    stated.allowed_destination = levels.destination;
    stated.reliability = levels.reliability;
    stated.priority = levels.priority;
    stated.congestion_control = levels.congestion_control;
    stated.express = levels.is_express;
    Ok((stated, plain.encoding.map(PublishEncoding::into_hint)))
}

/// The wz options one C `ze_advanced_publisher_options_t` maps to beside its plain ones
/// ([`taken_publisher_options`]). `Z_EINVAL` for a value of an enum field the enum does not name,
/// and for a heartbeat of no period, which would beacon in a tight loop; `Z_EGENERIC` for a cache
/// of no samples, as zenoh-c answers one, whose cache refuses to be made
/// (`zenoh-ext/src/advanced_cache.rs` @ `.map_err(|_| zerror!("max_samples must not be zero"))?;`).
///
/// `sample_miss_detection.is_enabled` selects the SEQUENCING mode, which is the
/// one mapping worth stating: sequence numbers are what let a subscriber notice
/// a gap at all, so enabling detection while leaving the sequencing at timestamp
/// would build a publisher whose subscribers can never miss anything.
///
/// # Safety
/// `options` must be null or a valid options struct.
unsafe fn advanced_publisher_options(
    options: *const ze_advanced_publisher_options_t,
) -> Result<AdvancedPublisherOptions, ZResult> {
    let mut out = AdvancedPublisherOptions::default();
    // Upstream's own default has cache + miss detection + detection all OFF, so
    // a NULL options pointer must not inherit wz's richer `Default`.
    out.cache = None;
    // R2485 — the sequencing a declaration ENDS UP with is chosen by the two
    // switches below, in upstream's own precedence, and NONE is what a publisher
    // with neither gets. zenoh-pico spells the whole rule in one place
    // (`vendor/zenoh-pico/src/api/advanced_publisher.c` @ `pub->_val._sequencing =
    // _ZE_ADVANCED_PUBLISHER_SEQUENCING_NONE;`, the else of a
    // miss-detection / cache / else chain) and zenoh-ext reaches the same values
    // by promotion from a `Sequencing::None` builder default. wz used to seed
    // `Timestamp` here, which was invisible only because nothing consulted the
    // difference: `Timestamp` and `None` both render the `uhlc` discriminator
    // and both mint no seqnum. R2485's declare-time HLC precondition consults it.
    out.sequencing = Sequencing::None;
    out.publisher_detection = false;
    out.sample_miss_detection = MissDetectionConfig::default();
    if options.is_null() {
        return Ok(out);
    }
    // SAFETY: the caller's contract, for every read below.
    unsafe {
        if (*options).cache.is_enabled {
            // R2596 — the three reply-QoS fields are READ now. This struct has
            // declared `congestion_control`, `priority` and `is_express` since
            // it was written (upstream's `ze_advanced_publisher_cache_options_t`
            // carries them), and wz mapped only `max_samples`: a C program
            // could set them and nothing in the tree would read them, which is
            // the "written by a caller and read by nobody" shape this
            // workspace refuses by name.
            let max_samples = (*options).cache.max_samples;
            if max_samples == 0 {
                return Err(Z_EGENERIC);
            }
            out.cache = Some(CacheConfig {
                max_samples,
                replies_config: RepliesConfig {
                    priority: crate::publisher::priority_of((*options).cache.priority)?,
                    congestion_control: crate::publisher::congestion_of(
                        (*options).cache.congestion_control,
                    )?,
                    is_express: (*options).cache.is_express,
                },
            });
        }
        if (*options).sample_miss_detection.is_enabled {
            out.sequencing = Sequencing::SequenceNumber;
            let period_ms = (*options).sample_miss_detection.heartbeat_period_ms;
            let period = Duration::from_millis(period_ms);
            let detection = MissDetectionConfig::default();
            out.sample_miss_detection = match (*options).sample_miss_detection.heartbeat_mode {
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE => detection,
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC if period_ms != 0 => {
                    detection.heartbeat(period)
                }
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC if period_ms != 0 => {
                    detection.sporadic_heartbeat(period)
                }
                _ => return Err(Z_EINVAL),
            };
        } else if (*options).cache.is_enabled {
            // R2485 — a cache WITHOUT miss detection selects Timestamp, which is
            // the middle arm of upstream's chain: zenoh-ext promotes a `None`
            // builder there —
            // `zenoh-ext/src/advanced_publisher.rs`
            // @ `pub fn cache(mut self, config: CacheConfig) -> Self {`
            // — and zenoh-pico writes the same value in its own else-if. Miss
            // detection WINS over it in both, which is why this is an `else if`
            // and not a second `if`.
            out.sequencing = Sequencing::Timestamp;
        }
        out.publisher_detection = (*options).publisher_detection;
        out.publisher_detection_metadata =
            match keyexpr_str((*options).publisher_detection_metadata) {
                Some(meta) => Some(heap_text_copy(meta).ok_or(Z_EUNAVAILABLE)?),
                None => None,
            };
    }
    Ok(out)
}

/// Declare an advanced publisher (zenoh-c `ze_declare_advanced_publisher`,
/// `zenoh_commons.h:6011-6014`).
///
/// # Safety
/// `session` must be a valid loaned session; `publisher` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `options` must be null or
/// a valid options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_advanced_publisher(
    session: *const z_loaned_session_t,
    publisher: *mut ze_owned_advanced_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut ze_advanced_publisher_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    guarded(|| unsafe {
        declare_advanced_publisher(session, publisher, key_expr, options, Ok(None))
    })
}

/// What an advanced publisher's declaration states beside upstream's options
/// ([`wz_capi_c_declare_advanced_publisher_ext`]), sized by the program (`crate::sized`): all
/// zero states nothing.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct wz_capi_c_advanced_publisher_ext_t {
    /// The size of this struct the program was compiled with.
    pub struct_size: usize,
    /// Above 0: each link that comes up after the declaration takes none of the publisher's puts
    /// until its cache's queryable has returned from a query that came over it, or this many
    /// milliseconds have passed since it came up (`link-history-gate`). 0 gates nothing.
    pub link_history_ms: u32,
    /// Zero; anything else is `WZ_CAPI_C_E_UNSUPPORTED`.
    pub reserved: [u8; 4],
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all zero is a valid value that states nothing.
unsafe impl SizedIn for wz_capi_c_advanced_publisher_ext_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// `ze_declare_advanced_publisher`, stating more than its options do (`ext`, null for nothing).
/// With `link_history_ms` above 0, each link that comes up after the declaration carries none of
/// the publisher's puts until the cache's queryable has returned from a query that came over it,
/// or `link_history_ms` has passed since it came up. The links that stand at the declaration are
/// not gated.
///
/// Every code `ze_declare_advanced_publisher` answers; `Z_EINVAL` for an `ext` whose
/// `struct_size` is short of the struct, or a gate asked of options that enable no cache;
/// `WZ_CAPI_C_E_UNSUPPORTED` for a longer `ext` with a member this build lacks, a reserved byte
/// set, a gate asked of a build without `link-history-gate`, or a gate the session's engine does
/// not keep; `Z_EUNAVAILABLE` for a gate past the session's table of gated publishers. A refused declaration leaves `publisher` in its gravestone state.
///
/// # Safety
/// As `ze_declare_advanced_publisher`'s; `ext` is null or holds its `struct_size` readable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_declare_advanced_publisher_ext(
    session: *const z_loaned_session_t,
    publisher: *mut ze_owned_advanced_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut ze_advanced_publisher_options_t,
    ext: *const wz_capi_c_advanced_publisher_ext_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        unsafe {
            let link_history = link_history_of(ext);
            declare_advanced_publisher(session, publisher, key_expr, options, link_history)
        }
    })
}

/// The wait of each new link's gate `ext` states, `None` for none or a null `ext`: refused as
/// `crate::sized::read_in` refuses the struct, and with `WZ_CAPI_C_E_UNSUPPORTED` for a reserved
/// byte set or, in a build without `link-history-gate`, a wait stated.
///
/// # Safety
/// `ext` is null or holds its `struct_size` readable bytes.
unsafe fn link_history_of(
    ext: *const wz_capi_c_advanced_publisher_ext_t,
) -> Result<Option<NonZeroU32>, ZResult> {
    if ext.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's.
    let ext = unsafe { read_in(ext) }?;
    if ext.reserved != [0; 4] {
        return Err(WZ_CAPI_C_E_UNSUPPORTED);
    }
    let wait = NonZeroU32::new(ext.link_history_ms);
    if wait.is_some() && cfg!(not(feature = "link-history-gate")) {
        return Err(WZ_CAPI_C_E_UNSUPPORTED);
    }
    Ok(wait)
}

/// The code a refused declaration answers: upstream's `Z_EGENERIC` for each refusal of its own,
/// as its `ze_declare_advanced_publisher` answers any construction error (MEASURED, R3064); and
/// for a gate of each new link the facts the pico ABI's door answers, in this ABI's codes:
/// `Z_EINVAL` for a gate with no cache, `WZ_CAPI_C_E_UNSUPPORTED` for an engine that keeps no
/// such gate, `Z_EUNAVAILABLE` for a session with no room for one more.
#[cfg(feature = "link-history-gate")]
fn declaration_refused(error: &AdvancedPublisherError) -> ZResult {
    match error {
        AdvancedPublisherError::LinkGateWithoutCache => Z_EINVAL,
        AdvancedPublisherError::LinkGate(Refusal::NotHonoured(_) | Refusal::NotBuilt) => {
            WZ_CAPI_C_E_UNSUPPORTED
        }
        AdvancedPublisherError::LinkGate(Refusal::TableFull | Refusal::NoRoom) => Z_EUNAVAILABLE,
        _ => Z_EGENERIC,
    }
}

/// The code a refused declaration answers: upstream's `Z_EGENERIC` for each, as its
/// `ze_declare_advanced_publisher` answers any construction error (MEASURED, R3064).
#[cfg(not(feature = "link-history-gate"))]
fn declaration_refused(_error: &AdvancedPublisherError) -> ZResult {
    Z_EGENERIC
}

/// The body of [`ze_declare_advanced_publisher`] and [`wz_capi_c_declare_advanced_publisher_ext`]:
/// each link that comes up after the declaration gated on the cache for at most `link_history`
/// milliseconds, `None` for no gate, or the code its statement is refused by. The encoding moved
/// in `options` is taken on every path, as upstream's plain publisher takes it.
///
/// # Safety
/// As `ze_declare_advanced_publisher`'s.
unsafe fn declare_advanced_publisher(
    session: *const z_loaned_session_t,
    publisher: *mut ze_owned_advanced_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut ze_advanced_publisher_options_t,
    link_history: Result<Option<NonZeroU32>, ZResult>,
) -> ZResult {
    // SAFETY: the caller's contract for `options`.
    let stated = unsafe { taken_publisher_options(options) };
    if publisher.is_null() {
        return Z_ENULL;
    }
    // The gravestone contract, written before any fallible work.
    // SAFETY: the caller's contract.
    unsafe { *publisher = ze_owned_advanced_publisher_t::null_value() };
    let link_history = match link_history {
        Ok(link_history) => link_history,
        Err(refusal) => return refusal,
    };

    // SAFETY: the caller's contract for both handles.
    let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
        keyexpr_str(key_expr)
    }) else {
        return Z_ENULL;
    };
    let (opts, encoding) = match stated {
        Ok(stated) => stated,
        Err(refusal) => return refusal,
    };
    // The key's copy and the place the publisher's state stands on are taken first, so a heap
    // with no room for either refuses while nothing is declared.
    let (Some(ke), Ok(place)) = (
        heap_text_copy(ke),
        heap_box(MaybeUninit::<AdvPubState>::uninit),
    ) else {
        return Z_EUNAVAILABLE;
    };
    // A build without the gate refused a stated wait before this, so it has none to hand on.
    #[cfg(feature = "link-history-gate")]
    let opts = {
        let mut opts = opts;
        opts.link_history = link_history;
        opts
    };
    #[cfg(not(feature = "link-history-gate"))]
    let _ = link_history;
    // The publisher's source identity is the zid its session's handshake carries. A
    // declaration the session refuses is refused with upstream's code
    // (`declaration_refused`, which answers a refused link gate by its own codes): its
    // `ze_declare_advanced_publisher` answers any construction error `Z_EGENERIC`.
    let zid = wz_capi_port::SessionApi::session_zid(held.engine_ref());
    let plane = crate::advanced_plane::CPlane::new(held.engine());
    let advanced = match crate::advanced_plane::SessionPublisher::declare(plane, ke, opts, zid) {
        Ok(advanced) => advanced.carrying(encoding),
        Err(error) => return declaration_refused(&error),
    };
    // The block keeps its key in a buffer of its own, which stays where it is while the block
    // moves and goes with it.
    let keyexpr = crate::abi::z_loaned_keyexpr_t::alias(advanced.keyexpr());
    let state = Box::write(
        place,
        AdvPubState {
            matching: crate::matching::MatchingFilter::new(),
            publisher: advanced,
            unsent: held.unsent(),
            zid: held.zid(),
            keyexpr,
        },
    );
    // SAFETY: `publisher` was checked non-null above.
    unsafe { (*publisher).handle = Box::into_raw(state) as Handle };
    Z_OK
}

/// Publish through an advanced publisher (zenoh-c
/// `ze_advanced_publisher_put`, `zenoh_commons.h:5799-5801`).
///
/// The payload — and the encoding and the attachment inside `options` — are
/// CONSUMED on every path, as upstream specifies, so an error return still
/// invalidates the caller's values rather than leaving them a double-free.
/// The sample is sent and kept with them and with the timestamp `options` state,
/// the publisher's own stamp where they state none, as zenoh-ext's builder takes it
/// (`zenoh-ext/src/advanced_publisher.rs` @
/// `builder: self.builder.timestamp(timestamp),`). A put that states no encoding carries the one
/// the declaration stated, as zenoh-ext's does, made through a plain publisher declared with it
/// (same file, `let mut builder = self.publisher.put(payload);`). The source info is the
/// publisher's number, which its subscribers order and recover by, and no caller's.
///
/// # Safety
/// `this_` must be null or a valid loaned advanced publisher; `payload` must be
/// a valid moved bytes; `options` must be null or a valid options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_put(
    this_: *const ze_loaned_advanced_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *mut ze_advanced_publisher_put_options_t,
) -> ZResult {
    guarded(|| {
        // Taken FIRST and unconditionally — see the doc note.
        // R3063 -- as an OUTBOUND payload: a chunk of shared memory stays a chunk until each face
        // sends it, and goes out as the descriptor to a peer that negotiated shared memory.
        // SAFETY: the caller's contract.
        let buf = unsafe { take_outbound(payload) };
        // SAFETY: the caller's contract, delegated.
        let taken = unsafe { TakenPut::of(options) };
        // SAFETY: the caller's contract.
        let (Some(state), Some(buf)) = (unsafe { adv_pub_state(this_) }, buf) else {
            return Z_ENULL;
        };
        let stated = taken.lent();
        let sent = match buf {
            Outbound::Bytes(bytes) => state.publisher.put_with(&bytes, stated),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            Outbound::Chunk(chunk) => {
                // The chunk, and not a copy of it: a face that negotiated shared memory is sent
                // the descriptor, and the cache holds the chunk so a recovery reply replays it
                // as shared memory.
                let chunk: Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk> = chunk;
                state.publisher.put_shm_with(&chunk, stated)
            }
        };
        advanced_put_code(sent, state.unsent)
    })
}

/// What the options of a put state, held by the door for as long as the put runs, which reads it
/// here ([`Self::lent`]) and copies none of its bytes.
#[derive(Default)]
struct TakenPut {
    encoding: Option<EncodingHint>,
    attachment: Option<Payload>,
    timestamp: Option<TimestampHint>,
}

impl TakenPut {
    /// What `options` state of a put: the encoding and the attachment are taken out of them, the
    /// timestamp read where the program keeps it.
    ///
    /// # Safety
    /// `options` must be null or a valid put-options struct whose `encoding` and `attachment` are
    /// null or valid moved values and whose `timestamp` is null or a live one.
    unsafe fn of(options: *mut ze_advanced_publisher_put_options_t) -> Self {
        if options.is_null() {
            return Self::default();
        }
        // SAFETY: the caller's contract, for the three.
        unsafe {
            let put = &mut (*options).put_options;
            Self {
                encoding: crate::encoding::take_stated_encoding(&mut put.encoding),
                attachment: take_payload(put.attachment),
                timestamp: crate::timestamp::timestamp_hint(put.timestamp),
            }
        }
    }

    /// The put's options, which read each of the three where this holds it.
    fn lent(&self) -> AdvancedPutOptions<'_> {
        AdvancedPutOptions::lent(
            self.encoding.as_ref().map(EncodingHint::view),
            self.attachment.as_deref(),
            self.timestamp.as_ref(),
        )
    }
}

/// What `ze_advanced_publisher_put` answers for what the publisher did with the sample, `unsent`
/// being what its session answers one its link failed.
///
/// A sample the engine refused is answered as a put of a plain publisher is, as zenoh-c answers
/// both by what its session told them (`zenoh-c/src/advanced_publisher.rs` @
/// `Err(e) if e.downcast_ref::<SessionClosedError>().is_some() => result::Z_ESESSION_CLOSED,`). One
/// the publisher made none of is a put that failed: the `trusted-only` policy withheld an untrusted
/// clock's stamp, the session has no time left, or the cache no room.
fn advanced_put_code(sent: Result<usize, SampleRefused>, unsent: SendWithoutLink) -> ZResult {
    match sent {
        Ok(_) => Z_OK,
        Err(SampleRefused::Unsent(why)) => publish_refusal(why, unsent),
        Err(SampleRefused::Unmade) => Z_EGENERIC,
    }
}

/// Zero an owned advanced publisher (zenoh-c
/// `ze_internal_advanced_publisher_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_advanced_publisher_null(
    this_: *mut ze_owned_advanced_publisher_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = ze_owned_advanced_publisher_t::null_value() };
    }
}

// --- R311y568: the advanced planes' identity + matching accessors -----------

/// This advanced publisher's GLOBAL ENTITY ID (zenoh-c
/// `ze_advanced_publisher_id`).
///
/// Through the shared `z_entity_global_id_t::for_entity_of` constructor, like the
/// four base-plane accessors.
///
/// # Safety
/// `publisher` must be null or a valid loaned advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_id(
    publisher: *const ze_loaned_advanced_publisher_t,
) -> z_entity_global_id_t {
    guard_val(z_entity_global_id_t::empty(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { adv_pub_state(publisher) } {
            // The identity the samples and the token name: the session's zid and the
            // publisher's entity id.
            Some(state) => z_entity_global_id_t {
                zid: z_id_t { id: state.zid },
                eid: state.eid(),
            },
            None => z_entity_global_id_t::empty(),
        }
    })
}

/// The keyexpr this advanced publisher was declared under (zenoh-c
/// `ze_advanced_publisher_keyexpr`).
///
/// # Safety
/// `publisher` must be null or a valid loaned advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_keyexpr(
    publisher: *const ze_loaned_advanced_publisher_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { adv_pub_state(publisher) } {
            Some(state) => crate::keyexpr::lent_key_at(&state.keyexpr, true),
            None => std::ptr::null(),
        }
    })
}

/// Publish a DELETE through an advanced publisher (zenoh-c
/// `ze_advanced_publisher_delete`).
///
/// The Del twin of [`ze_advanced_publisher_put`], routed through the SAME
/// registry entry so a Del and a Put from one advanced publisher carry the same
/// declared QoS and the same sequencing — the sample-miss detection a subscriber
/// runs counts both, which is why a Del must not bypass the counter.
///
/// The Del carries the timestamp `options` state, as a Put does, and the
/// publisher's own stamp where they state none.
///
/// # Safety
/// `this_` must be null or a valid loaned advanced publisher; `options` must be
/// null or a valid delete-options struct, whose timestamp is null or a live one.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete(
    this_: *const ze_loaned_advanced_publisher_t,
    options: *mut ze_advanced_publisher_delete_options_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        let Some(state) = (unsafe { adv_pub_state(this_) }) else {
            return Z_ENULL;
        };
        let timestamp = match options.is_null() {
            true => None,
            // SAFETY: the caller's contract, borrowed as a put's is.
            false => unsafe { crate::timestamp::timestamp_hint((*options).timestamp) },
        };
        let sent = state.publisher.delete_at(timestamp.as_ref());
        delete_code(advanced_put_code(sent, state.unsent))
    })
}

/// `true` iff the owned advanced publisher holds a live handle.
///
/// # Safety
/// `this_` must be null or a valid owned advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_advanced_publisher_check(
    this_: *const ze_owned_advanced_publisher_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Borrow an advanced publisher (zenoh-c `ze_advanced_publisher_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_loan(
    this_: *const ze_owned_advanced_publisher_t,
) -> *const ze_loaned_advanced_publisher_t {
    this_ as *const ze_loaned_advanced_publisher_t
}

/// Mutably borrow an advanced publisher (zenoh-c
/// `ze_advanced_publisher_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_loan_mut(
    this_: *mut ze_owned_advanced_publisher_t,
) -> *mut ze_loaned_advanced_publisher_t {
    this_ as *mut ze_loaned_advanced_publisher_t
}

/// Retract an advanced publisher (zenoh-c
/// `ze_undeclare_advanced_publisher`).
///
/// # Safety
/// `this_` must be null or a valid moved advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_undeclare_advanced_publisher(
    this_: *mut ze_moved_advanced_publisher_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<AdvPubState>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut AdvPubState))) };
        Z_OK
    })
}

/// Drop an advanced publisher (zenoh-c `ze_advanced_publisher_drop`) — what
/// `z_drop(z_move(pub))` dispatches to.
///
/// # Safety
/// `this_` must be null or a valid moved advanced publisher.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_drop(this_: *mut ze_moved_advanced_publisher_t) {
    crate::abi::owned_row!(
        drop ze_owned_advanced_publisher_t,
        ze_moved_advanced_publisher_t,
        ze_internal_advanced_publisher_null,
        ze_internal_advanced_publisher_check,
        ze_advanced_publisher_drop,
    );
    // SAFETY: the caller's contract, delegated — the slot is nulled there, so a
    // double drop is a no-op.
    let _ = unsafe { ze_undeclare_advanced_publisher(this_) };
}

// ---------------------------------------------------------------------------
// advanced subscriber
// ---------------------------------------------------------------------------

/// zenoh-c `ze_advanced_subscriber_history_options_t`
/// (`zenoh_commons.h:1163-1182`).
#[repr(C)]
pub struct ze_advanced_subscriber_history_options_t {
    /// Must be `true` to recover history at all.
    pub is_enabled: bool,
    /// Query late-joining publishers for their history too.
    pub detect_late_publishers: bool,
    /// Samples to query per resource; `0` = no limit.
    pub max_samples: usize,
    /// Maximum sample age to query, in MILLISECONDS; `0` = no limit.
    pub max_age_ms: u64,
}

/// zenoh-c `ze_advanced_subscriber_last_sample_miss_detection_options_t`
/// (`zenoh_commons.h:1189-1203`).
#[repr(C)]
pub struct ze_advanced_subscriber_last_sample_miss_detection_options_t {
    /// Must be `true` to detect a missing LAST sample.
    pub is_enabled: bool,
    /// Poll period for not-yet-received samples. `0` means "use the publisher's
    /// heartbeat instead", which is a trigger, not the absence of one.
    pub periodic_queries_period_ms: u64,
}

/// zenoh-c `ze_advanced_subscriber_recovery_options_t`
/// (`zenoh_commons.h:1210-1221`).
#[repr(C)]
pub struct ze_advanced_subscriber_recovery_options_t {
    /// Must be `true` to recover lost samples.
    pub is_enabled: bool,
    /// Last-sample-miss settings.
    pub last_sample_miss_detection: ze_advanced_subscriber_last_sample_miss_detection_options_t,
}

/// zenoh-c `ze_advanced_subscriber_options_t` (`zenoh_commons.h:1228-1256`).
#[repr(C)]
pub struct ze_advanced_subscriber_options_t {
    /// The base subscriber options — a real four-byte struct here, unlike the
    /// pico ABI's one-byte dummy. See the module note.
    pub subscriber_options: z_subscriber_options_t,
    /// History-recovery settings.
    pub history: ze_advanced_subscriber_history_options_t,
    /// Lost-sample-recovery settings.
    pub recovery: ze_advanced_subscriber_recovery_options_t,
    /// How long a history or recovery query waits with no answer, from the last one that came; `0` =
    /// use the default.
    pub query_timeout_ms: u64,
    /// Announce this subscriber through liveliness.
    pub subscriber_detection: bool,
    /// Optional metadata keyexpr appended to the liveliness token.
    pub subscriber_detection_metadata: *const z_loaned_keyexpr_t,
}

/// Fill default history options (zenoh-c
/// `ze_advanced_subscriber_history_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_history_options_default(
    this_: *mut ze_advanced_subscriber_history_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), HISTORY_DEFAULTS) };
}

/// What [`ze_advanced_subscriber_history_options_default`] writes: enabled, late publishers not
/// detected, no limit of samples or of age.
const HISTORY_SET: &[Preset] = &[preset!(
    ze_advanced_subscriber_history_options_t,
    is_enabled: bool = true
)];

/// The defaults [`ze_advanced_subscriber_history_options_default`] writes ([`HISTORY_SET`]).
const HISTORY_DEFAULTS: Defaults = defaults!(ze_advanced_subscriber_history_options_t, HISTORY_SET);

/// Fill default last-sample-miss-detection options (zenoh-c
/// `ze_advanced_subscriber_last_sample_miss_detection_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_last_sample_miss_detection_options_default(
    this_: *mut ze_advanced_subscriber_last_sample_miss_detection_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), LAST_SAMPLE_DEFAULTS) };
}

/// What [`ze_advanced_subscriber_last_sample_miss_detection_options_default`] writes: enabled,
/// no periodic queries.
const LAST_SAMPLE_SET: &[Preset] = &[preset!(
    ze_advanced_subscriber_last_sample_miss_detection_options_t,
    is_enabled: bool = true
)];

/// The defaults [`ze_advanced_subscriber_last_sample_miss_detection_options_default`] writes
/// ([`LAST_SAMPLE_SET`]).
const LAST_SAMPLE_DEFAULTS: Defaults = defaults!(
    ze_advanced_subscriber_last_sample_miss_detection_options_t,
    LAST_SAMPLE_SET
);

/// Fill default recovery options (zenoh-c
/// `ze_advanced_subscriber_recovery_options_default`).
///
/// The same fill-then-clear shape the publisher options use: the nested
/// last-sample block is defaulted ENABLED and then cleared, so a program that
/// calls the nested default directly (upstream's `z_advanced_sub.c:70` does)
/// gets the enabled form.
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_recovery_options_default(
    this_: *mut ze_advanced_subscriber_recovery_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), RECOVERY_DEFAULTS) };
}

/// What [`ze_advanced_subscriber_recovery_options_default`] writes over its last-sample block as
/// that block's own default writes it ([`LAST_SAMPLE_SET`]): enabled, the block disabled.
const RECOVERY_SET: &[Preset] = &[
    preset!(ze_advanced_subscriber_recovery_options_t, is_enabled: bool = true),
    preset!(
        ze_advanced_subscriber_recovery_options_t,
        last_sample_miss_detection.is_enabled: bool = false
    ),
];

/// The defaults [`ze_advanced_subscriber_recovery_options_default`] writes.
const RECOVERY_DEFAULTS: Defaults = defaults!(
    ze_advanced_subscriber_recovery_options_t,
    within[(
        core::mem::offset_of!(
            ze_advanced_subscriber_recovery_options_t,
            last_sample_miss_detection
        ),
        LAST_SAMPLE_SET
    )],
    RECOVERY_SET
);

/// Fill default advanced-subscriber options (zenoh-c
/// `ze_advanced_subscriber_options_default`, `zenoh_commons.h:5937`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_options_default(
    this_: *mut ze_advanced_subscriber_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), ADVANCED_SUBSCRIBER_DEFAULTS) };
}

/// The defaults [`ze_advanced_subscriber_options_default`] writes: each embedded block as its own
/// default writes it, the history and the recovery then disabled, the session's query timeout
/// (0), no detection of the subscriber and no metadata. The whole struct is written, the bytes
/// between its blocks too, as zenoh-c's typed write of it leaves them zero.
const ADVANCED_SUBSCRIBER_DEFAULTS: Defaults = defaults!(
    ze_advanced_subscriber_options_t,
    within [
        (core::mem::offset_of!(ze_advanced_subscriber_options_t, subscriber_options), SUBSCRIBER_SET),
        (core::mem::offset_of!(ze_advanced_subscriber_options_t, history), HISTORY_SET),
        (core::mem::offset_of!(ze_advanced_subscriber_options_t, recovery), RECOVERY_SET),
        (
            core::mem::offset_of!(ze_advanced_subscriber_options_t, recovery.last_sample_miss_detection),
            LAST_SAMPLE_SET
        ),
    ],
    &[
        preset!(ze_advanced_subscriber_options_t, history.is_enabled: bool = false),
        preset!(ze_advanced_subscriber_options_t, recovery.is_enabled: bool = false),
        preset!(ze_advanced_subscriber_options_t, recovery.last_sample_miss_detection.is_enabled: bool = false),
    ]
);

/// Owned advanced subscriber (zenoh-c `ze_owned_advanced_subscriber_t`,
/// `zenoh_opaque.h:950-952`).
#[repr(C)]
pub struct ze_owned_advanced_subscriber_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; ADV_SUB_SIZE - std::mem::size_of::<Handle>()],
}

/// Loaned advanced subscriber — the same layout.
#[repr(C)]
pub struct ze_loaned_advanced_subscriber_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; ADV_SUB_SIZE - std::mem::size_of::<Handle>()],
}

/// Moved advanced subscriber (zenoh-c `ze_moved_advanced_subscriber_t`).
#[repr(C)]
pub struct ze_moved_advanced_subscriber_t {
    pub(crate) _this: ze_owned_advanced_subscriber_t,
}

crate::abi::owned_type!(handle ze_owned_advanced_subscriber_t, ze_moved_advanced_subscriber_t);

impl ze_owned_advanced_subscriber_t {
    /// The gravestone value: a null handle and zeroed padding.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; ADV_SUB_SIZE - std::mem::size_of::<Handle>()],
        }
    }
}

/// The C miss listeners declared on one C advanced subscriber, shared with
/// every face's wz subscriber, which reports into it. See the module note.
type MissSlot = Shared<ListenerSet<CMissClosure>>;

/// Behind a `ze_owned_advanced_subscriber_t` handle.
struct AdvSubState {
    /// The engine the subscriber is declared on, the registry's or a node's, for what the
    /// subscriber's own host does not reach: the detection of publishers declares a liveliness
    /// subscriber beside it.
    engine: EngineHold,
    /// The subscriber the session's engine hosts. Dropping it retracts everything it declared, in the
    /// order the runtime's own subscriber does, so an implicit `z_drop` and an explicit
    /// `ze_undeclare_advanced_subscriber` take the identical path.
    subscriber: EngineSubscriber<EngineHold>,
    /// The miss listeners the C side declares AFTER declaring this — see the
    /// module note on ordering.
    miss: MissSlot,
    /// The key this subscriber was declared under, lent where the engine's record of its
    /// subscription keeps it, so [`ze_advanced_subscriber_keyexpr`] can answer.
    keyexpr: crate::abi::z_loaned_keyexpr_t,
}

/// Read the state behind a loaned advanced subscriber.
///
/// # Safety
/// `this_` must be null, or a valid loaned advanced subscriber whose handle slot
/// holds a live `AdvSubState` pointer.
unsafe fn adv_sub_state<'a>(
    this_: *const ze_loaned_advanced_subscriber_t,
) -> Option<&'a AdvSubState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `Box<AdvSubState>` this crate leaked.
    Some(unsafe { &*(handle as *const AdvSubState) })
}

/// The wz options one C `ze_advanced_subscriber_options_t` maps to, or `Z_EINVAL` for an
/// `allowed_origin` the enum does not name.
///
/// # Safety
/// `options` must be null or a valid options struct.
unsafe fn advanced_subscriber_options(
    options: *const ze_advanced_subscriber_options_t,
) -> Result<AdvancedSubscriberOptions, ZResult> {
    // One periodic job from the declaration is wz's (`advanced-periodic-at-declare`); without it,
    // zenoh's one job for each source, under zenoh's contract the default options carry.
    let mut out = AdvancedSubscriberOptions::default().with_periodic_jobs(
        if cfg!(feature = "advanced-periodic-at-declare") {
            PeriodicJobs::AtDeclare
        } else {
            PeriodicJobs::PerSource
        },
    );
    if options.is_null() {
        return Ok(out);
    }
    // SAFETY: the caller's contract, for every read below.
    unsafe {
        out.allowed_origin = crate::put::locality_of((*options).subscriber_options.allowed_origin)?;
        if (*options).recovery.is_enabled {
            let last = &(*options).recovery.last_sample_miss_detection;
            // R2617 — through the BUILDERS, because `RecoveryConfig`'s fields
            // are private now and the two triggers are mutually exclusive by
            // type. The branch below was ALREADY exclusive, so this is the same
            // decision expressed in a form that cannot express the other one:
            // assigning to a field of a value this crate already held was how
            // the pair stayed constructible from outside the defining crate.
            let recovery = if !last.is_enabled {
                RecoveryConfig::new()
            } else if last.periodic_queries_period_ms > 0 {
                RecoveryConfig::new()
                    .with_periodic_queries(Duration::from_millis(last.periodic_queries_period_ms))
            } else {
                // Upstream: "If set to 0, the last sample(s) miss detection
                // will be performed based on publisher's heartbeat" — which
                // is wz's `heartbeat` trigger, not "no trigger at all".
                RecoveryConfig::new().with_heartbeat()
            };
            out.recovery = Some(recovery);
        }
        if (*options).history.is_enabled {
            let history = &(*options).history;
            // `HistoryConfig` is `#[non_exhaustive]`, so it is built from its
            // default and narrowed — the shape that survives a new field.
            let mut cfg = HistoryConfig::default();
            cfg.sample_depth = (history.max_samples > 0).then_some(history.max_samples);
            // Upstream carries an age in MILLISECONDS, built into the `Duration`
            // the selector is written from without passing through seconds as `f64`.
            cfg.max_age = (history.max_age_ms > 0)
                .then(|| core::time::Duration::from_millis(history.max_age_ms));
            cfg.detect_late_publishers = history.detect_late_publishers;
            out.history = Some(cfg);
        }
        if (*options).query_timeout_ms > 0 {
            out.query_timeout = Duration::from_millis((*options).query_timeout_ms);
        }
        // R2815 — honoured. The two fields were declared (upstream declares
        // them) and read by nothing, so a C program asking to be detectable
        // got a subscriber that declared no token. It could not be mapped
        // while wz's detection needed a caller-supplied zid; it names the
        // token from the subscriber's own identity now.
        if (*options).subscriber_detection {
            let mut detection = SubscriberDetection::new();
            if let Some(meta) =
                crate::keyexpr::keyexpr_str((*options).subscriber_detection_metadata)
            {
                detection = detection.with_metadata(heap_text_copy(meta).ok_or(Z_EUNAVAILABLE)?);
            }
            out.subscriber_detection = Some(detection);
        }
    }
    Ok(out)
}

/// The subscriber's one miss callback: deliver one hole to every declared C miss listener.
///
/// A miss with no listener is silently dropped, which is upstream's behaviour
/// too: the listener is optional and the sample stream is unaffected by its
/// absence.
///
/// # Safety
/// `event` is a live [`MissEvent`], which begins as a `ze_miss_t` does (asserted below);
/// `context` is a set [`miss_callback`] holds.
unsafe extern "C" fn fire_miss(event: *const c_void, context: *mut c_void) {
    // SAFETY: the caller's.
    let listeners = unsafe { &*context.cast::<ListenerSet<CMissClosure>>() };
    // Called with the set UNLOCKED, so a listener that undeclares itself from
    // inside its own callback does not deadlock.
    listeners.for_each(|closure| {
        let Some(call) = closure.callback() else {
            return;
        };
        let ctx = closure.context();
        // SAFETY: `call` is the C callback and the event is valid for exactly
        // this call. An unwind out of it across `extern "C"` is UB and would
        // tear down the drive thread, so it is caught here.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            call(event.cast::<ze_miss_t>(), ctx);
        }));
    });
}

/// The subscriber's miss callback over `listeners`, which it holds a count of until the
/// subscriber lets it go. It takes no memory.
fn miss_callback(listeners: MissSlot) -> MissCallback {
    /// # Safety
    /// `context` is the count [`miss_callback`] handed over, given back once.
    unsafe extern "C" fn let_go(context: *mut c_void) {
        if let Some(listeners) = NonNull::new(context.cast::<ListenerSet<CMissClosure>>()) {
            // SAFETY: the caller's.
            drop(unsafe { MissSlot::from_raw(listeners) });
        }
    }
    let context = MissSlot::into_raw(listeners).as_ptr().cast();
    // SAFETY: the set is shared between threads and called with no lock held, so from any thread
    // and from inside itself; the count stands until `let_go`, which runs once, after the last
    // call.
    unsafe { MissCallback::raw(fire_miss, context, Some(let_go)) }
}

/// The subscriber's sample callback over `callback`, in a place of its own until the subscriber
/// lets it go; the refusal of a heap with no room for it lets `callback` go.
fn on_sample_over<F>(callback: F) -> Result<OnSample, CapacityFull<()>>
where
    F: Fn(&SampleRef<'_>) + Send + Sync + 'static,
{
    /// # Safety
    /// `context` is a live `F`.
    unsafe fn call<F: Fn(&SampleRef<'_>)>(context: *mut c_void, sample: Delivery<'_>) {
        // A delivery reads as `&SampleRef<'_>`, lent, held or walked, so this plane and the
        // plain subscriber's share one marshal.
        // SAFETY: the caller's.
        sample.with_view(unsafe { &*context.cast::<F>() });
    }
    let context = placed(callback)?;
    // SAFETY: the callback is `Send + Sync` and called through a shared borrow, so from any thread
    // and from inside itself; `let_go_placed` runs once, after the last call.
    Ok(unsafe { OnSample::lent(call::<F>, context, Some(let_go_placed::<F>)) })
}

/// Declare an advanced subscriber the C side never holds (zenoh-c
/// `ze_declare_background_advanced_subscriber`): it lives until the session is
/// closed. Consumes the moved sample closure on every path.
///
/// R311y568.
///
/// # Safety
/// `session` must be a valid loaned session; `key_expr` must be a valid loaned
/// keyexpr; `callback` must be a valid moved closure; `options` must be null or a
/// valid options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_background_advanced_subscriber(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST, as `crate::sub` documents.
        // SAFETY: the caller's contract.
        let Some(cclosure) = (unsafe { CClosure::take(callback) }) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_subscriber_state(session, key_expr, cclosure, options) } {
            Ok(state) => {
                // No handle is left, so nothing will retract what the subscriber declared: it
                // runs in the background, its entities standing until the session ends.
                state.subscriber.background();
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// Declare an advanced subscriber (zenoh-c `ze_declare_advanced_subscriber`,
/// `zenoh_commons.h:6029-6033`). Consumes the moved sample closure on every
/// path.
///
/// # Safety
/// `session` must be a valid loaned session; `subscriber` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `callback` must be a
/// valid moved closure; `options` must be null or a valid options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_advanced_subscriber(
    session: *const z_loaned_session_t,
    subscriber: *mut ze_owned_advanced_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST, as `crate::sub` documents.
        // SAFETY: the caller's contract.
        let taken = unsafe { CClosure::take(callback) };
        let (Some(cclosure), false) = (taken, subscriber.is_null()) else {
            return Z_ENULL;
        };
        // The gravestone contract, written before any fallible work.
        // SAFETY: the caller's contract.
        unsafe { *subscriber = ze_owned_advanced_subscriber_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_subscriber_state(session, key_expr, cclosure, options) } {
            Ok(boxed) => {
                // SAFETY: `subscriber` was checked non-null above.
                unsafe { (*subscriber).handle = Box::into_raw(boxed) as Handle };
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// What an advanced subscriber's two entry points, owned and background, both make: the
/// subscriber on the session's engine, and the state a handle to it stands on. `cclosure` is the
/// program's, let go of on a refusal.
///
/// # Safety
/// As [`ze_declare_advanced_subscriber`].
unsafe fn declare_subscriber_state(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    cclosure: CClosure,
    options: *mut ze_advanced_subscriber_options_t,
) -> Result<Box<AdvSubState>, ZResult> {
    // SAFETY: the caller's contract for both handles.
    let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
        keyexpr_str(key_expr)
    }) else {
        return Err(Z_ENULL);
    };
    // SAFETY: the caller's contract.
    let opts = unsafe { advanced_subscriber_options(options) }?;
    // Everything this ABI keeps of the subscriber is placed first, so a heap with no room for a
    // part of it refuses while nothing is declared.
    let (Ok(place), Ok(miss), Ok(on_sample)) = (
        heap_box(MaybeUninit::<AdvSubState>::uninit),
        MissSlot::try_boxed(ListenerSet::new()),
        on_sample_over(crate::sub::make_subscriber_callback(cclosure)),
    ) else {
        return Err(Z_EUNAVAILABLE);
    };
    // The session's engine, the registry's or a node's: a node's data plane hosts the
    // subscription, its face the liveliness, and the history and the recovery are queries of its
    // face.
    let engine = held.engine();
    let callbacks = Callbacks {
        on_sample,
        scope: None,
    };
    let subscriber = EngineSubscriber::declare_with(&engine, ke, opts, callbacks)
        .map_err(|refused| subscriber_refused(&refused))?;
    // The set stands in the subscriber's own table until the subscriber goes; a table just made has
    // a free row, so what refuses it is a session closed since.
    if subscriber
        .declare_miss_callback(miss_callback(miss.clone()))
        .is_err()
    {
        return Err(Z_EGENERIC);
    }
    let keyexpr = lent_subscriber_key(&subscriber);
    Ok(Box::write(
        place,
        AdvSubState {
            engine,
            subscriber,
            miss,
            keyexpr,
        },
    ))
}

/// The code of an advanced subscriber's refused declaration.
fn subscriber_refused(refused: &HostError) -> ZResult {
    match refused {
        // A bound that asks for nothing is the caller's, as upstream's own builder refuses it.
        HostError::HistoryBoundZero { .. } => Z_EINVAL,
        // The code this ABI gives every declaration whose id space is spent, or that the heap or
        // the session's tables have no room for.
        HostError::IdsExhausted
        | HostError::NoRoom
        | HostError::Declined(Refusal::NoEntityId | Refusal::NoRoom | Refusal::TableFull) => {
            Z_EUNAVAILABLE
        }
        _ => Z_EGENERIC,
    }
}

/// The key `subscriber` subscribes to, lent where the engine's record of its subscription keeps
/// it, which stays where it is while the subscription stands; the gravestone for none.
fn lent_subscriber_key(
    subscriber: &EngineSubscriber<EngineHold>,
) -> crate::abi::z_loaned_keyexpr_t {
    match subscriber.keyexpr() {
        "" => crate::abi::z_loaned_keyexpr_t::null_value(),
        key => crate::abi::z_loaned_keyexpr_t::alias(key),
    }
}

/// Zero an owned advanced subscriber (zenoh-c
/// `ze_internal_advanced_subscriber_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_advanced_subscriber_null(
    this_: *mut ze_owned_advanced_subscriber_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = ze_owned_advanced_subscriber_t::null_value() };
    }
}

/// `true` iff the owned advanced subscriber holds a live handle.
///
/// # Safety
/// `this_` must be null or a valid owned advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_advanced_subscriber_check(
    this_: *const ze_owned_advanced_subscriber_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// This advanced subscriber's GLOBAL ENTITY ID (zenoh-c
/// `ze_advanced_subscriber_id`).
///
/// # Safety
/// `subscriber` must be null or a valid loaned advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_id(
    subscriber: *const ze_loaned_advanced_subscriber_t,
) -> z_entity_global_id_t {
    guard_val(z_entity_global_id_t::empty(), || {
        // SAFETY: the caller's contract, delegated.
        // The identity the detection token names, which is the subscriber's own.
        match unsafe { adv_sub_state(subscriber) } {
            Some(state) => {
                let id = state.subscriber.id();
                let mut zid = [0u8; Z_ID_SIZE];
                let n = id.zid().len().min(zid.len());
                zid[..n].copy_from_slice(&id.zid()[..n]);
                z_entity_global_id_t {
                    zid: z_id_t { id: zid },
                    eid: id.eid(),
                }
            }
            None => z_entity_global_id_t::empty(),
        }
    })
}

/// The keyexpr this advanced subscriber was declared under (zenoh-c
/// `ze_advanced_subscriber_keyexpr`).
///
/// # Safety
/// `subscriber` must be null or a valid loaned advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_keyexpr(
    subscriber: *const ze_loaned_advanced_subscriber_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { adv_sub_state(subscriber) } {
            Some(state) => {
                crate::keyexpr::lent_key_at(&state.keyexpr, !state.subscriber.keyexpr().is_empty())
            }
            None => std::ptr::null(),
        }
    })
}

/// Subscribe to the PUBLISHER-DETECTION liveliness plane in the background
/// (zenoh-c `ze_advanced_subscriber_detect_publishers_background`).
///
/// An advanced publisher declared with `publisher_detection` announces itself
/// with a liveliness token under `<keyexpr>/@adv/pub/**`; this is the
/// subscription that observes those tokens coming and going, so a C program can
/// learn WHICH publishers it is tracking rather than only that a sample was
/// missed.
///
/// Routed through [`ze_advanced_subscriber_detect_publishers`] — the OWNED form
/// this crate already exports — into a LOCAL handle whose subscription is then left to the
/// session, the same background construction the rest of the crate uses. The subscription
/// therefore lives until the session is closed, which is upstream's contract for
/// a background declare.
///
/// # Safety
/// `subscriber` must be null or a valid loaned advanced subscriber; `callback`
/// must be a valid moved closure, consumed on every path; `options` must be null
/// or valid.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_detect_publishers_background(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut crate::liveliness::z_liveliness_subscriber_options_t,
) -> ZResult {
    let mut owned = z_owned_subscriber_t::null_value();
    // SAFETY: the caller's contract, delegated; the local is what the owned door wrote, handed on.
    unsafe {
        let code =
            ze_advanced_subscriber_detect_publishers(subscriber, &mut owned, callback, options);
        leave::<SubscriberState>(owned.handle);
        code
    }
}

/// Borrow an advanced subscriber (zenoh-c `ze_advanced_subscriber_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_loan(
    this_: *const ze_owned_advanced_subscriber_t,
) -> *const ze_loaned_advanced_subscriber_t {
    this_ as *const ze_loaned_advanced_subscriber_t
}

// R311y568 — REMOVED: ze_advanced_subscriber_loan_mut.
//
// Upstream declares no such function on EITHER arm (0 hits across every header
// in both oracles), so wz was exporting a `ze_`-prefixed symbol that is not part
// of the zenoh-c ABI. Nothing in the tree called it and no C program compiled
// against upstream's header could name it; what it did was make wz's exported
// surface a superset of the reference's, which is a different library wearing
// the same names. Found by the census's REVERSE direction, added the same round
// — the forward ratchet had been green over it since the plane landed.

/// Retract an advanced subscriber (zenoh-c
/// `ze_undeclare_advanced_subscriber`).
///
/// # Safety
/// `this_` must be null or a valid moved advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_undeclare_advanced_subscriber(
    this_: *mut ze_moved_advanced_subscriber_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<AdvSubState>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut AdvSubState))) };
        Z_OK
    })
}

/// Drop an advanced subscriber (zenoh-c `ze_advanced_subscriber_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_drop(this_: *mut ze_moved_advanced_subscriber_t) {
    crate::abi::owned_row!(
        drop ze_owned_advanced_subscriber_t,
        ze_moved_advanced_subscriber_t,
        ze_internal_advanced_subscriber_null,
        ze_internal_advanced_subscriber_check,
        ze_advanced_subscriber_drop,
    );
    // SAFETY: the caller's contract, delegated — the slot is nulled there.
    let _ = unsafe { ze_undeclare_advanced_subscriber(this_) };
}

// ---------------------------------------------------------------------------
// the sample-miss listener
// ---------------------------------------------------------------------------

/// Owned sample-miss listener (zenoh-c `ze_owned_sample_miss_listener_t`).
#[repr(C)]
pub struct ze_owned_sample_miss_listener_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; MISS_LISTENER_SIZE - std::mem::size_of::<Handle>()],
}

/// Loaned sample-miss listener — the same layout.
#[repr(C)]
pub struct ze_loaned_sample_miss_listener_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; MISS_LISTENER_SIZE - std::mem::size_of::<Handle>()],
}

/// Moved sample-miss listener.
#[repr(C)]
pub struct ze_moved_sample_miss_listener_t {
    pub(crate) _this: ze_owned_sample_miss_listener_t,
}

crate::abi::owned_type!(handle ze_owned_sample_miss_listener_t, ze_moved_sample_miss_listener_t);

impl ze_owned_sample_miss_listener_t {
    /// The gravestone value.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; MISS_LISTENER_SIZE - std::mem::size_of::<Handle>()],
        }
    }
}

/// Behind a `ze_owned_sample_miss_listener_t` handle: this listener's own entry
/// in its subscriber's set.
///
/// Removing it on drop is what makes `z_drop(z_move(listener))` stop the
/// notifications, and it is also what releases the last hold of the closure —
/// running the C `drop(context)`. It removes ONLY its own entry, so the other
/// listeners on the same subscriber keep hearing.
struct MissListenerState {
    slot: MissSlot,
    id: u64,
}

impl Drop for MissListenerState {
    fn drop(&mut self) {
        // `remove` hands the closure back rather than dropping it under the
        // set's lock, so the C `drop(context)` runs unlocked: a drop that
        // re-entered the subscriber would otherwise deadlock.
        let taken = self.slot.remove(self.id);
        drop(taken);
    }
}

/// Install a sample-miss listener (zenoh-c
/// `ze_advanced_subscriber_declare_sample_miss_listener`). Consumes the moved
/// closure on every path.
///
/// # Safety
/// `subscriber` must be null or a valid loaned advanced subscriber; `listener`
/// must be valid and writable; `callback` must be a valid moved miss closure.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_declare_sample_miss_listener(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    listener: *mut ze_owned_sample_miss_listener_t,
    callback: *mut ze_moved_closure_miss_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST.
        // SAFETY: the caller's contract.
        let taken = unsafe { CMissClosure::take(callback) };
        let (Some(cclosure), false) = (taken, listener.is_null()) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        unsafe { *listener = ze_owned_sample_miss_listener_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { adv_sub_state(subscriber) }) else {
            return Z_ENULL;
        };
        // The place the listener's state stands on is taken first, so a heap with no room for it
        // refuses while the closure is told of nothing.
        let Ok(place) = heap_box(MaybeUninit::<MissListenerState>::uninit) else {
            return Z_EUNAVAILABLE;
        };
        let Ok(id) = state.miss.insert(cclosure) else {
            return Z_EUNAVAILABLE;
        };
        let slot = state.miss.clone();
        let boxed = Box::write(place, MissListenerState { slot, id });
        // SAFETY: `listener` was checked non-null above.
        unsafe { (*listener).handle = Box::into_raw(boxed) as Handle };
        Z_OK
    })
}

/// Install a sample-miss listener the C side never holds (zenoh-c
/// `ze_advanced_subscriber_declare_background_sample_miss_listener`,
/// `zenoh_commons.h:5831-5832`) — it lives as long as the subscriber does.
///
/// The difference from the owned form is ownership, not behaviour: with no
/// listener handle in the C side's hands nothing can retract it, so the closure
/// is released when the subscriber's own state drops. That is exactly upstream's
/// "background" contract, and it is why this does NOT allocate a
/// `MissListenerState` — a state whose only job is to be dropped by a call
/// that cannot happen would be a leak dressed as a lifecycle.
///
/// # Safety
/// `subscriber` must be null or a valid loaned advanced subscriber; `callback`
/// must be a valid moved miss closure.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_declare_background_sample_miss_listener(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    callback: *mut ze_moved_closure_miss_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST, so an early return still runs the C
        // `drop(context)` exactly once.
        // SAFETY: the caller's contract.
        let Some(cclosure) = (unsafe { CMissClosure::take(callback) }) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { adv_sub_state(subscriber) }) else {
            return Z_ENULL;
        };
        // The id is not kept: no handle exists to remove it, which is what
        // "background" means.
        match state.miss.insert(cclosure) {
            Ok(_) => Z_OK,
            Err(CapacityFull(())) => Z_EUNAVAILABLE,
        }
    })
}

/// Zero an owned sample-miss listener.
///
/// # Safety
/// `this_` must be null or a valid, writable owned listener.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_sample_miss_listener_null(
    this_: *mut ze_owned_sample_miss_listener_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = ze_owned_sample_miss_listener_t::null_value() };
    }
}

/// `true` iff the listener holds a live handle.
///
/// # Safety
/// `this_` must be null or a valid owned listener.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_sample_miss_listener_check(
    this_: *const ze_owned_sample_miss_listener_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

// R311y568 — REMOVED: ze_sample_miss_listener_loan.
//
// Upstream declares no such function on EITHER arm (0 hits across every header
// in both oracles), so wz was exporting a `ze_`-prefixed symbol that is not part
// of the zenoh-c ABI. Nothing in the tree called it and no C program compiled
// against upstream's header could name it; what it did was make wz's exported
// surface a superset of the reference's, which is a different library wearing
// the same names. Found by the census's REVERSE direction, added the same round
// — the forward ratchet had been green over it since the plane landed.

/// Retract a sample-miss listener (zenoh-c
/// `ze_undeclare_sample_miss_listener`).
///
/// # Safety
/// `this_` must be null or a valid moved listener.
#[no_mangle]
pub unsafe extern "C" fn ze_undeclare_sample_miss_listener(
    this_: *mut ze_moved_sample_miss_listener_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<MissListenerState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut MissListenerState))
            })
        };
        Z_OK
    })
}

/// Drop a sample-miss listener (zenoh-c `ze_sample_miss_listener_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved listener.
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_drop(this_: *mut ze_moved_sample_miss_listener_t) {
    crate::abi::owned_row!(
        drop ze_owned_sample_miss_listener_t,
        ze_moved_sample_miss_listener_t,
        ze_internal_sample_miss_listener_null,
        ze_internal_sample_miss_listener_check,
        ze_sample_miss_listener_drop,
    );
    // SAFETY: the caller's contract, delegated — the slot is nulled there.
    let _ = unsafe { ze_undeclare_sample_miss_listener(this_) };
}

// ---------------------------------------------------------------------------
// publisher detection
// ---------------------------------------------------------------------------

/// Subscribe to the liveliness tokens of matching advanced PUBLISHERS (zenoh-c
/// `ze_advanced_subscriber_detect_publishers`).
///
/// The derived keyexpr is `<ke>/@adv/pub/**`, upstream's
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `.declare_subscriber(self.subscriber.key_expr() / KE_ADV_PREFIX / KE_PUB / KE_STARSTAR)`),
/// spelled by `wz_ext_pubsub::advanced_ke::publisher_detection_key`, the one
/// place every advanced subscriber of wz and the pico ABI derive it.
///
/// The handle handed back is an ordinary `z_owned_subscriber_t`, as upstream's
/// is: a C program drops it with the same `z_drop`.
///
/// # Safety
/// `subscriber` must be null or a valid loaned advanced subscriber;
/// `liveliness_subscriber` must be valid and writable; `callback` must be a
/// valid moved sample closure; `options` must be null or a valid liveliness
/// subscriber options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_detect_publishers(
    subscriber: *const ze_loaned_advanced_subscriber_t,
    liveliness_subscriber: *mut z_owned_subscriber_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut crate::liveliness::z_liveliness_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST.
        // SAFETY: the caller's contract.
        let taken = unsafe { CClosure::take(callback) };
        let (Some(cclosure), false) = (taken, liveliness_subscriber.is_null()) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        unsafe { *liveliness_subscriber = z_owned_subscriber_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { adv_sub_state(subscriber) }) else {
            return Z_ENULL;
        };
        let mut key = wz_ext_pubsub::advanced_ke::AdvKey::new();
        let Some(ke) = wz_ext_pubsub::advanced_ke::publisher_detection_key(
            state.subscriber.keyexpr(),
            &mut key,
        ) else {
            return Z_EGENERIC;
        };
        let history = if options.is_null() {
            false
        } else {
            // SAFETY: the caller's contract.
            unsafe { (*options).history }
        };
        // One declaration through the port, on the engine the advanced subscriber is declared
        // on, as the liveliness door declares one: the registry asks every face for the tokens,
        // a node's own face is told the tokens of the others. A refusal is upstream's code for a
        // detection that could not subscribe (`Z_EGENERIC`), but for a session whose entity ids
        // are spent, or a heap or a table with no room, which this ABI answers as it answers every
        // declaration it cannot hold.
        // Told of the key, as the liveliness door's subscriber is.
        let Ok(place) = StatePlace::take() else {
            return Z_EUNAVAILABLE;
        };
        let sink = crate::liveliness::liveliness_sink(cclosure);
        let row = match state.engine.declare_entity_on_wire(
            ke,
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(history, sink),
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::NoEntityId | Refusal::NoRoom | Refusal::TableFull) => {
                return Z_EUNAVAILABLE
            }
            Err(_) => return Z_EGENERIC,
        };
        let handle = place.handle(Declared {
            engine: state.engine.clone(),
            row,
        });
        // SAFETY: `liveliness_subscriber` was checked non-null above.
        unsafe { *liveliness_subscriber = z_owned_subscriber_t::from_handle(handle) };
        Z_OK
    })
}

// The self-consistency half of the layout contract, exactly as `crate::abi`
// documents: these catch a mistake in THIS file, and the C-compiler probe in
// Layer C1cc / C1ce catches the header moving underneath it.
const _: () = {
    use std::mem::{align_of, offset_of, size_of};
    assert!(size_of::<z_entity_global_id_t>() == 20);
    assert!(align_of::<z_entity_global_id_t>() == 4);
    assert!(size_of::<ze_miss_t>() == 24);
    assert!(align_of::<ze_miss_t>() == 4);
    // A listener is handed the subscriber's own event (`fire_miss`).
    assert!(size_of::<ze_miss_t>() <= size_of::<MissEvent>());
    assert!(align_of::<ze_miss_t>() <= align_of::<MissEvent>());
    assert!(offset_of!(ze_miss_t, source) == 0);
    assert!(offset_of!(z_entity_global_id_t, zid) == 0);
    assert!(offset_of!(z_entity_global_id_t, eid) == 16);
    assert!(offset_of!(ze_miss_t, nb) == 20);
    assert!(size_of::<ze_owned_closure_miss_t>() == 24);
    assert!(size_of::<ze_owned_advanced_publisher_t>() == ADV_PUB_SIZE);
    assert!(align_of::<ze_owned_advanced_publisher_t>() == 8);
    assert!(size_of::<ze_moved_advanced_publisher_t>() == ADV_PUB_SIZE);
    assert!(size_of::<ze_owned_advanced_subscriber_t>() == ADV_SUB_SIZE);
    assert!(align_of::<ze_owned_advanced_subscriber_t>() == 8);
    assert!(size_of::<ze_moved_advanced_subscriber_t>() == ADV_SUB_SIZE);
    assert!(size_of::<ze_owned_sample_miss_listener_t>() == MISS_LISTENER_SIZE);
    assert!(align_of::<ze_owned_sample_miss_listener_t>() == 8);
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The publisher-detection keyexpr is derived where every advanced subscriber derives it, and
    /// not spelled again in this file: a second spelling is a second place the namespace can move.
    /// The needle is assembled, so this test's own text is not a spelling of it.
    #[test]
    fn the_publisher_detection_keyexpr_is_not_spelled_here() {
        let spelling = concat!("@adv/pub/", "**\"");
        assert!(
            !include_str!("advanced.rs").contains(spelling),
            "the C ABI spells the publisher-detection keyexpr instead of deriving it"
        );
        assert_eq!(
            wz_ext_pubsub::advanced_ke::publisher_detection_ke("demo/x"),
            concat!("demo/x/@adv/pub/", "**")
        );
    }

    /// A sample the publisher made none of is an error to the C caller, and one the engine refused
    /// is answered as a plain publisher's put it refused so is: a congestion drop as sent, an expiry,
    /// a sample too large and a closed session as errors, and a lost link as the session states.
    /// Turned red by any refusal of the engine's answered `Z_OK` on its own.
    #[test]
    fn a_sample_not_sent_is_answered_as_a_plain_publishers_put() {
        use wz_capi_port::FanoutError;
        use wz_session_core::policy::SendWithoutLink::{Accept, Refuse};

        for unsent in [Accept, Refuse] {
            assert_eq!(advanced_put_code(Ok(3), unsent), Z_OK);
            assert_eq!(advanced_put_code(Ok(0), unsent), Z_OK);
            assert_eq!(
                advanced_put_code(Err(SampleRefused::Unmade), unsent),
                Z_EGENERIC
            );
            for (why, told) in [
                (FanoutError::HeldConduit, Z_OK),
                (FanoutError::Expired, Z_EGENERIC),
                (
                    FanoutError::ExceedsCapacity,
                    crate::result::WZ_CAPI_C_E_VALUE_TOO_LARGE,
                ),
                (FanoutError::SessionClosed, crate::result::Z_ESESSION_CLOSED),
            ] {
                assert_eq!(
                    advanced_put_code(Err(SampleRefused::Unsent(why)), unsent),
                    told,
                    "{why:?}"
                );
            }
            assert_eq!(
                advanced_put_code(Err(SampleRefused::Unsent(FanoutError::LinkLost)), unsent),
                if unsent.refuses_unlinked() {
                    Z_EGENERIC
                } else {
                    Z_OK
                },
                "{unsent:?}"
            );
        }
    }

    /// The statement beside the options reads its wait, and refuses what this build lacks: a
    /// reserved byte set, and a wait stated in a build without `link-history-gate`; a null one and
    /// one of zeros state nothing, and one short of the struct is refused as the size rule
    /// refuses it. Turned red by the reserved bytes not read, or a wait taken by a build that
    /// keeps no gate.
    #[test]
    fn the_publisher_ext_reads_its_wait_and_refuses_what_this_build_lacks() {
        let ext = |link_history_ms, reserved| wz_capi_c_advanced_publisher_ext_t {
            struct_size: core::mem::size_of::<wz_capi_c_advanced_publisher_ext_t>(),
            link_history_ms,
            reserved,
        };
        // SAFETY: each pointer is null or a local of this test's, readable for its size.
        unsafe {
            assert_eq!(link_history_of(std::ptr::null()), Ok(None));
            assert_eq!(link_history_of(&ext(0, [0; 4])), Ok(None));
            let stated = link_history_of(&ext(500, [0; 4]));
            if cfg!(feature = "link-history-gate") {
                assert_eq!(stated, Ok(NonZeroU32::new(500)));
            } else {
                assert_eq!(stated, Err(WZ_CAPI_C_E_UNSUPPORTED));
            }
            assert_eq!(
                link_history_of(&ext(0, [0, 1, 0, 0])),
                Err(WZ_CAPI_C_E_UNSUPPORTED)
            );
            let short = wz_capi_c_advanced_publisher_ext_t {
                struct_size: core::mem::size_of::<usize>(),
                ..ext(500, [0; 4])
            };
            assert_eq!(link_history_of(&short), Err(Z_EINVAL));
        }
    }

    /// The gate of each link that comes up after an advanced publisher's declaration
    /// (`link-history-gate`): the wait read, the codes of its refusals, and the door on a session of
    /// each engine.
    #[cfg(feature = "link-history-gate")]
    mod link_gates {
        use super::*;

        /// A build with the gate reads the wait stated. Turned red by a wait refused, or read as
        /// another number.
        #[test]
        fn a_build_with_the_gate_reads_the_wait_stated() {
            let ext = wz_capi_c_advanced_publisher_ext_t {
                struct_size: core::mem::size_of::<wz_capi_c_advanced_publisher_ext_t>(),
                link_history_ms: 500,
                reserved: [0; 4],
            };
            // SAFETY: a local of this test's, readable for its size.
            assert_eq!(unsafe { link_history_of(&ext) }, Ok(NonZeroU32::new(500)));
        }

        /// A refused gate of each new link answers the facts the pico ABI's door answers, in this
        /// ABI's codes, and every other refusal upstream's `Z_EGENERIC`. Turned red by an arm of
        /// `declaration_refused` missing, which falls to `Z_EGENERIC`.
        #[test]
        fn a_refused_link_gate_answers_the_facts_the_pico_door_answers() {
            let gate = AdvancedPublisherError::LinkGate;
            assert_eq!(
                declaration_refused(&AdvancedPublisherError::LinkGateWithoutCache),
                Z_EINVAL
            );
            assert_eq!(
                declaration_refused(&gate(Refusal::NotHonoured(
                    wz_capi_port::StatementNotHonoured::LinkHistory
                ))),
                WZ_CAPI_C_E_UNSUPPORTED
            );
            assert_eq!(
                declaration_refused(&gate(Refusal::TableFull)),
                Z_EUNAVAILABLE
            );
            assert_eq!(declaration_refused(&gate(Refusal::Closed)), Z_EGENERIC);
            assert_eq!(
                declaration_refused(&AdvancedPublisherError::TimestampingDisabled),
                Z_EGENERIC
            );
        }

        /// The door on a session: a gate asked of options with no cache is `Z_EINVAL`, the
        /// gravestone left; with the cache the session's engine keeps the gate and the publisher is
        /// declared. CONTROL: the same options with no gate are declared. Turned red by the wait not
        /// handed to the host (the cacheless form would declare), or the cache check missing
        /// (`Z_EGENERIC` or a declaration).
        #[cfg(all(feature = "peer", feature = "listen-in-background"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_publisher_link_gate_is_declared_with_the_cache_and_refused_without_it() {
            use std::ffi::CString;

            use crate::abi::z_view_keyexpr_t;
            use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

            let key = CString::new("wz/adv/gate").unwrap();
            let ext = wz_capi_c_advanced_publisher_ext_t {
                struct_size: core::mem::size_of::<wz_capi_c_advanced_publisher_ext_t>(),
                link_history_ms: 500,
                reserved: [0; 4],
            };
            // SAFETY: every handle is a local of the test's, used on this thread; the session is
            // closed once each publisher declared on it is undeclared.
            unsafe {
                let session = crate::session::quiet_peer::open();
                let loaned = crate::session::z_session_loan(&session);
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
                let ke = z_view_keyexpr_loan(&view);
                let declare =
                    |options: &mut ze_advanced_publisher_options_t,
                     ext: *const wz_capi_c_advanced_publisher_ext_t| {
                        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
                        let code = wz_capi_c_declare_advanced_publisher_ext(
                            loaned,
                            &mut publisher,
                            ke,
                            options,
                            ext,
                        );
                        let declared = ze_internal_advanced_publisher_check(&publisher);
                        if declared {
                            assert_eq!(
                                ze_undeclare_advanced_publisher(
                                    (&mut publisher as *mut ze_owned_advanced_publisher_t)
                                        .cast::<ze_moved_advanced_publisher_t>()
                                ),
                                Z_OK
                            );
                        }
                        (code, declared)
                    };
                let mut no_cache: ze_advanced_publisher_options_t = std::mem::zeroed();
                ze_advanced_publisher_options_default(&mut no_cache);
                assert_eq!(declare(&mut no_cache, &ext), (Z_EINVAL, false));

                // Numbered, so the cache needs no clock of the session's.
                let mut cached: ze_advanced_publisher_options_t = std::mem::zeroed();
                ze_advanced_publisher_options_default(&mut cached);
                cached.cache.is_enabled = true;
                cached.sample_miss_detection.is_enabled = true;
                assert_eq!(declare(&mut cached, &ext), (Z_OK, true));
                assert_eq!(declare(&mut cached, std::ptr::null()), (Z_OK, true));
                crate::session::quiet_peer::close(session);
            }
        }
    }

    /// A miss closure that does nothing — only its MEMBERSHIP in the set is
    /// graded below, never a call.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    unsafe extern "C" fn ignore_miss(_miss: *const ze_miss_t, _ctx: *mut c_void) {}

    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    fn moved_miss_closure() -> ze_moved_closure_miss_t {
        ze_moved_closure_miss_t {
            _this: ze_owned_closure_miss_t {
                context: std::ptr::null_mut(),
                call: Some(ignore_miss),
                drop: None,
            },
        }
    }

    /// A subscriber's set with no listener.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    fn no_listeners() -> MissSlot {
        MissSlot::try_boxed(ListenerSet::new())
            .ok()
            .expect("the heap has room for a set")
    }

    /// How many listeners a walk of `set` tells.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    fn listening(set: &MissSlot) -> usize {
        let mut told = 0;
        set.for_each(|_| told += 1);
        told
    }

    /// R2814 — both listener forms land in the subscriber's set, and a
    /// retracted owned listener removes only itself. The zenoh-pico twin of
    /// this test grades the same set through pico's entry points; this ABI
    /// had the same one-slot adapter, so it carries the same witness.
    ///
    /// # Control
    ///
    /// Making `ListenerSet::insert` clear the map first (the one-slot shape
    /// this replaced) reds the count after the second owned listener.
    // The test opens a peer with nothing to open, which only `listen-in-background` starts.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn miss_listeners_join_the_set_and_leave_it_one_at_a_time() {
        // SAFETY: a session this test opens, closed once the subscriber declared on it is gone.
        let session = unsafe { crate::session::quiet_peer::open() };
        // SAFETY: as above.
        let engine = unsafe { crate::session::quiet_peer::engine_of(&session) };
        let subscriber = EngineSubscriber::declare(
            &engine,
            "demo/data",
            AdvancedSubscriberOptions::new(),
            |_| {},
        )
        .expect("a plain subscriber declares on a session with no face");
        let mut state = Box::new(AdvSubState {
            engine,
            subscriber,
            miss: no_listeners(),
            keyexpr: crate::abi::z_loaned_keyexpr_t::null_value(),
        });
        state.keyexpr = lent_subscriber_key(&state.subscriber);
        let miss = state.miss.clone();
        let mut owned = ze_owned_advanced_subscriber_t::null_value();
        owned.handle = Box::into_raw(state) as Handle;
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;

        let mut background = moved_miss_closure();
        // SAFETY: `loaned` points at a live subscriber on this frame and the
        // closure is a valid moved closure.
        let rc = unsafe {
            ze_advanced_subscriber_declare_background_sample_miss_listener(loaned, &mut background)
        };
        assert_eq!((rc, listening(&miss)), (Z_OK, 1));

        let mut first = ze_owned_sample_miss_listener_t::null_value();
        let mut second = ze_owned_sample_miss_listener_t::null_value();
        let (mut c1, mut c2) = (moved_miss_closure(), moved_miss_closure());
        // SAFETY: as above; both listener slots are writable locals.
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
            listening(&miss),
            3,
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
            listening(&miss),
            2,
            "retracting one listener removes only its own entry"
        );

        // SAFETY: both handles are live; the subscriber is reclaimed last.
        unsafe {
            ze_undeclare_sample_miss_listener(
                &mut second as *mut ze_owned_sample_miss_listener_t
                    as *mut ze_moved_sample_miss_listener_t,
            );
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
            crate::session::quiet_peer::close(session);
        }
    }

    /// How many detections and drops the detection closure below saw.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    static DETECTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    static DETECTION_DROPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// A detection callback that counts the tokens it is told of.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    unsafe extern "C" fn count_detection(
        _sample: *const crate::abi::z_loaned_sample_t,
        _context: *mut c_void,
    ) {
        DETECTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A detection closure's drop that counts its runs.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    unsafe extern "C" fn count_detection_drop(_context: *mut c_void) {
        DETECTION_DROPS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// The detection of publishers declares its liveliness subscriber through the port, on the
    /// engine the advanced subscriber is declared on: it hears a publisher's token on the
    /// detection key of the same session, and its handle is an ordinary `z_owned_subscriber_t`
    /// whose undeclare has let the closure go by the time it returns. CONTROLS: a token off the
    /// detection key is not heard, and the closure stands with the subscriber. Red when the
    /// detection declares anywhere but the state's engine, or its handle retracts by anything
    /// but the engine's row.
    // The test opens a peer that listens, which a build does with `peer`;
    // a session opened by the doors tells its own subscribers of its own tokens.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_detection_of_publishers_subscribes_through_the_port() {
        use std::sync::atomic::Ordering;
        // SAFETY: a session this test opens, closed once the subscriber declared on it is gone.
        let session = unsafe { crate::session::quiet_peer::open() };
        // SAFETY: as above.
        let engine = unsafe { crate::session::quiet_peer::engine_of(&session) };
        let subscriber = EngineSubscriber::declare(
            &engine,
            "demo/detect",
            AdvancedSubscriberOptions::new(),
            |_| {},
        )
        .expect("a plain subscriber declares on a session with no face");
        let mut state = Box::new(AdvSubState {
            engine: engine.clone(),
            subscriber,
            miss: no_listeners(),
            keyexpr: crate::abi::z_loaned_keyexpr_t::null_value(),
        });
        state.keyexpr = lent_subscriber_key(&state.subscriber);
        let mut owned = ze_owned_advanced_subscriber_t::null_value();
        owned.handle = Box::into_raw(state) as Handle;
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;

        DETECTED.store(0, Ordering::SeqCst);
        DETECTION_DROPS.store(0, Ordering::SeqCst);
        let mut callback = z_moved_closure_sample_t {
            _this: crate::abi::z_owned_closure_sample_t {
                context: std::ptr::null_mut(),
                call: Some(count_detection),
                drop: Some(count_detection_drop),
            },
        };
        let mut detection = z_owned_subscriber_t::null_value();
        // SAFETY: `loaned` points at a live subscriber on this frame, the slot is a writable
        // local, the closure a valid moved closure, and null options are the defaults.
        let rc = unsafe {
            ze_advanced_subscriber_detect_publishers(
                loaned,
                &mut detection,
                &mut callback,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(rc, Z_OK);

        let token = |key: &str| {
            engine
                .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                .expect("an open session with ids left declares");
        };
        token("demo/other/@adv/pub/p");
        assert_eq!(
            DETECTED.load(Ordering::SeqCst),
            0,
            "CONTROL: a token off the detection key"
        );
        token("demo/detect/@adv/pub/p");
        assert_eq!(
            DETECTED.load(Ordering::SeqCst),
            1,
            "the publisher's token on the detection key is heard"
        );

        assert_eq!(
            DETECTION_DROPS.load(Ordering::SeqCst),
            0,
            "CONTROL: the closure stands with the subscriber"
        );
        // SAFETY: a live owned subscriber on this frame, moved once.
        let rc = unsafe {
            crate::sub::z_undeclare_subscriber((&mut detection as *mut z_owned_subscriber_t).cast())
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(
            DETECTION_DROPS.load(Ordering::SeqCst),
            1,
            "the closure was let go of by the time the undeclare returned"
        );
        // SAFETY: the subscriber's handle is live, and reclaimed once; the session after it.
        unsafe {
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
            drop(engine);
            crate::session::quiet_peer::close(session);
        }
    }

    /// The door's subscriber runs its periodic gets as its build says: one job for each source,
    /// under zenoh's contract, in a build without `advanced-periodic-at-declare` (the zenoh-c
    /// preset), and one from the declaration with it, whether the options are given or not.
    /// Turned red by the door handing one way whatever its build names, or by another contract.
    #[test]
    fn the_c_doors_periodic_jobs_follow_its_build() {
        use wz_ext_pubsub::advanced_contract::AdvancedContract;
        let jobs = if cfg!(feature = "advanced-periodic-at-declare") {
            PeriodicJobs::AtDeclare
        } else {
            PeriodicJobs::PerSource
        };
        // SAFETY: a zeroed struct is a valid writable target for the default fill.
        let mut options: ze_advanced_subscriber_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        // SAFETY: `options` is live and fully initialised on this frame; null is no options.
        let (given, none) = unsafe {
            (
                advanced_subscriber_options(&options).expect("upstream's defaults"),
                advanced_subscriber_options(core::ptr::null()).expect("none given"),
            )
        };
        assert_eq!(given.periodic_jobs, jobs);
        assert_eq!(none.periodic_jobs, jobs);
        assert_eq!(given.contract, AdvancedContract::Zenoh);
        assert_eq!(none.contract, AdvancedContract::Zenoh);
    }

    /// R2815 — `subscriber_detection` REACHES the wz options; the zenoh-pico
    /// twin of this test also grades the metadata arm. Both fields were
    /// declared and read by nothing.
    ///
    /// Control: deleting the mapping block reds the second assertion.
    #[test]
    fn subscriber_detection_reaches_the_wz_options() {
        // SAFETY: a zeroed struct is a valid writable target for the default
        // fill, which overwrites every field before any read.
        let mut options: ze_advanced_subscriber_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        // SAFETY: `options` is live and fully initialised on this frame.
        let off = unsafe { advanced_subscriber_options(&options) }.expect("upstream's defaults");
        assert!(
            off.subscriber_detection.is_none(),
            "the default asks for no detection"
        );

        options.subscriber_detection = true;
        // SAFETY: as above.
        let on = unsafe { advanced_subscriber_options(&options) }.expect("no enum is misnamed");
        let detection = on
            .subscriber_detection
            .expect("subscriber_detection = true maps to a detection config");
        assert!(
            detection.metadata.is_none(),
            "a null metadata keyexpr maps to none"
        );
    }

    /// R2596 — the cache's three reply-QoS fields REACH the config.
    ///
    /// They were declared on this struct from the day it was written, because
    /// upstream declares them, and the mapping read only `max_samples`: a C
    /// program could set all three and nothing in the tree would read them.
    /// The values here are all NON-default and all different from each other's
    /// defaults, so a mapping that dropped any one field, or that filled the
    /// config from `RepliesConfig::default()`, fails on that field.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_cache_reply_qos_options_reach_the_cache_config() {
        // Start from upstream's own default fill, then set the four cache
        // fields this test is about — the shape a C program uses.
        // SAFETY: a zeroed `ze_advanced_publisher_options_t` is a valid
        // writable target for the default fill; every field is overwritten by
        // it before any read.
        let mut options: ze_advanced_publisher_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        options.cache.congestion_control = crate::publisher::Z_CONGESTION_CONTROL_BLOCK;
        options.cache.priority = crate::publisher::Z_PRIORITY_REAL_TIME;
        options.cache.is_express = true;

        // SAFETY: `options` is a live, fully initialised struct on this frame.
        let (mapped, _) =
            unsafe { taken_publisher_options(&mut options) }.expect("values the enums name");
        let cache = mapped.cache.expect("an enabled cache maps to a config");
        assert_eq!(cache.max_samples, 4);
        assert_eq!(
            cache.replies_config.congestion_control,
            wz_session_core::qos::CongestionControl::Block
        );
        assert_eq!(
            cache.replies_config.priority,
            wz_session_core::qos::Priority::RealTime
        );
        assert!(cache.replies_config.is_express);
    }

    /// A cache of no samples is refused where a cache is asked, with the code zenoh-c answers any
    /// publisher it cannot make, and is nothing where none is; a heartbeat of a mode its enum does
    /// not name is refused where detection is on. Turned red by a depth of 0 read as another depth,
    /// or an unnamed mode read as no heartbeat.
    #[test]
    fn a_cache_of_no_samples_and_an_unnamed_heartbeat_mode_are_refused() {
        let depth = |enabled, max_samples| {
            let mut options = publisher_defaults();
            options.cache.is_enabled = enabled;
            options.cache.max_samples = max_samples;
            // SAFETY: a live struct on this frame.
            unsafe { advanced_publisher_options(&options) }
                .map(|asked| asked.cache.map(|cache| cache.max_samples))
        };
        assert_eq!(depth(true, 0), Err(Z_EGENERIC));
        assert_eq!(depth(true, 1), Ok(Some(1)));
        assert_eq!(depth(true, 7), Ok(Some(7)));
        assert_eq!(depth(false, 0), Ok(None));

        let beats = |enabled, mode| {
            let mut options = publisher_defaults();
            options.sample_miss_detection.is_enabled = enabled;
            options.sample_miss_detection.heartbeat_mode = mode;
            options.sample_miss_detection.heartbeat_period_ms = 7;
            // SAFETY: a live struct on this frame.
            unsafe { advanced_publisher_options(&options) }.map(|_| ())
        };
        for mode in [
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE,
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC,
        ] {
            assert_eq!(beats(true, mode), Ok(()), "CONTROL: {mode}");
        }
        assert_eq!(beats(true, 3), Err(Z_EINVAL));
        assert_eq!(beats(false, 3), Ok(()), "no detection asks for no mode");
    }

    /// Upstream's defaults of an advanced publisher's options.
    fn publisher_defaults() -> ze_advanced_publisher_options_t {
        // SAFETY: a zeroed struct is a valid writable target for the default fill, which
        // overwrites every field before any read.
        unsafe {
            let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options
        }
    }

    /// An encoding of the test's, whose slot tells whether a door took it.
    fn an_encoding() -> crate::abi::z_owned_encoding_t {
        // SAFETY: a writable local and a NUL-terminated text.
        unsafe {
            let mut encoding: crate::abi::z_owned_encoding_t = std::mem::zeroed();
            let made = crate::encoding::z_encoding_from_str(&mut encoding, c"text/plain".as_ptr());
            assert_eq!(made, Z_OK);
            encoding
        }
    }

    /// Whether `encoding` still holds what it was made with.
    fn holds_one(encoding: &crate::abi::z_owned_encoding_t) -> bool {
        // SAFETY: a live local of the caller's.
        unsafe { crate::encoding::z_internal_encoding_check(encoding) }
    }

    /// What the plain options inside an advanced publisher's state, and its token's metadata,
    /// reaches the publisher; the defaults, given or not, state none. Turned red by a field that
    /// is not read, or an encoding left with the program.
    #[test]
    fn the_plain_options_of_an_advanced_publisher_reach_it() {
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use wz_session_core::locality::Locality;
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::reliability::Reliability;

        let mut defaults = publisher_defaults();
        for options in [std::ptr::null_mut(), &raw mut defaults] {
            // SAFETY: null, or a live struct on this frame.
            let (mapped, encoding) =
                unsafe { taken_publisher_options(options) }.expect("upstream's defaults");
            assert_eq!(mapped.allowed_destination, Locality::Any);
            assert_eq!(mapped.reliability, Reliability::Reliable);
            assert_eq!(mapped.priority, Priority::Data);
            assert_eq!(mapped.congestion_control, CongestionControl::Drop);
            assert!(!mapped.express);
            assert_eq!(mapped.publisher_detection_metadata, None);
            assert!(encoding.is_none());
        }

        let mut moved = an_encoding();
        // SAFETY: a zeroed view is a valid writable target, and the text is NUL-terminated.
        let view = unsafe {
            let mut view: crate::abi::z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, c"meta/data".as_ptr()),
                Z_OK
            );
            view
        };
        let mut options = publisher_defaults();
        let plain = &mut options.publisher_options;
        plain.encoding = (&raw mut moved).cast();
        plain.allowed_destination = crate::publisher::ZC_LOCALITY_REMOTE;
        plain.reliability = crate::publisher::Z_RELIABILITY_BEST_EFFORT;
        plain.priority = crate::publisher::Z_PRIORITY_REAL_TIME;
        plain.congestion_control = crate::publisher::Z_CONGESTION_CONTROL_BLOCK;
        plain.is_express = true;
        // SAFETY: a live view on this frame.
        options.publisher_detection_metadata = unsafe { z_view_keyexpr_loan(&view) };
        // SAFETY: a live struct on this frame, what it points at live with it.
        let (mapped, encoding) =
            unsafe { taken_publisher_options(&mut options) }.expect("values the enums name");
        assert_eq!(mapped.allowed_destination, Locality::Remote);
        assert_eq!(mapped.reliability, Reliability::BestEffort);
        assert_eq!(mapped.priority, Priority::RealTime);
        assert_eq!(mapped.congestion_control, CongestionControl::Block);
        assert!(mapped.express);
        assert_eq!(
            mapped.publisher_detection_metadata.as_deref(),
            Some("meta/data")
        );
        assert!(encoding.is_some());
        assert!(!holds_one(&moved), "the encoding was taken");
    }

    /// A value an enum of the plain options does not name refuses the declaration with
    /// `Z_EINVAL`, and the moved encoding is taken all the same. Turned red by a value read as
    /// another, or an encoding taken only once the rest is read.
    #[test]
    fn a_misnamed_plain_option_refuses_the_advanced_publisher_and_takes_its_encoding() {
        let misnamed: [fn(&mut z_publisher_options_t); 4] = [
            |plain| plain.priority = 0,
            |plain| plain.congestion_control = 9,
            |plain| plain.reliability = 9,
            |plain| plain.allowed_destination = 9,
        ];
        for (at, misname) in misnamed.into_iter().enumerate() {
            let mut moved = an_encoding();
            let mut options = publisher_defaults();
            misname(&mut options.publisher_options);
            options.publisher_options.encoding = (&raw mut moved).cast();
            // SAFETY: a live struct on this frame, what it points at live with it.
            let refused = unsafe { taken_publisher_options(&mut options) };
            assert_eq!(refused.err(), Some(Z_EINVAL), "field {at}");
            assert!(!holds_one(&moved), "field {at}");
        }
    }

    /// A declaration refused before its session is read has taken the encoding moved in its
    /// options, by either door: no session, no place for the handle, and a statement this build
    /// refuses. Turned red by a door that returns before it takes it.
    #[test]
    fn a_refused_advanced_publisher_takes_its_moved_encoding() {
        use std::ptr::null;
        let refused = |declare: &dyn Fn(
            *mut ze_owned_advanced_publisher_t,
            *mut ze_advanced_publisher_options_t,
        ) -> ZResult,
                       answered: ZResult| {
            let mut moved = an_encoding();
            let mut options = publisher_defaults();
            options.publisher_options.encoding = (&raw mut moved).cast();
            let mut publisher = ze_owned_advanced_publisher_t::null_value();
            assert_eq!(declare(&mut publisher, &mut options), answered);
            assert!(publisher.handle.is_null());
            assert!(!holds_one(&moved));
        };
        // SAFETY: every pointer is null or a live local of `refused`'s or this test's.
        unsafe {
            refused(
                &|publisher, options| {
                    ze_declare_advanced_publisher(null(), publisher, null(), options)
                },
                Z_ENULL,
            );
            refused(
                &|_, options| {
                    ze_declare_advanced_publisher(null(), std::ptr::null_mut(), null(), options)
                },
                Z_ENULL,
            );
            let ext = wz_capi_c_advanced_publisher_ext_t {
                struct_size: core::mem::size_of::<wz_capi_c_advanced_publisher_ext_t>(),
                link_history_ms: 0,
                reserved: [1, 0, 0, 0],
            };
            refused(
                &|publisher, options| {
                    wz_capi_c_declare_advanced_publisher_ext(
                        null(),
                        publisher,
                        null(),
                        options,
                        &ext,
                    )
                },
                WZ_CAPI_C_E_UNSUPPORTED,
            );
        }
    }

    /// The origin an advanced subscriber's plain options allow reaches it, and one the enum does
    /// not name is `Z_EINVAL`. Turned red by an origin that is not read.
    #[test]
    fn the_allowed_origin_of_an_advanced_subscriber_reaches_it() {
        use crate::publisher::{ZC_LOCALITY_ANY, ZC_LOCALITY_REMOTE, ZC_LOCALITY_SESSION_LOCAL};
        use wz_session_core::locality::Locality;
        // SAFETY: a zeroed struct is a valid writable target for the default fill.
        let mut options: ze_advanced_subscriber_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_subscriber_options_default(&mut options) };
        for (stated, read) in [
            (ZC_LOCALITY_ANY, Ok(Locality::Any)),
            (ZC_LOCALITY_SESSION_LOCAL, Ok(Locality::SessionLocal)),
            (ZC_LOCALITY_REMOTE, Ok(Locality::Remote)),
            (9, Err(Z_EINVAL)),
        ] {
            options.subscriber_options.allowed_origin = stated;
            // SAFETY: `options` is live and fully initialised on this frame.
            let mapped = unsafe { advanced_subscriber_options(&options) };
            assert_eq!(mapped.map(|mapped| mapped.allowed_origin), read);
        }
    }

    /// The DEFAULT a C caller gets is upstream's, not the Rust builder's.
    ///
    /// Measured against the real `libzenohc.so`: its
    /// `ze_advanced_publisher_cache_options_default` answers `Drop`, while
    /// zenoh-ext's `RepliesConfig::default()` is `Block`. Both are right for
    /// their own surface, so this pins the C one against drifting onto the
    /// Rust default.
    #[test]
    fn the_c_options_default_is_drop_not_the_rust_builders_block() {
        let mut cache = ze_advanced_publisher_cache_options_t {
            is_enabled: false,
            max_samples: 0,
            congestion_control: 0,
            priority: 0,
            is_express: true,
        };
        // SAFETY: a live, writable struct on this frame.
        unsafe { ze_advanced_publisher_cache_options_default(&mut cache) };
        assert_eq!(
            cache.congestion_control,
            crate::publisher::Z_CONGESTION_CONTROL_DROP
        );
        assert_eq!(cache.priority, crate::publisher::Z_PRIORITY_DATA);
        assert!(!cache.is_express);
    }

    /// Each advanced options door writes by its own row: the whole struct and nothing past it, so
    /// no byte of it keeps what the program left there. The bytes between the subscriber's first
    /// block and its history hold no field, and are written zero, as zenoh-c's typed write of the
    /// struct leaves them. Turned red by a door that writes its fields one by one: the row it
    /// hands the writer is not its own, and the bytes between the blocks keep what was there.
    #[test]
    fn every_advanced_options_door_writes_its_whole_struct() {
        use crate::option_defaults::defaulted;
        // SAFETY: a writable struct of the row's size.
        let subscriber = defaulted(ADVANCED_SUBSCRIBER_DEFAULTS, |at| unsafe {
            ze_advanced_subscriber_options_default(at.cast())
        });
        let between = core::mem::size_of::<z_subscriber_options_t>()
            ..core::mem::offset_of!(ze_advanced_subscriber_options_t, history);
        assert!(
            subscriber[between.clone()].iter().all(|byte| *byte == 0),
            "the bytes {between:?} between the subscriber's blocks are not written zero"
        );
        // SAFETY: a writable struct of the row's size.
        defaulted(ADVANCED_PUBLISHER_DEFAULTS, |at| unsafe {
            ze_advanced_publisher_options_default(at.cast())
        });
        // SAFETY: a writable struct of the row's size.
        defaulted(CACHE_DEFAULTS, |at| unsafe {
            ze_advanced_publisher_cache_options_default(at.cast())
        });
        // SAFETY: a writable struct of the row's size.
        defaulted(MISS_DETECTION_DEFAULTS, |at| unsafe {
            ze_advanced_publisher_sample_miss_detection_options_default(at.cast())
        });
        // SAFETY: a writable struct of the row's size.
        defaulted(ADVANCED_PUBLISHER_PUT_DEFAULTS, |at| unsafe {
            ze_advanced_publisher_put_options_default(at.cast())
        });
        // SAFETY: a writable struct of the row's size.
        defaulted(ADVANCED_PUBLISHER_DELETE_DEFAULTS, |at| unsafe {
            ze_advanced_publisher_delete_options_default(at.cast())
        });
        // SAFETY: a writable struct of the row's size.
        defaulted(HISTORY_DEFAULTS, |at| unsafe {
            ze_advanced_subscriber_history_options_default(at.cast())
        });
        // SAFETY: a writable struct of the row's size.
        defaulted(LAST_SAMPLE_DEFAULTS, |at| unsafe {
            ze_advanced_subscriber_last_sample_miss_detection_options_default(at.cast())
        });
        // SAFETY: a writable struct of the row's size.
        defaulted(RECOVERY_DEFAULTS, |at| unsafe {
            ze_advanced_subscriber_recovery_options_default(at.cast())
        });
    }
}
