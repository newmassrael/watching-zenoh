// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z_put` — the session-level publish.
//!
//! ## R311y545 — the options structs are DECLARED here, not `void*`
//!
//! `z_put_options_t` and `z_delete_options_t` are TRANSPARENT in upstream's
//! header (`zenoh_commons.h:927-970` / `732-761`): the C side stack-allocates
//! one, calls `*_options_default` on it, then assigns to its fields. Until this
//! round both entry points took `*mut c_void` and neither `_options_default`
//! existed, so a program that used the documented shape did not LINK — the
//! sibling `z_publisher_*` structs were declared and their fields ignored,
//! which is a different and milder failure.
//!
//! No upstream example passes these (`z_put.c` and `z_delete.c` both pass
//! `NULL`), which is why the gap survived the 29-of-29 link census: a census
//! measures the programs that exist. They are declared with the SAME fields in
//! the SAME order and Rust computes the layout, exactly as the publisher plane
//! does, and the sibling footprint gate measures both against the installed
//! header.

use std::ffi::c_void;

use wz_runtime_tokio::session::PublishOptions;
use wz_session_core::locality::Locality;
use wz_session_core::sample::SampleKind;

use crate::abi::{z_loaned_keyexpr_t, z_loaned_session_t, z_moved_bytes_t, z_moved_encoding_t};
use crate::bytes::{publish_outbound, take_outbound, take_payload};
use crate::ffi::guarded;
use crate::keyexpr::keyexpr_str;
use crate::publisher::{
    congestion_from_c, priority_from_c, z_congestion_control_t, z_priority_t, zc_locality_t,
    ZC_LOCALITY_ANY, Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DATA,
};
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
use crate::publisher::{z_reliability_t, Z_RELIABILITY_RELIABLE};
#[cfg(feature = "router-node")]
use crate::result::Z_EUNAVAILABLE;
use crate::result::{publish_refusal, ZResult, Z_ENULL, Z_OK};
use crate::session::{session_handle, SessionHandle};
use crate::statement::PublishStatement;

/// Options for `z_put` (`zenoh_commons.h:927-970`).
#[repr(C)]
pub struct z_put_options_t {
    /// Encoding of the message.
    pub encoding: *mut z_moved_encoding_t,
    /// Congestion control to apply when routing this message.
    pub congestion_control: z_congestion_control_t,
    /// Priority of this message.
    pub priority: z_priority_t,
    /// Bypass batching for lower latency.
    pub is_express: bool,
    /// Timestamp of this message — a BORROWED `const z_timestamp_t*`, null for
    /// "unstamped". READ since R311y557 (see `put_options` below).
    pub timestamp: *const c_void,
    /// Put reliability. Present only under `Z_FEATURE_UNSTABLE_API`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub reliability: z_reliability_t,
    /// Allowed destination of this message.
    pub allowed_destination: zc_locality_t,
    /// Source info. Present only under `Z_FEATURE_UNSTABLE_API`.
    ///
    /// R311y563 — READ and CONSUMED. The prior note said honouring it "would
    /// need the source-info family first"; that family is
    /// [`crate::source_info`] now.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub source_info: *const crate::source_info::z_source_info_t,
    /// Attachment to carry alongside the payload.
    pub attachment: *mut z_moved_bytes_t,
}

/// Options for `z_delete` (`zenoh_commons.h:732-761`).
///
/// No encoding and no attachment: a Del body carries neither
/// (`_z_msg_del_t`), and upstream's struct reflects that.
#[repr(C)]
pub struct z_delete_options_t {
    /// Congestion control to apply when routing this delete.
    pub congestion_control: z_congestion_control_t,
    /// Priority of the delete message.
    pub priority: z_priority_t,
    /// Bypass batching for lower latency.
    pub is_express: bool,
    /// Timestamp of this message — READ since R311y557, as on
    /// [`z_put_options_t`].
    pub timestamp: *const c_void,
    /// Delete reliability. Present only under `Z_FEATURE_UNSTABLE_API`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub reliability: z_reliability_t,
    /// Allowed destination of this message.
    pub allowed_destination: zc_locality_t,
}

