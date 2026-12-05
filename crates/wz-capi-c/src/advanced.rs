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
use std::sync::Arc;
use std::time::Duration;

use wz_ext_pubsub::advanced_cache::{CacheConfig, RepliesConfig};
use wz_ext_pubsub::advanced_publisher::{
    AdvancedPublisherOptions, MissDetectionConfig, Sequencing,
};
use wz_ext_pubsub::advanced_subscriber::{
    AdvancedSubscriberOptions, HistoryConfig, Miss, PeriodicJobs, RecoveryConfig,
    SubscriberDetection,
};
use wz_session_core::publish_options::PublishError;

use crate::abi::{
    z_closure_drop_callback_t, z_loaned_keyexpr_t, z_loaned_session_t, z_moved_bytes_t,
    z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t, Handle,
};
use crate::bytes::{take_outbound, take_payload, Outbound};
use crate::entity::z_entity_global_id_t;
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::keyexpr::keyexpr_str;
use crate::publisher::{z_publisher_options_t, z_publisher_put_options_t};
use crate::result::{ZResult, Z_EGENERIC, Z_EINVAL, Z_ENULL, Z_EUNAVAILABLE, Z_OK};
use crate::session::{session_handle, EngineHold};
use crate::sub::{state_handle, z_subscriber_options_t, CClosure, SubscriberHolder};
use crate::zid::{z_id_t, Z_ID_SIZE};

#[cfg(feature = "engine-tokio")]
use wz_capi_core::faces::SharedSession;
// The cooperative engine is its own type and answers the port's calls by the trait; the tokio
// engine is reached as the trait's object, whose calls need no import.
#[cfg(feature = "os-host")]
use wz_capi_port::SessionEngine;
use wz_capi_port::{EntityOrder, LivelinessSink, Refusal, WireKey};
use wz_ext_pubsub::advanced_subscriber::{Delivery, EngineSubscriber, HostError};
use wz_session_core::listener_set::ListenerSet;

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
        !this_.is_null() && unsafe { (*this_).call }.is_some()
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
    let _ = guarded(|| {
        if closure_.is_null() {
            return Z_OK;
        }
        // SAFETY: the caller's contract.
        let owned = unsafe { &mut (*closure_)._this };
        if let Some(dropfn) = owned.drop {
            let ctx = owned.context;
            // SAFETY: upstream's contract — drop runs once, and an unwind across
            // the C boundary is UB, so it is caught.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                dropfn(ctx);
            }));
        }
        *owned = ze_owned_closure_miss_t::null_value();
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
    /// Timestamp for the delete. Accepted for ABI compatibility; not read.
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
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = ze_advanced_publisher_cache_options_t {
            is_enabled: true,
            max_samples: 1,
            congestion_control: crate::publisher::Z_CONGESTION_CONTROL_DROP,
            priority: crate::publisher::Z_PRIORITY_DATA,
            is_express: false,
        }
    };
}

/// Fill default sample-miss-detection options (zenoh-c
/// `ze_advanced_publisher_sample_miss_detection_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_sample_miss_detection_options_default(
    this_: *mut ze_advanced_publisher_sample_miss_detection_options_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = ze_advanced_publisher_sample_miss_detection_options_t {
            is_enabled: true,
            heartbeat_mode: ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE,
            heartbeat_period_ms: 0,
        }
    };
}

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
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract, for this write and the three nested ones.
    unsafe {
        crate::publisher::z_publisher_options_default(&mut (*this_).publisher_options);
        ze_advanced_publisher_cache_options_default(&mut (*this_).cache);
        (*this_).cache.is_enabled = false;
        ze_advanced_publisher_sample_miss_detection_options_default(
            &mut (*this_).sample_miss_detection,
        );
        (*this_).sample_miss_detection.is_enabled = false;
        (*this_).publisher_detection = false;
        (*this_).publisher_detection_metadata = std::ptr::null();
    }
}

/// Fill default advanced-publisher put options (zenoh-c
/// `ze_advanced_publisher_put_options_default`, `zenoh_commons.h:5809`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_put_options_default(
    this_: *mut ze_advanced_publisher_put_options_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe { crate::publisher::z_publisher_put_options_default(&mut (*this_).put_options) };
}

/// Fill default advanced-publisher delete options.
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete_options_default(
    this_: *mut ze_advanced_publisher_delete_options_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = ze_advanced_publisher_delete_options_t {
            timestamp: std::ptr::null(),
        }
    };
}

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
    host: AdvPubHost,
    /// The identity of the session the publisher is declared on, which its samples and its token
    /// name.
    zid: [u8; 16],
    /// R311y568 — the keyexpr this publisher was declared under, so
    /// [`ze_advanced_publisher_keyexpr`] can answer.
    keyexpr: crate::keyexpr::DeclaredKeyexpr,
}

