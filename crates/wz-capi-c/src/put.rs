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

use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sample::SampleKind;

use crate::abi::{z_loaned_keyexpr_t, z_loaned_session_t, z_moved_bytes_t, z_moved_encoding_t};
use crate::bytes::{delete_outbound, publish_outbound, take_outbound, take_payload};
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::publisher::{
    congestion_of, priority_of, z_congestion_control_t, z_priority_t, zc_locality_t,
    ZC_LOCALITY_ANY, Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DATA,
};
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
use crate::publisher::{z_reliability_t, Z_RELIABILITY_RELIABLE};
use crate::result::{publish_refusal, ZResult, Z_EINVAL, Z_ENULL, Z_OK};
use crate::session::session_handle;
use crate::statement::stated_on;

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
/// The field is a plain `c_int` on this ABI, so a caller can hand over anything; a value the enum
/// does not name is refused, `Z_EINVAL`, where the call is made.
pub(crate) const fn locality_of(value: zc_locality_t) -> Result<Locality, ZResult> {
    match value {
        ZC_LOCALITY_ANY => Ok(Locality::Any),
        crate::publisher::ZC_LOCALITY_SESSION_LOCAL => Ok(Locality::SessionLocal),
        crate::publisher::ZC_LOCALITY_REMOTE => Ok(Locality::Remote),
        _ => Err(Z_EINVAL),
    }
}

/// The levels and the destination an options struct states over `base`, each enum field read
/// once into the value it names, or `Z_EINVAL` for one the enum does not name: the one body a
/// put's, a delete's and a publisher's options are read through.
pub(crate) fn stated_qos(
    base: PublishOptions<'static>,
    priority: z_priority_t,
    congestion_control: z_congestion_control_t,
    is_express: bool,
    allowed_destination: zc_locality_t,
) -> Result<PublishOptions<'static>, ZResult> {
    Ok(base
        .with_priority(priority_of(priority)?)
        .with_congestion_control(congestion_of(congestion_control)?)
        .with_express(is_express)
        .with_locality(locality_of(allowed_destination)?))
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
/// zenoh-c's does.
fn put_options() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Any)
        .with_priority(crate::publisher::DEFAULT_PRIORITY)
        .with_congestion_control(crate::publisher::DEFAULT_CONGESTION)
        .with_express(false)
}

/// The Del-kind counterpart, with the same locality default and for the same
/// reason.
fn delete_options() -> PublishOptions<'static> {
    put_options().with_kind(SampleKind::Del)
}