/// Map zenoh-c's `zc_locality_t` onto wz's [`Locality`].
///
/// R311y554. The three constants agree numerically across zenoh-c
/// (`ZC_LOCALITY_ANY` = 0, `zenoh_commons.h:273-286`), zenoh-pico
/// (`Z_LOCALITY_ANY` = 0, `vendor/zenoh-pico/include/zenoh-pico/api/constants.h:66-68`)
/// and wz (`Locality::Any` = 0) — which is worth stating explicitly, and
/// pinning by test, because the sibling ABIs do NOT always agree: R311y545
/// found `z_congestion_control_t` INVERTED between them. An agreement that has
/// been checked is a different thing from one that has been assumed.
///
/// An unrecognized value takes zenoh-c's own default rather than rejecting: the
/// field is a plain `c_int` on this ABI, so a caller can hand over anything, and
/// upstream's `z_put_options_default` writes `ZC_LOCALITY_ANY`.
pub(crate) fn locality_from_c(value: zc_locality_t) -> Locality {
    match value {
        crate::publisher::ZC_LOCALITY_SESSION_LOCAL => Locality::SessionLocal,
        crate::publisher::ZC_LOCALITY_REMOTE => Locality::Remote,
        _ => Locality::Any,
    }
}

/// `Locality::Any`, which is what `z_put_options_default` writes into
/// `allowed_destination` and what upstream therefore does when a caller passes
/// NULL options.
///
/// R311y554 — this was `Locality::Remote` for six rounds, and NOT because
/// `Any` was wrong on the wire: `Session::publish` drained the fires it staged
/// on the CALLER's thread, so a local-capable `z_put` from a C thread would run
/// a subscriber callback concurrently with the drive thread running the same C
/// context, which the premise then behind `unsafe impl Sync for CClosure` in
/// [`crate::sub`] forbade. The pin was a soundness workaround wearing a fidelity
/// argument, and R311y554 removed it by staging local fires for the drive task.
///
/// R3069 -- and that premise was wz's own, so the staging is withdrawn for this
/// ABI: the real library runs a same-session delivery inside the `z_put`, on the
/// calling thread, and a C program written for it tolerates a callback on either
/// thread. The field means what the caller said, and the callback runs where
/// zenoh-c's does ([`wz_runtime_tokio::session::LocalDeliveryDrain::Caller`],
/// chosen by [`crate::session::z_open`]).
fn put_options() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Any)
        .with_priority(priority_from_c(Z_PRIORITY_DATA))
        .with_congestion_control(congestion_from_c(Z_CONGESTION_CONTROL_DROP))
        .with_express(false)
}

/// The Del-kind counterpart, with the same locality default and for the same
/// reason.
fn delete_options() -> PublishOptions<'static> {
    put_options().with_kind(SampleKind::Del)
}

/// Fold a `z_put_options_t` into the wz publish bundle, and the attachment it moved in, which
/// the caller keeps while the publish borrows it ([`attached`]).
///
/// # Safety
/// `options` must be null or a valid put-options struct whose `encoding` /
/// `attachment` fields are null or valid moved values.
unsafe fn resolve_put_options(
    options: *mut z_put_options_t,
) -> (PublishOptions<'static>, Option<Vec<u8>>) {
    let base = put_options();
    if options.is_null() {
        return (base, None);
    }
    // SAFETY: the caller's contract.
    let opts = unsafe { &mut *options };
    let qos = base
        .with_priority(priority_from_c(opts.priority))
        .with_congestion_control(congestion_from_c(opts.congestion_control))
        .with_express(opts.is_express)
        // R311y554 — HONOURED, no longer read for layout.
        .with_locality(locality_from_c(opts.allowed_destination));
    // R2947 — reliability, as upstream's `z_put` folds it (unstable arm only,
    // where the field exists).
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    let qos = qos.with_reliability(crate::publisher::reliability_from_c(opts.reliability));
    // SAFETY: as above. TAKEN — an encoding may be heap-owned since R311y564
    // (`z_encoding_from_str`), so a read would leak the caller's label and leave
    // their owned value non-null.
    let with_encoding = match unsafe { crate::encoding::take_moved_encoding(opts.encoding) } {
        Some(hint) => qos.with_encoding(hint),
        None => qos,
    };
    // R311y557 — the TIMESTAMP, which was carried for layout only until the
    // `z_timestamp_t` family existed to point at. NULL is upstream's "unstamped"
    // and is what `z_put_options_default` writes, so the common path is
    // unchanged; a caller that minted one with `z_timestamp_new` now has it on
    // the wire (the `MsgPut` T-flag) and in this session's own loopback sample.
    // SAFETY: the caller's contract for the pointer.
    let with_timestamp = match unsafe { crate::timestamp::timestamp_hint(opts.timestamp) } {
        Some(hint) => with_encoding.with_timestamp(hint),
        None => with_encoding,
    };
    // R311y563 — the SOURCE INFO. Taken, not read: upstream types this field
    // `z_moved_source_info_t*`, so the call transfers ownership and the take
    // must happen on every path (it is unconditional here, before the
    // attachment's own take, so neither can be skipped).
    // SAFETY: the caller's contract for the pointer.
    // R311y563 — the two arms exist because upstream gates the FIELD, not just
    // the functions: `source_info` sits behind `#if defined(Z_FEATURE_UNSTABLE_API)`
    // in every option struct, so on the no-unstable arm there is nothing to read
    // and `crate::source_info` is not compiled at all. Binding the value once and
    // branching HERE keeps the rest of the fold arm-independent, which is what a
    // `#[cfg]` in the middle of an expression cannot do.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    // SAFETY: the caller's contract for the pointer.
    let taken_source_info = unsafe { crate::source_info::borrowed_source_info(opts.source_info) };
    #[cfg(feature = "zenoh-c-no-unstable-api")]
    let taken_source_info: Option<wz_session_core::sample::SourceInfo> = None;
    let with_source_info = match taken_source_info {
        Some(info) => with_timestamp.with_source_info(info),
        None => with_timestamp,
    };
    // SAFETY: as above. TAKEN — upstream documents every owned options field as
    // consumed on return.
    (with_source_info, unsafe { take_payload(opts.attachment) })
}