/// The session an advanced publisher is declared on, with the publisher declared on it: the
/// registry's session, or, in a build with `router-node`, a node.
enum AdvPubHost {
    Session(crate::advanced_plane::SessionPublisher),
    #[cfg(feature = "router-node")]
    Node(NodeAdvanced),
}

/// An advanced publisher on a node.
#[cfg(feature = "router-node")]
struct NodeAdvanced {
    node: Arc<wz_capi_core::drive::RouterState>,
    publisher: crate::advanced_plane::NodePublisher,
    /// The interest the publisher declared on the node's data plane, which tells a node below a
    /// router the subscribers beyond it: what its matching reads.
    interest: u64,
}

#[cfg(feature = "router-node")]
impl Drop for NodeAdvanced {
    fn drop(&mut self) {
        self.node
            .forwarder()
            .undeclare_local_interest(self.interest, false);
    }
}

impl AdvPubState {
    /// The publisher's entity id.
    fn eid(&self) -> u32 {
        match &self.host {
            AdvPubHost::Session(publisher) => publisher.eid(),
            #[cfg(feature = "router-node")]
            AdvPubHost::Node(node) => node.publisher.eid(),
        }
    }

    /// Publish `bytes`; what the publisher answered.
    fn put(&self, bytes: &[u8]) -> Result<usize, PublishError> {
        match &self.host {
            AdvPubHost::Session(publisher) => publisher.put(bytes),
            #[cfg(feature = "router-node")]
            AdvPubHost::Node(node) => node.publisher.put(bytes),
        }
    }

    /// Publish a chunk of shared memory; what the publisher answered.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    fn put_chunk(
        &self,
        chunk: &Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk>,
    ) -> Result<usize, PublishError> {
        let options = wz_ext_pubsub::advanced_publisher::AdvancedPutOptions::default();
        match &self.host {
            AdvPubHost::Session(publisher) => publisher.put_shm_with(chunk, options),
            #[cfg(feature = "router-node")]
            AdvPubHost::Node(node) => node.publisher.put_shm_with(chunk, options),
        }
    }

    /// Publish a delete; whether the plane took it.
    fn delete(&self) -> bool {
        match &self.host {
            AdvPubHost::Session(publisher) => publisher.delete().is_ok(),
            #[cfg(feature = "router-node")]
            AdvPubHost::Node(node) => node.publisher.delete().is_ok(),
        }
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
    Some(match &state.host {
        AdvPubHost::Session(publisher) => publisher.match_host(),
        #[cfg(feature = "router-node")]
        AdvPubHost::Node(node) => AdvMatchHost::Node {
            node: node.node.clone(),
            keyexpr: state.keyexpr.literal().to_owned(),
        },
    })
}

/// What an advanced publisher's matching reads: the registry's sessions, the cooperative engine's
/// write filter, or a node's tables.
pub(crate) enum AdvMatchHost {
    /// The registry, asked of the publisher's declared key.
    #[cfg(feature = "engine-tokio")]
    Registry {
        shared: Arc<SharedSession>,
        keyexpr: String,
    },
    /// The session's engine and the write filter of the plain publisher the advanced one sends
    /// through, which counts its subscribers; `None` for a publisher that asks nobody.
    #[cfg(feature = "os-host")]
    Session {
        engine: EngineHold,
        keyexpr: String,
        filter: Option<wz_capi_port::FilterId>,
    },
    /// A node's tables, asked of the publisher's declared key.
    #[cfg(feature = "router-node")]
    Node {
        node: Arc<wz_capi_core::drive::RouterState>,
        keyexpr: String,
    },
}