/// Fold a `z_put_options_t` into the wz publish bundle, or `Z_EINVAL` for a value of an enum
/// field the enum does not name, and the attachment it moved in, which the caller keeps while the
/// publish borrows it ([`attached`]). Every owned field is taken whatever the levels read, so a
/// refused put consumes them as a sent one does.
///
/// # Safety
/// `options` must be null or a valid put-options struct whose `encoding` /
/// `attachment` fields are null or valid moved values.
unsafe fn resolve_put_options(
    options: *mut z_put_options_t,
) -> (Result<PublishOptions<'static>, ZResult>, Option<Vec<u8>>) {
    let base = put_options();
    if options.is_null() {
        return (Ok(base), None);
    }
    // SAFETY: the caller's contract.
    let opts = unsafe { &mut *options };
    let qos = stated_qos(
        base,
        opts.priority,
        opts.congestion_control,
        opts.is_express,
        opts.allowed_destination,
    );
    // Reliability, as upstream's `z_put` folds it (unstable arm only, where the field exists).
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    let qos = qos.and_then(|qos| {
        crate::publisher::reliability_of(opts.reliability)
            .map(|reliability| qos.with_reliability(reliability))
    });
    // SAFETY: as above. TAKEN — an encoding may be heap-owned since R311y564
    // (`z_encoding_from_str`), so a read would leak the caller's label and leave
    // their owned value non-null.
    let encoding = unsafe { crate::encoding::take_stated_encoding(&mut opts.encoding) };
    let with_encoding = qos.map(|qos| match encoding {
        Some(hint) => qos.with_encoding(hint),
        None => qos,
    });
    // R311y557 — the TIMESTAMP, which was carried for layout only until the
    // `z_timestamp_t` family existed to point at. NULL is upstream's "unstamped"
    // and is what `z_put_options_default` writes, so the common path is
    // unchanged; a caller that minted one with `z_timestamp_new` now has it on
    // the wire (the `MsgPut` T-flag) and in this session's own loopback sample.
    // SAFETY: the caller's contract for the pointer.
    let timestamp = unsafe { crate::timestamp::timestamp_hint(opts.timestamp) };
    let with_timestamp = with_encoding.map(|qos| match timestamp {
        Some(hint) => qos.with_timestamp(hint),
        None => qos,
    });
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
    let with_source_info = with_timestamp.map(|qos| match taken_source_info {
        Some(info) => qos.with_source_info(info),
        None => qos,
    });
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

/// Fold a `z_delete_options_t` into the wz publish bundle, or `Z_EINVAL` for a value of an
/// enum field the enum does not name.
///
/// # Safety
/// `options` must be null or a valid delete-options struct.
unsafe fn resolve_delete_options(
    options: *const z_delete_options_t,
) -> Result<PublishOptions<'static>, ZResult> {
    let base = delete_options();
    if options.is_null() {
        return Ok(base);
    }
    // SAFETY: the caller's contract.
    let opts = unsafe { &*options };
    let qos = stated_qos(
        base,
        opts.priority,
        opts.congestion_control,
        opts.is_express,
        opts.allowed_destination,
    )?;
    // Reliability, as on the put side.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    let qos = qos.with_reliability(crate::publisher::reliability_of(opts.reliability)?);
    // R311y557 — and the timestamp, as on the put side. A Del body carries the
    // same T-flag a Put does, which is what lets a storage backend order a
    // deletion against the value it deletes.
    // SAFETY: the caller's contract for the pointer.
    Ok(
        match unsafe { crate::timestamp::timestamp_hint(opts.timestamp) } {
            Some(hint) => qos.with_timestamp(hint),
            None => qos,
        },
    )
}

/// Fill in the default put options (zenoh-c `z_put_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_put_options_default(this_: *mut z_put_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), PUT_DEFAULTS) };
}

/// The defaults [`z_put_options_default`] writes: a push's levels over null pointers and no
/// express.
const PUT_DEFAULTS: Defaults = defaults!(
    z_put_options_t,
    &[
        preset!(
            z_put_options_t,
            congestion_control: z_congestion_control_t = Z_CONGESTION_CONTROL_DROP
        ),
        preset!(z_put_options_t, priority: z_priority_t = Z_PRIORITY_DATA),
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        preset!(z_put_options_t, reliability: z_reliability_t = Z_RELIABILITY_RELIABLE),
        preset!(z_put_options_t, allowed_destination: zc_locality_t = ZC_LOCALITY_ANY),
    ]
);

/// Fill in the default delete options (zenoh-c `z_delete_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_delete_options_default(this_: *mut z_delete_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), DELETE_DEFAULTS) };
}

/// The defaults [`z_delete_options_default`] writes: a push's levels over a null timestamp and
/// no express.
const DELETE_DEFAULTS: Defaults = defaults!(
    z_delete_options_t,
    &[
        preset!(
            z_delete_options_t,
            congestion_control: z_congestion_control_t = Z_CONGESTION_CONTROL_DROP
        ),
        preset!(z_delete_options_t, priority: z_priority_t = Z_PRIORITY_DATA),
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        preset!(z_delete_options_t, reliability: z_reliability_t = Z_RELIABILITY_RELIABLE),
        preset!(z_delete_options_t, allowed_destination: zc_locality_t = ZC_LOCALITY_ANY),
    ]
);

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
            Ok(PublishOptions::default()),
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
    statement: Result<PublishOptions<'static>, ZResult>,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    match unsafe { put_published(session, key_expr, payload, options, statement) } {
        Ok(Ok(_)) => Z_OK,
        // The only fan-out failure is a message too large to send (a payload
        // past the session's cap, or a key the bounded codec cannot carry): a
        // condition of the value, not of the network, and it has a code of its
        // own. Nothing left and no sequence number was used.
        Ok(Err(why)) => publish_refusal(why),
        Err(refused) => refused,
    }
}