/// `publish` carrying `attachment`, which the caller keeps for as long as the publish runs.
fn attached<'a>(publish: PublishOptions<'a>, attachment: Option<&'a [u8]>) -> PublishOptions<'a> {
    match attachment {
        Some(blob) => publish.with_attachment(blob),
        None => publish,
    }
}

/// Fold a `z_delete_options_t` into the wz publish bundle.
///
/// # Safety
/// `options` must be null or a valid delete-options struct.
unsafe fn resolve_delete_options(options: *const z_delete_options_t) -> PublishOptions<'static> {
    let base = delete_options();
    if options.is_null() {
        return base;
    }
    // SAFETY: the caller's contract.
    let opts = unsafe { &*options };
    let qos = base
        .with_priority(priority_from_c(opts.priority))
        .with_congestion_control(congestion_from_c(opts.congestion_control))
        .with_express(opts.is_express)
        // R311y554 — HONOURED, as on the put side.
        .with_locality(locality_from_c(opts.allowed_destination));
    // R2947 — reliability, as on the put side.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    let qos = qos.with_reliability(crate::publisher::reliability_from_c(opts.reliability));
    // R311y557 — and the timestamp, as on the put side. A Del body carries the
    // same T-flag a Put does, which is what lets a storage backend order a
    // deletion against the value it deletes.
    // SAFETY: the caller's contract for the pointer.
    match unsafe { crate::timestamp::timestamp_hint(opts.timestamp) } {
        Some(hint) => qos.with_timestamp(hint),
        None => qos,
    }
}

/// Fill in the default put options (zenoh-c `z_put_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_put_options_default(this_: *mut z_put_options_t) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = z_put_options_t {
            encoding: std::ptr::null_mut(),
            congestion_control: Z_CONGESTION_CONTROL_DROP,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            timestamp: std::ptr::null(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            reliability: Z_RELIABILITY_RELIABLE,
            allowed_destination: ZC_LOCALITY_ANY,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: std::ptr::null_mut(),
            attachment: std::ptr::null_mut(),
        }
    };
}

/// Fill in the default delete options (zenoh-c `z_delete_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_delete_options_default(this_: *mut z_delete_options_t) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = z_delete_options_t {
            congestion_control: Z_CONGESTION_CONTROL_DROP,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            timestamp: std::ptr::null(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            reliability: Z_RELIABILITY_RELIABLE,
            allowed_destination: ZC_LOCALITY_ANY,
        }
    };
}