/// The wz options one C `ze_advanced_publisher_options_t` maps to.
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
) -> AdvancedPublisherOptions {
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
        return out;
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
            out.cache = Some(CacheConfig {
                max_samples: (*options).cache.max_samples.max(1),
                replies_config: RepliesConfig {
                    priority: crate::publisher::priority_from_c((*options).cache.priority),
                    congestion_control: crate::publisher::congestion_from_c(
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
                let period = Duration::from_millis(period_ms);
                out.sample_miss_detection = match (*options).sample_miss_detection.heartbeat_mode {
                    ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC => {
                        MissDetectionConfig::default().heartbeat(period)
                    }
                    ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC => {
                        MissDetectionConfig::default().sporadic_heartbeat(period)
                    }
                    _ => MissDetectionConfig::default(),
                };
            }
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
    }
    out
}

/// What a declaration answers for a session or a key that is not there: the registry's answer
/// on the tokio engine, which tells a node apart ([`crate::session::not_a_registry`]).
///
/// # Safety
/// `session` must be null or a valid loaned session.
#[cfg(feature = "engine-tokio")]
unsafe fn not_there(session: *const z_loaned_session_t) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe { crate::session::not_a_registry(session) }
}

/// What a declaration answers for a session or a key that is not there: `Z_ENULL`, as every
/// door of the cooperative engine's session answers it.
///
/// # Safety
/// None: `session` is not read.
#[cfg(feature = "os-host")]
unsafe fn not_there(_session: *const z_loaned_session_t) -> ZResult {
    Z_ENULL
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
    guarded(|| {
        if publisher.is_null() {
            return Z_ENULL;
        }
        // The gravestone contract, written before any fallible work.
        // SAFETY: the caller's contract.
        unsafe { *publisher = ze_owned_advanced_publisher_t::null_value() };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return unsafe { not_there(session) };
        };
        let ke = ke.to_owned();
        // The same outbound canon gate every declare in this crate hoists: the
        // per-face declare is best-effort, so a per-face reject would be
        // swallowed and the call would report success for a dead SSOT entry.
        if wz_session_core::keyexpr_canon::check_outbound_keyexpr_pico_safe(&ke).is_err() {
            return Z_EINVAL;
        }
        // A heartbeat mode with a ZERO period is a publisher that would beacon in
        // a tight loop. Rejected before anything is declared, which is what the
        // pico ABI does and what upstream's own advanced publisher does.
        // SAFETY: the caller's contract.
        if !options.is_null()
            && unsafe {
                (*options).sample_miss_detection.is_enabled
                    && (*options).sample_miss_detection.heartbeat_mode
                        != ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE
                    && (*options).sample_miss_detection.heartbeat_period_ms == 0
            }
        {
            return Z_EINVAL;
        }
        // SAFETY: the caller's contract.
        let opts = unsafe { advanced_publisher_options(options) };
        let declared = ke.clone();
        // A build without `router-node` holds the session alone, and the match has the one arm.
        #[cfg(feature = "engine-tokio")]
        #[cfg_attr(
            not(feature = "router-node"),
            allow(clippy::infallible_destructuring_match)
        )]
        let host = match held {
            crate::session::SessionHandle::Registry(state) => {
                // The publisher's source identity is the session's own zid, the one its peers
                // see in the handshake.
                let zid = state.shared.local_session().actions().params.zid;
                // R3064 -- a declaration the session refuses is REFUSED, with upstream's code:
                // its `ze_declare_advanced_publisher` answers any construction error
                // `Z_EGENERIC` (MEASURED: `-128` for a cache with no miss detection on a node
                // that holds no clock, on the real library). The gravestone written above is
                // what the caller is left holding.
                let plane = crate::advanced_plane::CPlane::new(&state.shared);
                let Ok(declared) =
                    crate::advanced_plane::SessionPublisher::declare(plane, ke, opts, zid)
                else {
                    return Z_EGENERIC;
                };
                AdvPubHost::Session(declared)
            }
            // A node hosts the publisher on its data plane, with its own clock: where its role
            // does not stamp, a cache with no miss detection is refused, as upstream's node
            // that holds no clock refuses it.
            #[cfg(feature = "router-node")]
            crate::session::SessionHandle::Node(node) => {
                let key = ke.clone();
                let Ok(declared) =
                    crate::advanced_plane::NodePublisher::declare(node, ke, opts, *node.zid())
                else {
                    return Z_EGENERIC;
                };
                // The interest a publisher of upstream sends, so that a node below a router
                // learns of the subscribers beyond it.
                let interest = crate::matching::next_interest_id();
                node.forwarder()
                    .declare_local_interest(interest, &key, false);
                AdvPubHost::Node(NodeAdvanced {
                    node: Arc::clone(node),
                    publisher: declared,
                    interest,
                })
            }
        };
        // The cooperative engine's session: the publisher's source identity is the zid its
        // handshake carries, and a refusal is upstream's `Z_EGENERIC`, as above.
        #[cfg(feature = "os-host")]
        let host = {
            let zid = wz_capi_port::SessionEngine::session_zid(held.engine_ref());
            let plane = crate::advanced_plane::CPlane::new(held.engine());
            let Ok(declared) =
                crate::advanced_plane::SessionPublisher::declare(plane, ke, opts, zid)
            else {
                return Z_EGENERIC;
            };
            AdvPubHost::Session(declared)
        };
        let mut boxed = Box::new(AdvPubState {
            host,
            zid: held.zid(),
            keyexpr: crate::keyexpr::DeclaredKeyexpr::new(declared),
        });
        // Bind AFTER boxing — the state is at its final address only here.
        boxed.keyexpr.bind();
        // SAFETY: `publisher` was checked non-null above.
        unsafe { (*publisher).handle = Box::into_raw(boxed) as Handle };
        Z_OK
    })
}