/// The body of [`put_stated`], answering what the session's fan-out made of the put, or the code
/// the put was refused with before the session was asked: a caller that tells a congestion drop
/// from a put sent reads it here, where the door answers both alike.
///
/// # Safety
/// As [`z_put`].
pub(crate) unsafe fn put_published(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_put_options_t,
    statement: Result<PublishOptions<'_>, ZResult>,
) -> Result<Result<usize, wz_capi_port::FanoutError>, ZResult> {
    guard_val(Err(Z_EINVAL), || {
        // The payload is taken FIRST and unconditionally: zenoh-c specifies it as
        // consumed on return, so leaving it alive on an error path would hand the
        // caller a value upstream would have invalidated — a divergence that only
        // shows up as a double free in their code, not ours.
        // SAFETY: the caller's contract.
        let payload = unsafe { take_outbound(payload) };
        // SAFETY: the caller's contract for the options struct.
        let (publish, attachment) = unsafe { resolve_put_options(options) };
        let publish = attached(publish?, attachment.as_deref());
        let statement = statement?;
        let (Some(held), Some(keyexpr), Some(payload)) = (
            // SAFETY: the caller's contract for both handles.
            unsafe { session_handle(session) },
            unsafe { keyexpr_str(key_expr) },
            payload,
        ) else {
            return Err(Z_ENULL);
        };
        // A closed session sends nothing: zenoh's put finds no primitives to send through
        // (`zenoh/src/api/session.rs` @ `.ok_or(SessionClosedError)?;`), which zenoh-c's put
        // names (`zenoh-c/src/put.rs` @
        // `Err(e) if e.downcast_ref::<SessionClosedError>().is_some() => result::Z_ESESSION_CLOSED,`).
        match held.engine_ref().shut() {
            None => {}
            Some(wz_capi_coop::Shut::Closed) => return Err(crate::result::Z_ESESSION_CLOSED),
            // Inside a call of the session's own transport it is not closed, and sends nothing.
            Some(wz_capi_coop::Shut::InCall) => return Err(crate::result::Z_EGENERIC),
        }
        // The QoS the configuration gives the key, over what the call states, and what the call
        // states beside it. An engine that does not carry a statement (a node, which writes to its
        // faces by its own tables) refuses the publish by name before anything is sent.
        let publish = stated_on(held.publication_options(keyexpr, publish), &statement);
        // R311y564 — a keyexpr that carries a DECLARATION publishes aliased, the
        // bandwidth saving `z_declare_keyexpr` exists to enable. Undeclared
        // views take the literal path, which is every keyexpr this crate could
        // build before the owned family shipped. A payload that is a chunk of
        // shared memory goes out as its descriptor on either (R3059).
        // SAFETY: the caller's contract for the handle.
        let wire = unsafe { crate::keyexpr::keyexpr_wire(key_expr, held.engine_ref()) };
        // A large plain payload the session copies into its provider, so that a peer that
        // negotiated shared memory is sent its descriptor.
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        if let Some(handle) = crate::shm::promoted_put(held, &payload) {
            return Ok(publish_promoted(
                held.engine_ref(),
                keyexpr,
                &wire,
                handle,
                &publish,
            ));
        }
        Ok(publish_outbound(
            held.engine_ref(),
            keyexpr,
            &wire,
            payload,
            &publish,
        ))
    })
}