/// Publish `payload` on `key_expr` (zenoh-c `z_put`).
///
/// The payload is CONSUMED, per zenoh-c's own doc ("the value to put (consumed
/// upon function return)"), whether or not the publish succeeds — so a caller
/// cannot reuse it either way, which is what upstream does. The options'
/// owned fields go the same way, which is why they are resolved BEFORE the
/// handle null check.
///
/// # Safety
/// `session` and `key_expr` must be valid loaned handles; `payload` must be a
/// valid moved bytes; `options` must be null or a valid put-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_put(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_put_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a put that states nothing beyond its options.
    unsafe {
        put_stated(
            session,
            key_expr,
            payload,
            options,
            Ok(PublishStatement::default()),
        )
    }
}

/// The body of [`z_put`], for a put that may state more than the options do. `statement` is what
/// the call stated or the code its refusal answers; it is read after the payload and the options'
/// owned fields are taken, so a refused put consumes them as a sent one does.
///
/// # Safety
/// As [`z_put`].
pub(crate) unsafe fn put_stated(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_put_options_t,
    statement: Result<PublishStatement, ZResult>,
) -> ZResult {
    guarded(|| {
        // The payload is taken FIRST and unconditionally: zenoh-c specifies it as
        // consumed on return, so leaving it alive on an error path would hand the
        // caller a value upstream would have invalidated — a divergence that only
        // shows up as a double free in their code, not ours.
        // SAFETY: the caller's contract.
        let payload = unsafe { take_outbound(payload) };
        // SAFETY: the caller's contract for the options struct.
        let (publish, attachment) = unsafe { resolve_put_options(options) };
        let publish = attached(publish, attachment.as_deref());
        let statement = match statement {
            Ok(statement) => statement,
            Err(refusal) => return refusal,
        };
        let (Some(held), Some(keyexpr), Some(payload)) = (
            // SAFETY: the caller's contract for both handles.
            unsafe { session_handle(session) },
            unsafe { keyexpr_str(key_expr) },
            payload,
        ) else {
            return Z_ENULL;
        };
        // The QoS the configuration gives the key, over what the call states.
        let publish = held.publication_options(keyexpr, publish);
        // A large plain payload the session copies into its provider, so that a peer that
        // negotiated shared memory is sent its descriptor.
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        let promoted = crate::shm::promoted_put(held, &payload);
        // A build without `router-node` holds the registry alone, and the match has the one arm.
        #[cfg_attr(
            not(feature = "router-node"),
            allow(clippy::infallible_destructuring_match)
        )]
        let state = match held {
            SessionHandle::Registry(state) => state,
            // A node names every key whole on the wire, so a declared key is published by its
            // text, and a payload in shared memory goes out as its descriptor to a face that
            // negotiated shared memory.
            #[cfg(feature = "router-node")]
            SessionHandle::Node(node) => {
                // The node writes to its faces by its own tables and reads none of what a
                // statement asks of the links, so it answers that it does not carry the call
                // instead of sending it as if it had not been stated.
                if statement != PublishStatement::default() {
                    return Z_EUNAVAILABLE;
                }
                #[cfg(all(
                    feature = "zenoh-c-shared-memory",
                    not(feature = "zenoh-c-no-unstable-api")
                ))]
                if let Some(handle) = promoted {
                    return node_publish_handle(node, keyexpr, handle, &publish);
                }
                return node_publish_payload(node, keyexpr, &payload, &publish);
            }
        };
        let publish = statement.apply(publish);
        // R311y564 — a keyexpr that carries a DECLARATION publishes aliased, the
        // bandwidth saving `z_declare_keyexpr` exists to enable. Undeclared
        // views take the literal path, which is every keyexpr this crate could
        // build before the owned family shipped. A payload that is a chunk of
        // shared memory goes out as its descriptor on either (R3059).
        // SAFETY: the caller's contract for the handle.
        let mapping = unsafe { crate::keyexpr::keyexpr_mapping(key_expr) };
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        if let Some(handle) = promoted {
            return match publish_promoted(&state.shared, keyexpr, mapping, handle, &publish) {
                Ok(_) => Z_OK,
                Err(why) => publish_refusal(why),
            };
        }
        let sent = publish_outbound(&state.shared, keyexpr, mapping, payload, &publish);
        match sent {
            Ok(_) => Z_OK,
            // The only fan-out failure is a message too large to send (a payload
            // past the session's cap, or a key the bounded codec cannot carry): a
            // condition of the value, not of the network, and it has a code of its
            // own. Nothing left and no sequence number was used.
            Err(why) => publish_refusal(why),
        }
    })
}