/// Publish through an advanced publisher (zenoh-c
/// `ze_advanced_publisher_put`, `zenoh_commons.h:5799-5801`).
///
/// The payload — and the attachment inside `options` — are CONSUMED on every
/// path, as upstream specifies, so an error return still invalidates the
/// caller's values rather than leaving them a double-free.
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
        if !options.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { take_payload((*options).put_options.attachment) });
        }
        // SAFETY: the caller's contract.
        let (Some(state), Some(buf)) = (unsafe { adv_pub_state(this_) }, buf) else {
            return Z_ENULL;
        };
        let sent = match buf {
            Outbound::Bytes(bytes) => state.put(&bytes),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            Outbound::Chunk(chunk) => {
                // The chunk, and not a copy of it: a face that negotiated shared memory is sent
                // the descriptor, and the cache holds the chunk so a recovery reply replays it
                // as shared memory.
                let chunk: Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk> = chunk;
                state.put_chunk(&chunk)
            }
        };
        advanced_put_code(sent)
    })
}

/// What `ze_advanced_publisher_put` answers for what the publisher did with the sample.
///
/// Best-effort, as the ordinary publish is: a put no face took is not an error to a C caller,
/// which has no per-face handle to retry with. A sample the publisher refused for want of a time
/// (the `trusted-only` policy withholding an untrusted clock's stamp, or a session with no time
/// left) was never made, which the caller is told. A blocking sample whose link took nothing within
/// its deadline on a session that was kept was dropped, and is answered as the ordinary publish
/// answers it.
fn advanced_put_code(sent: Result<usize, PublishError>) -> ZResult {
    match sent {
        Err(
            PublishError::ClockUntrusted | PublishError::TimestampExhausted | PublishError::Expired,
        ) => Z_EGENERIC,
        _ => Z_OK,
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
/// Through the shared [`z_entity_global_id_t::for_entity_of`] constructor, like the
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
            Some(state) => state.keyexpr.as_loaned(),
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
/// ## The options' `timestamp` is ACCEPTED and NOT USED, and that is FAITHFUL
///
/// `ze_advanced_publisher_delete_options_t` embeds a
/// `z_publisher_delete_options_t`, whose only field is a timestamp — and the
/// base-plane [`crate::publisher::z_publisher_delete`] honours it. Here it is
/// deliberately ignored, because upstream ignores it too: an advanced publisher
/// OVERWRITES `put_options.timestamp` and `put_options.source_info` with its own
/// sequencing values (`vendor/zenoh-pico/src/api/advanced_publisher.c:402-407`),
/// which is the same reason
/// [`PublisherBlock::delete`](wz_ext_pubsub::advanced_publisher::PublisherBlock::delete)
/// takes no timestamp parameter. Honouring the caller's value here would let a C
/// program stamp a Del out of order with the Puts its own subscribers use to
/// detect misses.
///
/// # Safety
/// `this_` must be null or a valid loaned advanced publisher; `_options` must be
/// null or a valid delete-options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_delete(
    this_: *const ze_loaned_advanced_publisher_t,
    _options: *mut ze_advanced_publisher_delete_options_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        let Some(state) = (unsafe { adv_pub_state(this_) }) else {
            return Z_ENULL;
        };
        if state.delete() {
            Z_OK
        } else {
            Z_EINVAL
        }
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
        if this_.is_null() {
            return Z_OK;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_)._this.handle };
        if !handle.is_null() {
            // SAFETY: a live `Box<AdvPubState>` this crate leaked; its `Drop`
            // retracts the declaration on every face.
            drop(unsafe { Box::from_raw(handle as *mut AdvPubState) });
            // SAFETY: the caller's contract.
            unsafe { (*this_)._this = ze_owned_advanced_publisher_t::null_value() };
        }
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
    /// Timeout for history / recovery queries; `0` = use the default.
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
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = ze_advanced_subscriber_history_options_t {
            is_enabled: true,
            detect_late_publishers: false,
            max_samples: 0,
            max_age_ms: 0,
        }
    };
}