/// Publish a put whose payload the session copied into its provider, as the port publishes a
/// buffer of shared memory: its descriptor to a face that negotiated shared memory, and its bytes
/// to any other and to the session's own subscribers, named as `wire` says.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) fn publish_promoted(
    engine: &crate::session::Engine,
    keyexpr: &str,
    wire: &wz_capi_port::WireKey,
    handle: wz_session_core::extshm::ShmSendHandle,
    options: &PublishOptions,
) -> Result<usize, wz_capi_port::FanoutError> {
    // The session is stamped here, as `crate::bytes::publish_outbound` stamps a put of bytes.
    #[cfg(feature = "os-host")]
    let options = &*crate::session::own_publication(engine, options);
    wz_capi_port::SessionApi::publish_shm_on_wire_all(engine, keyexpr, wire, handle, options)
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
    unsafe { delete_stated(session, key_expr, options, Ok(PublishOptions::default())) }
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
    statement: Result<PublishOptions<'static>, ZResult>,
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
        // A closed session sends nothing, as zenoh's delete finds no primitives to send through
        // (`zenoh/src/api/session.rs` @ `.ok_or(SessionClosedError)?;`), which zenoh-c's delete
        // answers `Z_EGENERIC` as every refusal of it (`zenoh-c/src/put.rs` @ `match del.wait() {`).
        if held.engine_ref().is_closed() {
            return crate::result::Z_EGENERIC;
        }
        // SAFETY: the caller's contract for the options struct.
        let publish = match unsafe { resolve_delete_options(options) } {
            Ok(publish) => publish,
            Err(refusal) => return refusal,
        };
        // The QoS the configuration gives the key, over what the call states, as on a put, and
        // what the call states beside it, which an engine that does not carry it refuses.
        let publish = stated_on(held.publication_options(keyexpr, publish), &statement);
        // The DEL half of the same aliasing choice — see `z_put`.
        // SAFETY: the caller's contract for the handle.
        let wire = unsafe { crate::keyexpr::keyexpr_wire(key_expr, held.engine_ref()) };
        match delete_outbound(held.engine_ref(), keyexpr, &wire, &publish) {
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
    /// What changed then was the drain, not the argument: the C thread staged
    /// and returned and the drive task drained. R3069 withdrew the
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
            let resolved = unsafe { resolve_put_options(&mut o) }
                .0
                .expect("values the enums name");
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
            let resolved = unsafe { resolve_delete_options(&d) }.expect("values the enums name");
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
    }

    /// A value an enum field of a put's or a delete's options does not name is refused,
    /// `Z_EINVAL`, field by field; the CONTROL is each enum's own values, which are read. Turned
    /// red by a field read through a conversion that takes every value.
    #[test]
    fn a_writes_options_outside_their_enums_are_refused() {
        assert_eq!(locality_of(99), Err(Z_EINVAL));
        assert_eq!(locality_of(-1), Err(Z_EINVAL));
        assert_eq!(
            locality_of(crate::publisher::ZC_LOCALITY_REMOTE),
            Ok(Locality::Remote)
        );
        type Change = fn(&mut z_put_options_t);
        let changes: [(&str, Change); 6] = [
            ("priority 0", |o| o.priority = 0),
            ("priority 8", |o| o.priority = 8),
            ("congestion control", |o| o.congestion_control = 7),
            ("congestion control", |o| o.congestion_control = -1),
            ("destination", |o| o.allowed_destination = 3),
            ("destination", |o| o.allowed_destination = -1),
        ];
        for (field, change) in changes {
            let mut o = put_options_struct(crate::publisher::ZC_LOCALITY_ANY);
            change(&mut o);
            // SAFETY: a live local whose owned fields are all null.
            let (resolved, attachment) = unsafe { resolve_put_options(&mut o) };
            assert_eq!(resolved.err(), Some(Z_EINVAL), "z_put: {field}");
            assert!(attachment.is_none());
            let d = z_delete_options_t {
                congestion_control: o.congestion_control,
                priority: o.priority,
                is_express: false,
                timestamp: std::ptr::null(),
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                reliability: Z_RELIABILITY_RELIABLE,
                allowed_destination: o.allowed_destination,
            };
            // SAFETY: a live local with no owned fields.
            let refused = unsafe { resolve_delete_options(&d) };
            assert_eq!(refused.err(), Some(Z_EINVAL), "z_delete: {field}");
        }
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        {
            let mut o = put_options_struct(crate::publisher::ZC_LOCALITY_ANY);
            o.reliability = 2;
            // SAFETY: a live local whose owned fields are all null.
            let (resolved, _) = unsafe { resolve_put_options(&mut o) };
            assert_eq!(resolved.err(), Some(Z_EINVAL), "z_put: reliability");
        }
        let mut control = put_options_struct(crate::publisher::ZC_LOCALITY_ANY);
        // SAFETY: a live local whose owned fields are all null.
        let (resolved, _) = unsafe { resolve_put_options(&mut control) };
        assert!(resolved.is_ok(), "CONTROL: values the enums name");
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
        let resolved = unsafe { resolve_put_options(&mut o) }
            .0
            .expect("values the enums name");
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
        let resolved = unsafe { resolve_delete_options(&d) }.expect("values the enums name");
        assert_eq!(
            resolved.reliability,
            wz_session_core::reliability::Reliability::BestEffort
        );
    }
}