/// [`node_publish`] for a payload as a put holds it: the bytes, or a chunk of shared memory, which
/// the node sends as its descriptor to a face that negotiated shared memory and as its bytes to
/// any other (`RouterState::publish_shm`).
#[cfg(feature = "router-node")]
pub(crate) fn node_publish_payload(
    node: &wz_capi_core::drive::RouterState,
    keyexpr: &str,
    payload: &crate::bytes::Outbound,
    options: &wz_runtime_tokio::session::PublishOptions,
) -> ZResult {
    match payload {
        crate::bytes::Outbound::Bytes(bytes) => {
            node_publish(node.forwarder(), keyexpr, bytes, options)
        }
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        crate::bytes::Outbound::Chunk(chunk) => {
            match node.publish_shm(keyexpr, chunk.send_handle(), options) {
                Ok(()) => Z_OK,
                Err(_) => publish_refusal(wz_capi_core::faces::FanoutError::ExceedsCapacity),
            }
        }
    }
}

/// Publish a put whose payload the session copied into its provider, as the node publishes a
/// buffer of shared memory: its descriptor to a face that negotiated shared memory, and its bytes
/// to any other and to the node's own subscribers (`RouterState::publish_shm`).
#[cfg(all(
    feature = "router-node",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) fn node_publish_handle(
    node: &wz_capi_core::drive::RouterState,
    keyexpr: &str,
    handle: wz_session_core::extshm::ShmSendHandle,
    options: &wz_runtime_tokio::session::PublishOptions,
) -> ZResult {
    match node.publish_shm(keyexpr, handle, options) {
        Ok(()) => Z_OK,
        Err(_) => publish_refusal(wz_capi_core::faces::FanoutError::ExceedsCapacity),
    }
}

/// Publish a put whose payload the session copied into its provider, on the registry: the
/// descriptor to each face that negotiated shared memory, the bytes to every other face and to
/// the session's own subscribers, under the declared id where the key was declared (`mapping`).
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) fn publish_promoted(
    shared: &wz_capi_core::faces::SharedSession,
    keyexpr: &str,
    mapping: Option<wz_session_core::wire_id::ExprId>,
    handle: wz_session_core::extshm::ShmSendHandle,
    options: &PublishOptions,
) -> Result<usize, wz_capi_core::faces::FanoutError> {
    let wire = mapping.map_or_else(
        wz_capi_core::faces::WireKey::literal,
        wz_capi_core::faces::WireKey::aliased_whole,
    );
    shared.publish_shm_handle_on_wire_all(keyexpr, &wire, handle, options)
}

/// Publish `payload` on `keyexpr` as the session of `node`: to the subscribers it hosts and to
/// the faces whose subscriptions match, as the partition of its south lets the message pass. The
/// node's refusal (a codec that cannot build the message, or a message longer than the node may
/// send, both decided before any face is sent it) is the one the registry reports, a message too
/// large to send.
#[cfg(feature = "router-node")]
pub(crate) fn node_publish(
    forwarder: &wz_runtime_tokio::router_forward::RouterForwarder,
    keyexpr: &str,
    payload: &[u8],
    options: &wz_runtime_tokio::session::PublishOptions,
) -> ZResult {
    match forwarder.publish_with(keyexpr, payload, options) {
        Ok(()) => Z_OK,
        Err(_) => publish_refusal(wz_capi_core::faces::FanoutError::ExceedsCapacity),
    }
}

/// Delete the data behind `key_expr` (zenoh-c `z_delete`).
///
/// ONE export, and it is not padding: it is the only way a program on this ABI
/// can put a **Del** on the wire, so it is what turns
/// [`z_sample_kind`](crate::sample::z_sample_kind) from a value only a damaged
/// build can distinguish into one a real exchange does. A foreign subscriber
/// that prints DELETE for this and PUT for `z_put` has decided the mapping from
/// outside wz.
///
/// The payload argument that `z_put` carries is absent by construction:
/// `PublishOptions::del` ignores it, matching pico's `_z_n_msg_make_push_del`,
/// which carries no payload field at all.
///
/// # Safety
/// `session` and `key_expr` must be valid loaned handles; `options` must be
/// null or a valid delete-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_delete(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_delete_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a delete that states nothing beyond its options.
    unsafe { delete_stated(session, key_expr, options, Ok(PublishStatement::default())) }
}