/// Fill default last-sample-miss-detection options (zenoh-c
/// `ze_advanced_subscriber_last_sample_miss_detection_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_last_sample_miss_detection_options_default(
    this_: *mut ze_advanced_subscriber_last_sample_miss_detection_options_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = ze_advanced_subscriber_last_sample_miss_detection_options_t {
            is_enabled: true,
            periodic_queries_period_ms: 0,
        }
    };
}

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
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract, for this write and the nested one.
    unsafe {
        (*this_).is_enabled = true;
        ze_advanced_subscriber_last_sample_miss_detection_options_default(
            &mut (*this_).last_sample_miss_detection,
        );
        (*this_).last_sample_miss_detection.is_enabled = false;
    }
}

/// Fill default advanced-subscriber options (zenoh-c
/// `ze_advanced_subscriber_options_default`, `zenoh_commons.h:5937`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_options_default(
    this_: *mut ze_advanced_subscriber_options_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract, for this write and the nested ones.
    unsafe {
        crate::sub::z_subscriber_options_default(&mut (*this_).subscriber_options);
        ze_advanced_subscriber_history_options_default(&mut (*this_).history);
        (*this_).history.is_enabled = false;
        ze_advanced_subscriber_recovery_options_default(&mut (*this_).recovery);
        (*this_).recovery.is_enabled = false;
        (*this_).query_timeout_ms = 0;
        (*this_).subscriber_detection = false;
        (*this_).subscriber_detection_metadata = std::ptr::null();
    }
}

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
type MissSlot = Arc<ListenerSet<CMissClosure>>;

/// Behind a `ze_owned_advanced_subscriber_t` handle.
struct AdvSubState {
    /// The engine the subscriber is declared on, the registry's or a node's, for what the
    /// subscriber's own host does not reach: the detection of publishers declares a liveliness
    /// subscriber beside it.
    engine: EngineHold,
    /// The identity of the session, which the liveliness subscriber the detection of publishers
    /// declares reports as its own ([`crate::sub::z_subscriber_id`]).
    zid: [u8; 16],
    /// The subscriber the session's engine hosts. Dropping it retracts everything it declared, in the
    /// order the runtime's own subscriber does, so an implicit `z_drop` and an explicit
    /// `ze_undeclare_advanced_subscriber` take the identical path.
    subscriber: EngineSubscriber<EngineHold>,
    /// The miss listeners the C side declares AFTER declaring this — see the
    /// module note on ordering.
    miss: MissSlot,
    /// R311y568 — the keyexpr this subscriber was declared under, so
    /// [`ze_advanced_subscriber_keyexpr`] can answer.
    keyexpr: crate::keyexpr::DeclaredKeyexpr,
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

/// The wz options one C `ze_advanced_subscriber_options_t` maps to.
///
/// # Safety
/// `options` must be null or a valid options struct.
unsafe fn advanced_subscriber_options(
    options: *const ze_advanced_subscriber_options_t,
) -> AdvancedSubscriberOptions {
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
        return out;
    }
    // SAFETY: the caller's contract, for every read below.
    unsafe {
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
                detection = detection.with_metadata(meta);
            }
            out.subscriber_detection = Some(detection);
        }
    }
    out
}

/// Deliver one wz [`Miss`] to every declared C miss listener.
///
/// A miss with no listener is silently dropped, which is upstream's behaviour
/// too: the listener is optional and the sample stream is unaffected by its
/// absence.
fn fire_miss(slot: &MissSlot, miss: &Miss) {
    let source = miss.source();
    let mut zid = [0u8; Z_ID_SIZE];
    let n = source.zid().len().min(zid.len());
    zid[..n].copy_from_slice(&source.zid()[..n]);
    let value = ze_miss_t {
        source: z_entity_global_id_t {
            zid: z_id_t { id: zid },
            eid: source.eid(),
        },
        nb: miss.nb(),
    };
    // Called with the set UNLOCKED (`snapshot`), so a listener that undeclares
    // itself from inside its own callback does not deadlock.
    for closure in slot.snapshot() {
        let Some(call) = closure.callback() else {
            continue;
        };
        let ctx = closure.context();
        // SAFETY: `call` is the C callback and `value` is valid for exactly
        // this call. An unwind out of it across `extern "C"` is UB and would
        // tear down the drive thread, so it is caught here.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            call(&value as *const ze_miss_t, ctx);
        }));
    }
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
        if callback.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_subscriber_state(session, key_expr, callback, options) } {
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
        if subscriber.is_null() || callback.is_null() {
            return Z_ENULL;
        }
        // The gravestone contract, written before any fallible work.
        // SAFETY: the caller's contract.
        unsafe { *subscriber = ze_owned_advanced_subscriber_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_subscriber_state(session, key_expr, callback, options) } {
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
/// subscriber on the session's engine, and the state a handle to it stands on. Consumes the moved
/// sample closure on every path.
///
/// # Safety
/// As [`ze_declare_advanced_subscriber`], with `callback` non-null.
unsafe fn declare_subscriber_state(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_advanced_subscriber_options_t,
) -> Result<Box<AdvSubState>, ZResult> {
    // Consume the moved closure FIRST (consume-on-all-paths, as
    // `crate::sub` documents): from here the `CClosure` owns the C
    // `drop(context)` responsibility, so every early return frees the
    // caller's context exactly as upstream does.
    // SAFETY: the caller's contract.
    let owned = unsafe { &mut (*callback)._this };
    let cclosure = Arc::new(CClosure::new(owned.context, owned.call, owned.drop));
    *owned = z_owned_closure_sample_t::null_value();

    // SAFETY: the caller's contract for both handles.
    let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
        keyexpr_str(key_expr)
    }) else {
        return Err(unsafe { not_there(session) });
    };
    let ke = ke.to_owned();
    if wz_session_core::keyexpr_canon::check_outbound_keyexpr_pico_safe(&ke).is_err() {
        return Err(Z_EINVAL);
    }
    let miss: MissSlot = Arc::new(ListenerSet::new());
    // SAFETY: the caller's contract.
    let opts = unsafe { advanced_subscriber_options(options) };
    // The session's engine, the registry's or a node's: a node's data plane hosts the
    // subscription, its face the liveliness, and the history and the recovery are queries of its
    // face.
    let engine = held.engine();
    let subscriber = {
        let miss = miss.clone();
        let inner = crate::sub::make_subscriber_callback(cclosure);
        EngineSubscriber::declare_with_miss_listener(
            &engine,
            ke.clone(),
            opts,
            // A delivery reads as `&SampleRef<'_>`, lent or held, so the two planes share one
            // marshal.
            move |sample: Delivery<'_>| inner(&sample.view()),
            move |m: Miss| fire_miss(&miss, &m),
        )
    }
    .map_err(|refused| match refused {
        // A bound that asks for nothing is the caller's, as upstream's own builder refuses it.
        HostError::HistoryBoundZero { .. } => Z_EINVAL,
        // The code this ABI gives every declaration whose id space is spent.
        HostError::IdsExhausted => Z_EUNAVAILABLE,
        _ => Z_EGENERIC,
    })?;
    let mut boxed = Box::new(AdvSubState {
        engine,
        zid: held.zid(),
        subscriber,
        miss,
        keyexpr: crate::keyexpr::DeclaredKeyexpr::new(ke),
    });
    // Bind AFTER boxing — the state is at its final address only here.
    boxed.keyexpr.bind();
    Ok(boxed)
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
            Some(state) => state.keyexpr.as_loaned(),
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
/// this crate already exports — into a LOCAL handle that is then discarded, the
/// same background construction the rest of the crate uses. The subscription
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
    let mut sink = z_owned_subscriber_t::null_value();
    // SAFETY: the caller's contract, delegated.
    unsafe { ze_advanced_subscriber_detect_publishers(subscriber, &mut sink, callback, options) }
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
        if this_.is_null() {
            return Z_OK;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_)._this.handle };
        if !handle.is_null() {
            // SAFETY: a live `Box<AdvSubState>` this crate leaked; its `Drop`
            // retracts the declaration and releases the last closure reference.
            drop(unsafe { Box::from_raw(handle as *mut AdvSubState) });
            // SAFETY: the caller's contract.
            unsafe { (*this_)._this = ze_owned_advanced_subscriber_t::null_value() };
        }
        Z_OK
    })
}