/// The body of [`z_delete`], for a delete that may state more than the options do; `statement`
/// is read as [`put_stated`] reads its own.
///
/// # Safety
/// As [`z_delete`].
pub(crate) unsafe fn delete_stated(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_delete_options_t,
    statement: Result<PublishStatement, ZResult>,
) -> ZResult {
    guarded(|| {
        // A delete owns nothing to consume, so the refusal is read first: it does not depend on
        // the handles.
        let statement = match statement {
            Ok(statement) => statement,
            Err(refusal) => return refusal,
        };
        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(keyexpr)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract for the options struct.
        let publish = unsafe { resolve_delete_options(options) };
        // The QoS the configuration gives the key, over what the call states, as on a put.
        let publish = held.publication_options(keyexpr, publish);
        // A build without `router-node` holds the registry alone, and the match has the one arm.
        #[cfg_attr(
            not(feature = "router-node"),
            allow(clippy::infallible_destructuring_match)
        )]
        let state = match held {
            SessionHandle::Registry(state) => state,
            // A delete takes the route a put to its key would.
            #[cfg(feature = "router-node")]
            SessionHandle::Node(node) => {
                // As a put: the node reads no statement about links.
                if statement != PublishStatement::default() {
                    return Z_EUNAVAILABLE;
                }
                return node_publish(node.forwarder(), keyexpr, &[], &publish);
            }
        };
        let publish = statement.apply(publish);
        // The DEL half of the same aliasing choice — see `z_put`.
        // SAFETY: the caller's contract for the handle.
        let sent = match unsafe { crate::keyexpr::keyexpr_mapping(key_expr) } {
            Some(mapping) => state
                .shared
                .publish_aliased_all(mapping, None, &[], &publish),
            None => state.shared.publish_all(keyexpr, &[], &publish),
        };
        match sent {
            Ok(_) => Z_OK,
            Err(why) => publish_refusal(why),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `z_put_options_t` whose owned fields are all null, so it can be
    /// resolved in a unit test without a session — the caller supplies only the
    /// field under test.
    fn put_options_struct(allowed_destination: zc_locality_t) -> z_put_options_t {
        z_put_options_t {
            encoding: std::ptr::null_mut(),
            congestion_control: Z_CONGESTION_CONTROL_DROP,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            timestamp: std::ptr::null(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            reliability: Z_RELIABILITY_RELIABLE,
            allowed_destination,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: std::ptr::null_mut(),
            attachment: std::ptr::null_mut(),
        }
    }

    /// R311y554 — the successor to R311y552's `..._is_remote_only` guard, which
    /// asserted the OPPOSITE of this and was right to, for as long as its
    /// premise held.
    ///
    /// That premise was never about fidelity: `unsafe impl Sync for CClosure`
    /// (`crate::sub`) then rested on the C application thread never invoking
    /// `call`, and until R311y554 the only thing keeping it true was that these
    /// publishes were `Remote`, so `Session::publish` stayed out of the branch
    /// that drains staged fires ON THE CALLER'S THREAD. y552 attempted the fan
    /// split, measured the race, and reverted — correctly.
    ///
    /// What changed then was the drain, not the argument:
    /// [`wz_runtime_tokio::session::LocalDeliveryDrain::DriveTask`], so the C
    /// thread staged and returned and the drive task drained. R3069 withdrew the
    /// premise itself for this ABI (see `crate::sub`): the real library runs the
    /// callback on the calling thread, so the node's local plane drains there.
    /// The assertions below are on options, and hold under either drain.
    ///
    /// The assertions are on RESOLVED options rather than on the constants, so
    /// they catch the change wherever it is made.
    #[test]
    fn every_publish_default_this_crate_issues_is_the_upstream_any_default() {
        for (label, opts) in [
            ("z_put default", put_options()),
            ("z_delete default", delete_options()),
            (
                "z_publisher_put default",
                crate::publisher::publisher_put_options(),
            ),
        ] {
            assert_eq!(
                opts.allowed_destination,
                Locality::Any,
                "{label}: upstream's `*_options_default` writes ZC_LOCALITY_ANY, \
                 so a NULL-options call must resolve to Any",
            );
        }
    }

    /// R311y554 — the C field reaches the publish bundle, on all three values.
    ///
    /// A table over the whole enum rather than one probe: a mapping tested only
    /// at its default cannot tell a working `match` from a constant.
    #[test]
    fn put_and_delete_options_carry_the_callers_allowed_destination() {
        for (c_value, expected) in [
            (crate::publisher::ZC_LOCALITY_ANY, Locality::Any),
            (
                crate::publisher::ZC_LOCALITY_SESSION_LOCAL,
                Locality::SessionLocal,
            ),
            (crate::publisher::ZC_LOCALITY_REMOTE, Locality::Remote),
        ] {
            let mut o = put_options_struct(c_value);
            // SAFETY: a live local whose owned fields are all null.
            let (resolved, _) = unsafe { resolve_put_options(&mut o) };
            assert_eq!(
                resolved.allowed_destination, expected,
                "z_put_options_t.allowed_destination = {c_value} must resolve to {expected:?}",
            );

            let d = z_delete_options_t {
                congestion_control: Z_CONGESTION_CONTROL_DROP,
                priority: Z_PRIORITY_DATA,
                is_express: false,
                timestamp: std::ptr::null(),
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                reliability: Z_RELIABILITY_RELIABLE,
                allowed_destination: c_value,
            };
            // SAFETY: a live local with no owned fields.
            let resolved = unsafe { resolve_delete_options(&d) };
            assert_eq!(
                resolved.allowed_destination, expected,
                "z_delete_options_t.allowed_destination = {c_value} must resolve to {expected:?}",
            );
        }
    }

    /// R311y554 — the three ABIs' locality constants AGREE, pinned rather than
    /// assumed.
    ///
    /// This is the R311y545 defect class run in reverse. There, zenoh-c and
    /// zenoh-pico defined `z_congestion_control_t` INVERTED from each other and
    /// a value transcribed from the wrong sibling silently meant the opposite
    /// thing. Locality happens to agree on all three values across zenoh-c
    /// (`zenoh_commons.h:273-286`), zenoh-pico
    /// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h:66-68`) and wz
    /// (`Locality as u8`) — and "happens to agree" is exactly the kind of fact
    /// that deserves a test rather than a comment, because nothing else in the
    /// build would notice it changing.
    #[test]
    fn zenoh_c_locality_constants_agree_with_pico_and_with_wz() {
        assert_eq!(crate::publisher::ZC_LOCALITY_ANY, 0);
        assert_eq!(crate::publisher::ZC_LOCALITY_SESSION_LOCAL, 1);
        assert_eq!(crate::publisher::ZC_LOCALITY_REMOTE, 2);
        assert_eq!(Locality::Any as i32, crate::publisher::ZC_LOCALITY_ANY);
        assert_eq!(
            Locality::SessionLocal as i32,
            crate::publisher::ZC_LOCALITY_SESSION_LOCAL
        );
        assert_eq!(
            Locality::Remote as i32,
            crate::publisher::ZC_LOCALITY_REMOTE
        );
        // An out-of-range value takes upstream's default rather than panicking
        // or rejecting: the field is a plain `c_int` on this ABI.
        assert_eq!(locality_from_c(99), Locality::Any);
        assert_eq!(locality_from_c(-1), Locality::Any);
    }

    /// R2947 — `reliability` is FOLDED on put and delete, as upstream's
    /// `z_put` / `z_delete` fold it. The default arm is `RELIABLE`, so the
    /// probe is `BEST_EFFORT`: an unread field would leave the bundle at the
    /// default and red both assertions.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn put_and_delete_carry_the_callers_reliability() {
        use crate::publisher::Z_RELIABILITY_BEST_EFFORT;
        let mut o = put_options_struct(crate::publisher::ZC_LOCALITY_ANY);
        o.reliability = Z_RELIABILITY_BEST_EFFORT;
        // SAFETY: a live local whose owned fields are all null.
        let (resolved, _) = unsafe { resolve_put_options(&mut o) };
        assert_eq!(
            resolved.reliability,
            wz_session_core::reliability::Reliability::BestEffort
        );

        let d = z_delete_options_t {
            congestion_control: Z_CONGESTION_CONTROL_DROP,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            timestamp: std::ptr::null(),
            reliability: Z_RELIABILITY_BEST_EFFORT,
            allowed_destination: crate::publisher::ZC_LOCALITY_ANY,
        };
        // SAFETY: a live local with no owned fields.
        let resolved = unsafe { resolve_delete_options(&d) };
        assert_eq!(
            resolved.reliability,
            wz_session_core::reliability::Reliability::BestEffort
        );
    }
}