/// Drop an advanced subscriber (zenoh-c `ze_advanced_subscriber_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved advanced subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_subscriber_drop(this_: *mut ze_moved_advanced_subscriber_t) {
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
/// notifications, and it is also what releases the last `Arc<CMissClosure>` —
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
        if callback.is_null() {
            return Z_ENULL;
        }
        // Consume the moved closure FIRST.
        // SAFETY: the caller's contract.
        let owned = unsafe { &mut (*callback)._this };
        let cclosure = Arc::new(CMissClosure::new(owned.context, owned.call, owned.drop));
        *owned = ze_owned_closure_miss_t::null_value();

        if listener.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *listener = ze_owned_sample_miss_listener_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { adv_sub_state(subscriber) }) else {
            return Z_ENULL;
        };
        let id = state.miss.insert(cclosure);
        let boxed = Box::new(MissListenerState {
            slot: state.miss.clone(),
            id,
        });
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
/// [`MissListenerState`] — a state whose only job is to be dropped by a call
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
        if callback.is_null() {
            return Z_ENULL;
        }
        // Consume the moved closure FIRST, so an early return still runs the C
        // `drop(context)` exactly once.
        // SAFETY: the caller's contract.
        let owned = unsafe { &mut (*callback)._this };
        let cclosure = Arc::new(CMissClosure::new(owned.context, owned.call, owned.drop));
        *owned = ze_owned_closure_miss_t::null_value();

        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { adv_sub_state(subscriber) }) else {
            return Z_ENULL;
        };
        // The id is not kept: no handle exists to remove it, which is what
        // "background" means.
        let _ = state.miss.insert(cclosure);
        Z_OK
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
        if this_.is_null() {
            return Z_OK;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_)._this.handle };
        if !handle.is_null() {
            // SAFETY: a live `Box<MissListenerState>` this crate leaked; its
            // `Drop` removes this listener's entry and releases the C closure.
            drop(unsafe { Box::from_raw(handle as *mut MissListenerState) });
            // SAFETY: the caller's contract.
            unsafe { (*this_)._this = ze_owned_sample_miss_listener_t::null_value() };
        }
        Z_OK
    })
}

/// Drop a sample-miss listener (zenoh-c `ze_sample_miss_listener_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved listener.
#[no_mangle]
pub unsafe extern "C" fn ze_sample_miss_listener_drop(this_: *mut ze_moved_sample_miss_listener_t) {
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
/// spelled by `wz_ext_pubsub::advanced_ke::publisher_detection_ke`, the one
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
        if callback.is_null() {
            return Z_ENULL;
        }
        // Consume the moved closure FIRST.
        // SAFETY: the caller's contract.
        let owned = unsafe { &mut (*callback)._this };
        let cclosure = CClosure::new(owned.context, owned.call, owned.drop);
        *owned = z_owned_closure_sample_t::null_value();

        if liveliness_subscriber.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *liveliness_subscriber = z_owned_subscriber_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { adv_sub_state(subscriber) }) else {
            return Z_ENULL;
        };
        let ke = wz_ext_pubsub::advanced_ke::publisher_detection_ke(state.subscriber.keyexpr());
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
        // are spent, which this ABI answers as it answers every declaration it cannot number.
        let sink = LivelinessSink::shared(crate::liveliness::make_liveliness_callback(Arc::new(
            cclosure,
        )));
        let row = match state.engine.declare_entity_on_wire(
            &ke,
            WireKey::literal(),
            None,
            EntityOrder::LivelinessSubscriber { history, sink },
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::NoEntityId) => return Z_EUNAVAILABLE,
            Err(_) => return Z_EGENERIC,
        };
        let handle = state_handle(
            SubscriberHolder {
                engine: state.engine.clone(),
                row,
                zid: state.zid,
            },
            ke,
        );
        // SAFETY: `liveliness_subscriber` was checked non-null above.
        unsafe { *liveliness_subscriber = z_owned_subscriber_t::from_handle(handle) };
        Z_OK
    })
}

// The self-consistency half of the layout contract, exactly as `crate::abi`
// documents: these catch a mistake in THIS file, and the C-compiler probe in
// Layer C1cc / C1ce catches the header moving underneath it.
const _: () = {
    use std::mem::{align_of, size_of};
    assert!(size_of::<z_entity_global_id_t>() == 20);
    assert!(align_of::<z_entity_global_id_t>() == 4);
    assert!(size_of::<ze_miss_t>() == 24);
    assert!(align_of::<ze_miss_t>() == 4);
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

    /// A sample refused for want of a time, or dropped past its deadline on a kept session, is an
    /// error to the C caller; every other outcome of an advanced put stays best-effort, as it was.
    /// Turned red by an expiry answered `Z_OK` with the best-effort refusals.
    #[test]
    fn a_sample_refused_for_want_of_a_time_or_expired_is_an_error_of_the_put() {
        assert_eq!(advanced_put_code(Ok(3)), Z_OK);
        assert_eq!(advanced_put_code(Ok(0)), Z_OK);
        assert_eq!(
            advanced_put_code(Err(PublishError::TransportUnavailable)),
            Z_OK
        );
        assert_eq!(advanced_put_code(Err(PublishError::ExceedsCapacity)), Z_OK);
        assert_eq!(
            advanced_put_code(Err(PublishError::ClockUntrusted)),
            Z_EGENERIC
        );
        assert_eq!(
            advanced_put_code(Err(PublishError::TimestampExhausted)),
            Z_EGENERIC
        );
        assert_eq!(
            advanced_put_code(Err(PublishError::Expired)),
            Z_EGENERIC,
            "a blocking sample dropped past its deadline is told, as the ordinary publish tells it"
        );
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

    /// R2814 — both listener forms land in the subscriber's set, and a
    /// retracted owned listener removes only itself. The zenoh-pico twin of
    /// this test grades the same set through pico's entry points; this ABI
    /// had the same one-slot adapter, so it carries the same witness.
    ///
    /// # Control
    ///
    /// Making `ListenerSet::insert` clear the map first (the one-slot shape
    /// this replaced) reds the count after the second owned listener.
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn miss_listeners_join_the_set_and_leave_it_one_at_a_time() {
        let shared = Arc::new(
            SharedSession::new(
                wz_runtime_tokio::runtime_impl::TokioTime::new(),
                [0x11; 16].into(),
                wz_session_core::policy::SessionPolicy::of_original(crate::session::STANDS_IN_FOR),
            )
            .expect("test host entropy"),
        );
        let subscriber = EngineSubscriber::declare(
            &shared.as_engine(),
            "demo/data",
            AdvancedSubscriberOptions::new(),
            |_| {},
        )
        .expect("a plain subscriber declares on a session with no face");
        let mut state = Box::new(AdvSubState {
            engine: shared.as_engine(),
            zid: [0x11; 16],
            subscriber,
            miss: Arc::new(ListenerSet::new()),
            keyexpr: crate::keyexpr::DeclaredKeyexpr::new("demo/data".to_owned()),
        });
        state.keyexpr.bind();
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
        assert_eq!((rc, miss.snapshot().len()), (Z_OK, 1));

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
            miss.snapshot().len(),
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
            miss.snapshot().len(),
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
        }
    }

    /// How many detections and drops the detection closure below saw.
    #[cfg(feature = "engine-tokio")]
    static DETECTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    #[cfg(feature = "engine-tokio")]
    static DETECTION_DROPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// A detection callback that counts the tokens it is told of.
    #[cfg(feature = "engine-tokio")]
    unsafe extern "C" fn count_detection(
        _sample: *const crate::abi::z_loaned_sample_t,
        _context: *mut c_void,
    ) {
        DETECTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A detection closure's drop that counts its runs.
    #[cfg(feature = "engine-tokio")]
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
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn the_detection_of_publishers_subscribes_through_the_port() {
        use std::sync::atomic::Ordering;
        let mut resources = wz_capi_core::faces::SessionResources::under(
            wz_session_core::policy::SessionPolicy::of_original(crate::session::STANDS_IN_FOR),
        );
        resources.liveliness_to_self = true;
        let shared = Arc::new(
            SharedSession::new_with_resources(
                wz_runtime_tokio::runtime_impl::TokioTime::new(),
                [0x12; 16].into(),
                resources,
            )
            .expect("test host entropy"),
        );
        let engine = shared.as_engine();
        let subscriber = EngineSubscriber::declare(
            &engine,
            "demo/detect",
            AdvancedSubscriberOptions::new(),
            |_| {},
        )
        .expect("a plain subscriber declares on a session with no face");
        let mut state = Box::new(AdvSubState {
            engine: Arc::clone(&engine),
            zid: [0x12; 16],
            subscriber,
            miss: Arc::new(ListenerSet::new()),
            keyexpr: crate::keyexpr::DeclaredKeyexpr::new("demo/detect".to_owned()),
        });
        state.keyexpr.bind();
        let mut owned = ze_owned_advanced_subscriber_t::null_value();
        owned.handle = Box::into_raw(state) as Handle;
        let loaned = &owned as *const ze_owned_advanced_subscriber_t
            as *const ze_loaned_advanced_subscriber_t;

        DETECTED.store(0, Ordering::SeqCst);
        DETECTION_DROPS.store(0, Ordering::SeqCst);
        let mut callback = z_moved_closure_sample_t {
            _this: z_owned_closure_sample_t {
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
                .declare_entity_on_wire(key, WireKey::literal(), None, EntityOrder::Token)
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
        // SAFETY: the subscriber's handle is live, and reclaimed once.
        unsafe {
            let mut moved = ze_moved_advanced_subscriber_t { _this: owned };
            ze_undeclare_advanced_subscriber(&mut moved);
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
                advanced_subscriber_options(&options),
                advanced_subscriber_options(core::ptr::null()),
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
        let off = unsafe { advanced_subscriber_options(&options) };
        assert!(
            off.subscriber_detection.is_none(),
            "the default asks for no detection"
        );

        options.subscriber_detection = true;
        // SAFETY: as above.
        let on = unsafe { advanced_subscriber_options(&options) };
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
        let mapped = unsafe { advanced_publisher_options(&options) };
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
}
