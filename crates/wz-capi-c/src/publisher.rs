// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The publisher plane: a declared handle that publishes on a fixed keyexpr.
//!
//! ## The options structs are MIRRORED FIELD FOR FIELD, not sized by hand
//!
//! `z_publisher_options_t` and `z_publisher_put_options_t` are TRANSPARENT in
//! upstream's header (`zenoh_commons.h:644-673` / `902-923`): the C side stack-
//! allocates one, calls `*_options_default` on it, then assigns to its fields. So
//! a matching total size is not enough — every field must sit at upstream's
//! offset.
//!
//! They are therefore declared here with the SAME fields in the SAME order and
//! Rust computes the layout, which is exactly how upstream's header came to exist
//! (cbindgen emitted it FROM the Rust structs). Hand-computing a byte count would
//! be re-deriving what the compiler already knows, and it is the step that gets
//! silently wrong.
//!
//! Both are FEATURE-DEPENDENT — `Z_FEATURE_UNSTABLE_API` adds `reliability` to
//! one and `source_info` to the other — so each has two arms under the crate's
//! existing `zenoh-c-no-unstable-api` feature, the same split `z_owned_bytes_t`
//! already carries. The lane measures both against the installed header.
//!
//! ## What a publisher IS here
//!
//! wz's registry has no publisher entity: a publisher is a keyexpr plus publish
//! options, and [`z_publisher_put`] fans out through the same
//! `wz_capi_core::faces::SharedSession::publish_all` that
//! [`z_put`](crate::put::z_put) uses. That is deliberate rather than a shortcut —
//! one publish path means a declared publisher and a session put cannot diverge
//! on the wire, and the aliasing optimisation a real declaration would enable is
//! a named follow-up, not a correctness difference. The sibling `wz-capi-pico`
//! records the same choice.

use std::ffi::c_void;
#[cfg(wz_tokio_node)]
use std::sync::Arc;

use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_publisher_t, z_loaned_session_t, z_moved_bytes_t,
    z_moved_encoding_t, z_moved_publisher_t, z_owned_publisher_t, Handle,
};
use crate::bytes::take_payload;
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::{keyexpr_str, KeyexprState};
#[cfg(wz_tokio_node)]
use crate::result::Z_EUNAVAILABLE;
use crate::result::{publish_refusal, ZResult, Z_EGENERIC, Z_EINVAL, Z_ENULL, Z_OK};
use crate::session::session_handle;
#[cfg(wz_tokio_node)]
use crate::session::SessionHandle;
use crate::statement::PublishStatement;
// The cooperative engine is its own type and answers the port's calls by the traits; the tokio
// engine is reached as the trait's object, whose calls need no import.
#[cfg(feature = "os-host")]
use wz_capi_port::SessionApi;

/// zenoh-c's `z_congestion_control_t` — a plain C enum, so `c_int`-sized.
pub type z_congestion_control_t = std::ffi::c_int;
/// zenoh-c's `z_priority_t`.
pub type z_priority_t = std::ffi::c_int;
/// zenoh-c's `z_reliability_t`.
pub type z_reliability_t = std::ffi::c_int;
/// zenoh-c's `zc_locality_t` (`zenoh_commons.h:273-286`).
pub type zc_locality_t = std::ffi::c_int;

// R311y545 — THE TWO CONSTANTS BELOW WERE WRONG, AND THE ERROR HAS ONE CAUSE:
// zenoh-c's enums are NOT zenoh-pico's, and this crate was carrying the pico
// sibling's values. zenoh-pico has `Z_CONGESTION_CONTROL_BLOCK = 1` /
// `DROP = 0` (`api/constants.h`); zenoh-c INVERTS them. It was invisible while
// the fields were accepted-and-ignored — nothing read the value — and it
// becomes a wire divergence the moment they are honoured, which is what this
// round does.
//
// MEASURED, not read: a C probe compiled against the installed header and
// linked against the real `libzenohc.so` prints
// `publisher.congestion_control=1`, and the twice-and-diff leg
// `upstream_option_defaults_on_wz_capi_c_match_real_libzenohc` now runs that
// probe against BOTH libraries on every C1cc pass so a future edit cannot
// re-introduce either value.
/// `Z_CONGESTION_CONTROL_BLOCK` = 0 (`zenoh_commons.h:45-60`) — messages are
/// NOT dropped on congestion. Note the inversion against zenoh-pico.
pub const Z_CONGESTION_CONTROL_BLOCK: z_congestion_control_t = 0;
/// `Z_CONGESTION_CONTROL_DROP` = 1 — upstream's publisher default
/// (`CongestionControl::DEFAULT_PUSH`).
pub const Z_CONGESTION_CONTROL_DROP: z_congestion_control_t = 1;
/// `Z_CONGESTION_CONTROL_BLOCK_FIRST` = 2 — present only under
/// `Z_FEATURE_UNSTABLE_API`.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const Z_CONGESTION_CONTROL_BLOCK_FIRST: z_congestion_control_t = 2;
/// `Z_PRIORITY_REAL_TIME` = 1 — upstream's highest application priority.
pub const Z_PRIORITY_REAL_TIME: z_priority_t = 1;
/// `Z_PRIORITY_DATA` = 5 — upstream's default priority.
pub const Z_PRIORITY_DATA: z_priority_t = 5;
/// `Z_PRIORITY_BACKGROUND` = 7 — upstream's lowest.
pub const Z_PRIORITY_BACKGROUND: z_priority_t = 7;
/// `Z_RELIABILITY_BEST_EFFORT` = 0 (`commons.rs:300-305`).
pub const Z_RELIABILITY_BEST_EFFORT: z_reliability_t = 0;
/// `Z_RELIABILITY_RELIABLE` = 1 — upstream's default
/// (`z_reliability_default()` = `Reliability::default()`). This was 0, the
/// second half of the pico-values transcription described above.
pub const Z_RELIABILITY_RELIABLE: z_reliability_t = 1;
/// `ZC_LOCALITY_ANY` = 0.
pub const ZC_LOCALITY_ANY: zc_locality_t = 0;
/// `ZC_LOCALITY_SESSION_LOCAL` = 1.
pub const ZC_LOCALITY_SESSION_LOCAL: zc_locality_t = 1;
/// `ZC_LOCALITY_REMOTE` = 2.
pub const ZC_LOCALITY_REMOTE: zc_locality_t = 2;

// --- R311y568: the option struct + four constant getters --------------------

/// Options for `z_publisher_delete` (`zenoh_commons.h:890-895`) — 8 bytes, one
/// field.
///
/// R311y568 — NOT DECLARED until this round; [`z_publisher_delete`] took
/// `*mut c_void`, which is the same "no signature to write against" gap y565
/// closed for `z_query_reply_del_options_t` and y545 for `z_put_options_t`.
#[repr(C)]
pub struct z_publisher_delete_options_t {
    /// The timestamp of this message. BORROWED — a concrete struct the caller
    /// keeps, as on every other option struct that carries one.
    pub timestamp: *const crate::timestamp::z_timestamp_t,
}

/// Fill default publisher-delete options (zenoh-c
/// `z_publisher_delete_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_delete_options_default(
    this_: *mut z_publisher_delete_options_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = z_publisher_delete_options_t {
            timestamp: std::ptr::null(),
        }
    };
}

// The four constant getters. Each returns a value this file already names as a
// constant, so the getter is a one-line read rather than a second transcription
// — and each value was MEASURED against the real `libzenohc.so` by a C probe
// before being written here, because this file has been wrong about exactly
// this kind of number before (see the R311y545 note above).

/// zenoh's default congestion control for PUSH messages — a put (zenoh-c
/// `z_internal_congestion_control_default_push`).
///
/// `Z_CONGESTION_CONTROL_DROP` (1), measured. Note that this is the OPPOSITE of
/// the request / response default below: a data push may be dropped under
/// congestion, while a query must not be.
#[no_mangle]
pub extern "C" fn z_internal_congestion_control_default_push() -> z_congestion_control_t {
    Z_CONGESTION_CONTROL_DROP
}

/// zenoh's default congestion control for REQUEST messages — a get (zenoh-c
/// `z_internal_congestion_control_default_request`).
///
/// `Z_CONGESTION_CONTROL_BLOCK` (0), measured: the zenoh preset's request default
/// (`WireDialect::request_congestion`), which the get and querier option defaults write.
#[no_mangle]
pub extern "C" fn z_internal_congestion_control_default_request() -> z_congestion_control_t {
    congestion_to_c(wz_session_core::wire_dialect::WireDialect::Zenoh.request_congestion())
}

// R2239 — `z_internal_congestion_control_default_response` used to be here.
// zenoh-c 1.10.0 RETIRED it: the pinned header declares two of the family and
// the pinned `libzenohc.so` exports two (`nm -D`, push and request). A symbol
// wz defines and the reference does not is a surface that is not the ABI it
// claims to be, which is what `wz_exports_nothing_the_reference_does_not`
// measures — and nothing in this crate called it.

/// zenoh's default priority (zenoh-c `z_priority_default`).
///
/// `Z_PRIORITY_DATA` (5), measured.
#[no_mangle]
pub extern "C" fn z_priority_default() -> z_priority_t {
    Z_PRIORITY_DATA
}

/// zenoh's default RELIABILITY (zenoh-c `z_reliability_default`).
///
/// `Z_RELIABILITY_RELIABLE` (1). UNSTABLE-gated, as upstream gates both this and
/// the `reliability` option fields it supplies a default for.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub extern "C" fn z_reliability_default() -> z_reliability_t {
    Z_RELIABILITY_RELIABLE
}

/// zenoh's default destination locality (zenoh-c `zc_locality_default`).
///
/// `ZC_LOCALITY_ANY` (0), measured — both local and remote.
#[no_mangle]
pub extern "C" fn zc_locality_default() -> zc_locality_t {
    ZC_LOCALITY_ANY
}

/// The SAME default under upstream's newer spelling (zenoh-c
/// `z_locality_default`).
///
/// R2239 — zenoh-c 1.10.0 defines BOTH `z_locality_default` and
/// `zc_locality_default` (measured with `nm -D` on the pinned
/// `libzenohc.so`), so this is an addition rather than the rename its
/// `reply_keyexpr` neighbour needed. Delegates rather than repeating the
/// constant: two entry points to one answer, which is what upstream ships.
#[no_mangle]
pub extern "C" fn z_locality_default() -> zc_locality_t {
    zc_locality_default()
}

/// zenoh-c's `z_congestion_control_t` as wz's typed [`CongestionControl`].
///
/// R2946 (open-debt item 403) — `BLOCK_FIRST` maps to `BlockFirst`, as
/// upstream's `From<z_congestion_control_t>` does
/// (`zenoh-c/src/commons.rs` @ `z_congestion_control_t::BLOCK_FIRST => CongestionControl::BlockFirst,`).
/// This used to map it to `Block` on the premise that the QoS byte has a single
/// `nodrop` bit — true of zenoh-pico's byte, false of zenoh's, which encodes
/// `BlockFirst` in a bit of its own. The constant exists only in the
/// unstable-API arm, as upstream's enum variant does; in the other arm 2 is not
/// a value of the type. An out-of-range value takes upstream's default rather
/// than panicking, matching the permissive-decode spirit of
/// [`Priority::from_wire`].
pub(crate) fn congestion_from_c(c: z_congestion_control_t) -> CongestionControl {
    match c {
        Z_CONGESTION_CONTROL_BLOCK => CongestionControl::Block,
        Z_CONGESTION_CONTROL_DROP => CongestionControl::Drop,
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        Z_CONGESTION_CONTROL_BLOCK_FIRST => CongestionControl::BlockFirst,
        _ => CongestionControl::Drop,
    }
}

/// R2947 — zenoh-c's `z_reliability_t` as wz's typed reliability, as upstream's
/// `From<z_reliability_t>` gives it (`BEST_EFFORT = 0`, `RELIABLE = 1`). An
/// out-of-range value takes upstream's default (`z_reliability_default`,
/// `RELIABLE`) rather than panicking.
///
/// Upstream folds it on put, delete and publisher declare, and documents what
/// it is for: not retransmission, but "a marker on the wire" that "may be used
/// to select the best link available"
/// (`zenoh-c/src/commons.rs` @ `/// It is rather used as a marker on the wire and it may be used to select the best link available (e.g. TCP for reliable data and UDP for best effort data).`).
/// In wz that marker is the frame's reliable flag, which
/// `PublishOptions::reliability` already drives.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub(crate) fn reliability_from_c(r: z_reliability_t) -> wz_session_core::reliability::Reliability {
    match r {
        Z_RELIABILITY_BEST_EFFORT => wz_session_core::reliability::Reliability::BestEffort,
        _ => wz_session_core::reliability::Reliability::Reliable,
    }
}

/// R2946 — wz's typed [`CongestionControl`] as zenoh-c's value, the inverse of
/// [`congestion_from_c`] (upstream's `From<CongestionControl>`,
/// `zenoh-c/src/commons.rs` @ `CongestionControl::BlockFirst => z_congestion_control_t::BLOCK_FIRST,`).
///
/// Without the unstable API upstream has no `BLOCK_FIRST` to report, and the
/// zenoh it is built on decodes the block-first flag alone as `Drop`
/// (`commons/zenoh-protocol/src/network/mod.rs` @
/// `(false, true) => CongestionControl::Drop,`), so that arm reports `DROP`.
pub(crate) fn congestion_to_c(c: CongestionControl) -> z_congestion_control_t {
    match c {
        CongestionControl::Block => Z_CONGESTION_CONTROL_BLOCK,
        CongestionControl::Drop => Z_CONGESTION_CONTROL_DROP,
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        CongestionControl::BlockFirst => Z_CONGESTION_CONTROL_BLOCK_FIRST,
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        CongestionControl::BlockFirst => Z_CONGESTION_CONTROL_DROP,
    }
}

/// zenoh-c's `z_priority_t` as wz's typed [`Priority`].
///
/// zenoh-c's enum spans 1..=7; wire priority 0 (`Control`) is reserved for
/// zenoh's own control traffic and has no zenoh-c spelling, so it is accepted
/// on the wire and never produced from a C option. Anything outside 0..=7
/// cannot fit the 3-bit field and clamps to upstream's default.
pub(crate) fn priority_from_c(p: z_priority_t) -> Priority {
    match u8::try_from(p) {
        Ok(byte) if byte <= 7 => Priority::from_wire(byte),
        _ => Priority::DEFAULT,
    }
}

/// Options for `z_declare_publisher` (`zenoh_commons.h:644-673`).
///
/// `encoding` is a `z_moved_encoding_t*`, and R311y545 made it a TYPED pointer
/// because the field is now READ: the declare path resolves the label through
/// `take_moved_encoding` and every put
/// on this publisher carries it. The layout is unchanged — a pointer is a
/// pointer — but the type now says what the code does.
#[repr(C)]
pub struct z_publisher_options_t {
    /// Default encoding for messages published here.
    pub encoding: *mut z_moved_encoding_t,
    /// Congestion control to apply when routing.
    pub congestion_control: z_congestion_control_t,
    /// Priority of published messages.
    pub priority: z_priority_t,
    /// Bypass batching for lower latency.
    pub is_express: bool,
    /// Publisher reliability. Present only under `Z_FEATURE_UNSTABLE_API`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub reliability: z_reliability_t,
    /// Allowed destination for this publisher.
    pub allowed_destination: zc_locality_t,
}

/// Options for `z_publisher_put` (`zenoh_commons.h:902-923`).
#[repr(C)]
pub struct z_publisher_put_options_t {
    /// Encoding of the published data. Overrides the publisher's default when
    /// set, as upstream's `PutBuilder::encoding` does.
    pub encoding: *mut z_moved_encoding_t,
    /// Timestamp of the publication — a BORROWED `const z_timestamp_t*`,
    /// null for "unstamped".
    ///
    /// R2947 — READ, as upstream's `z_publisher_put` reads it
    /// (`zenoh-c/src/publisher.rs` @ `builder = builder.timestamp(Some(*timestamp.as_rust_type_ref()));`),
    /// through the same `crate::timestamp::timestamp_hint` seam the
    /// session-level put and both deletes use. It used to be UNREAD on the
    /// premise that `z_timestamp_t` was not declared here; the type has been
    /// declared since R311y557 and this field was the one reader left behind.
    pub timestamp: *const c_void,
    /// Source info. Present only under `Z_FEATURE_UNSTABLE_API`.
    ///
    /// R311y563 — READ and CONSUMED (a `z_moved_*` field transfers ownership on
    /// every path, including the error ones).
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub source_info: *const crate::source_info::z_source_info_t,
    /// Attachment to carry alongside the payload.
    pub attachment: *mut z_moved_bytes_t,
}

/// Behind a `z_owned_publisher_t` handle: the keyexpr this publisher publishes
/// on, and the session it fans out through.
///
/// The keyexpr is held as a [`KeyexprState`] rather than a bare `String` so that
/// [`z_publisher_keyexpr`] can hand back a borrowed view pointing straight at it
/// — the same trick [`SampleMarshal`](crate::sample::SampleMarshal) uses, with
/// the same `bind`-after-boxing discipline, because a cached view minted before
/// the value reaches its final address points into a dead frame.
pub(crate) struct PublisherState {
    /// The session's engine, the registry's, held counted so that the publisher's declarations
    /// are let go of on it after the session handle has been let go of.
    pub(crate) engine: crate::session::EngineHold,
    pub(crate) keyexpr: KeyexprState,
    /// The key declaration this publisher took for itself, when the key it was declared over
    /// was not one the caller declared: held for the publisher's life, released when it is
    /// dropped. What a put names its key by, with the caller's own declaration ahead of it
    /// ([`Self::wire_mapping`]).
    held_declaration: Option<wz_capi_port::KeyHold>,
    /// The question this publisher asks every face for the subscribers of its key, held for
    /// its life and let go when it is dropped; `None` for a publisher that writes to its own
    /// session alone and asks nobody.
    interest: Option<wz_capi_port::FilterId>,
    loaned_keyexpr: z_loaned_keyexpr_t,
    /// The background matching listener this publisher declared, if any.
    ///
    /// Behind a `Mutex` rather than reached through a `&mut`, because the C side
    /// declares a listener through a `const z_loaned_publisher_t*`: upstream's
    /// signature takes a shared borrow, so the mutation has to be interior. It
    /// also makes the attach thread-safe without any argument about which thread
    /// a C program declares from.
    matching: wz_host_sync::Mutex<Option<crate::matching::MatchingHold>>,
    /// R311y545 — the declare-time options, resolved ONCE into the wz publish
    /// bundle every put on this publisher starts from.
    ///
    /// Resolved at declare rather than per put because that is upstream's
    /// shape: `_declare_publisher_inner` folds the options into a
    /// `PublisherBuilder` and the built `Publisher` carries them, so a caller
    /// that mutates its options struct after declaring changes nothing — and
    /// the `encoding` field is `z_moved_encoding_t*`, i.e. CONSUMED at declare,
    /// so reading it again per put would be reading a moved value.
    base: PublishOptions<'static>,
    /// What a Put on this publisher is sent from when it is plain (no encoding, attachment,
    /// timestamp or source of its own, which `base` has none of), worked out once from `base`:
    /// a put that brings no options of its own is then sent without cloning `base` and reading
    /// it again ([`PublishOptions::plain_put_params`]). `None` when
    /// `base` is not plain, or the build has no Push codec; a session whose lane is closed is
    /// asked when the put is sent.
    plain: Option<wz_session_core::publish_options::PlainPutParams>,
    /// How a put that brings nothing of its own rides where it goes the plain way the publisher's
    /// filter keeps ([`plain_way`]); `None` where the engine lifted no filter for it.
    rides: Option<wz_capi_port::BareWrite>,
    /// What the session copies a large put into its provider by, kept from the declaration
    /// because a put on the publisher is made without the session handle; `None` for a session
    /// opened without a provider.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    promotion: Option<crate::shm::Promotion>,
}

impl Drop for PublisherState {
    fn drop(&mut self) {
        // Let go of the key this publisher declared for itself: the last holder retracts it
        // on every face, and nothing goes on the wire while another publisher on the same
        // key still holds it.
        if let Some(hold) = self.held_declaration.take() {
            hold.release(&*self.engine);
        }
        // The last publisher asking on its key (or aggregate) retracts the question on every
        // face with its `Interest(Final)`; one that still has company sends nothing.
        if let Some(id) = self.interest.take() {
            self.engine.undeclare_write_filter(id);
        }
    }
}

impl PublisherState {
    /// Where the publisher's puts go: its peers, its own session, or both.
    pub(crate) fn destination(&self) -> Locality {
        self.base.allowed_destination
    }

    /// The id a put on this publisher names its key by: the key the caller declared, or the
    /// one the publisher took for itself, or `None` for the literal.
    pub(crate) fn wire_mapping(&self) -> Option<wz_session_core::wire_id::ExprId> {
        self.keyexpr.mapping.or_else(|| {
            self.held_declaration
                .as_ref()
                .map(wz_capi_port::KeyHold::mapping_id)
        })
    }

    /// Put `payload` with nothing of its own from the facts worked out at declare time, with no
    /// clone of the options: through the filter that keeps the publisher's plain way, or by its
    /// declaration on an engine that lifts no filter. `None`, nothing sent, for a put that is not
    /// plain on this session: the general publish sends it.
    pub(crate) fn put_plain(
        &self,
        payload: &[u8],
    ) -> Option<Result<usize, wz_capi_port::FanoutError>> {
        use wz_capi_port::{FilteredPut, FilteredWrite};
        if let (Some(filter), Some(rides)) = (self.interest, self.rides) {
            return match self
                .engine
                .publish_filtered(filter, payload, FilteredWrite::Bare(rides))
            {
                FilteredPut::Sent(sent) => Some(sent),
                // A lifted filter holds nothing back: one that answers so went with its session.
                FilteredPut::Suppressed | FilteredPut::NotPlain => None,
            };
        }
        self.engine.put_plain_declared(
            &self.keyexpr.keyexpr,
            self.wire_mapping()?,
            payload,
            self.plain.as_ref()?,
        )
    }

    /// Record a background matching listener, retiring any previous one.
    ///
    /// Replacing rather than appending is upstream's shape: a second background
    /// declaration on one publisher supersedes the first, and the old
    /// `MatchingHold`'s `Drop` is what undeclares it. The old value is released
    /// OUTSIDE the mutex — a retraction can re-enter the session.
    pub(crate) fn attach_matching(&self, hold: crate::matching::MatchingHold) {
        let previous = self.matching.lock().replace(hold);
        drop(previous);
    }

    /// Point the cached view at this state's own field. MUST run only once the
    /// state sits at its FINAL address (i.e. after `Box::new`).
    fn bind(&mut self) {
        self.loaned_keyexpr =
            z_loaned_keyexpr_t::from_handle(&self.keyexpr as *const KeyexprState as *mut c_void);
    }
}

/// The publish options a C publisher uses when it passes NO options — the
/// values `z_publisher_options_default` writes, resolved.
///
/// R311y554 — `Locality::Any`, the value `z_publisher_options_default` writes.
/// It was `Locality::Remote` until the drive-task hand-off landed; see
/// [`crate::put::put_options`] for why that pin was a soundness workaround
/// rather than the fidelity choice its doc comment claimed, and what replaced
/// it. The one-local-delivery-per-session fan split lives in
/// `wz_capi_core::faces::SharedSession::publish_all`, so the per-face replica
/// count is no longer this function's problem.
pub(crate) fn publisher_put_options() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Any)
        .with_priority(priority_from_c(Z_PRIORITY_DATA))
        .with_congestion_control(congestion_from_c(Z_CONGESTION_CONTROL_DROP))
        .with_express(false)
}

/// Fold a `z_publisher_options_t` into the wz publish bundle.
///
/// The QoS sub-fields are set through the three TYPED setters rather than a
/// hand-assembled `QosLevel`, so the packed byte's layout stays in its one
/// place (`QosLevel::from_parts`) — the same reason `with_priority` exists on
/// the Rust API.
///
/// # Safety
/// `options` must be null or a valid publisher-options struct whose `encoding`
/// field is null or a valid moved encoding.
pub(crate) unsafe fn resolve_publisher_options(
    options: *mut z_publisher_options_t,
) -> PublishOptions<'static> {
    let base = publisher_put_options();
    if options.is_null() {
        return base;
    }
    // SAFETY: the caller's contract.
    let opts = unsafe { &mut *options };
    let resolved = base
        .with_priority(priority_from_c(opts.priority))
        .with_congestion_control(congestion_from_c(opts.congestion_control))
        .with_express(opts.is_express)
        // R311y554 — HONOURED. Declared ONCE and inherited by every
        // `z_publisher_put` on this handle, which is upstream's shape:
        // `z_publisher_put_options_t` carries no locality field of its own.
        .with_locality(crate::put::locality_from_c(opts.allowed_destination));
    // R2947 — reliability, declared once here like the QoS above and inherited
    // by every put on the handle, as upstream's `z_declare_publisher` folds it.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    let resolved = resolved.with_reliability(reliability_from_c(opts.reliability));
    // SAFETY: the caller's contract for the pointee.
    match unsafe { crate::encoding::take_moved_encoding(opts.encoding) } {
        Some(hint) => resolved.with_encoding(hint),
        None => resolved,
    }
}

/// The owned halves of a `z_publisher_put_options_t`, TAKEN.
///
/// A plain value rather than a `PublishOptions` fold because the take has to
/// happen unconditionally — upstream documents every owned options field as
/// "consumed upon function return", so an early `Z_ENULL` still has to
/// invalidate the caller's values — while the base it overrides is only
/// reachable once the publisher handle is known live.
#[derive(Default)]
struct PutOverrides {
    encoding: Option<wz_session_core::sample::EncodingHint>,
    attachment: Option<Vec<u8>>,
    /// R311y563 — the per-put source identity. Owned like the attachment, and
    /// for the same reason: upstream types it `z_moved_source_info_t*`.
    source_info: Option<wz_session_core::sample::SourceInfo>,
    /// R2947 — the per-put timestamp. READ rather than taken: upstream types
    /// it `const z_timestamp_t*`, a value the caller keeps.
    timestamp: Option<wz_session_core::sample::TimestampHint>,
}

impl PutOverrides {
    /// Whether the put brought nothing of its own: no encoding, attachment, source or
    /// timestamp over the publisher's declare-time options.
    fn is_empty(&self) -> bool {
        self.encoding.is_none()
            && self.attachment.is_none()
            && self.source_info.is_none()
            && self.timestamp.is_none()
    }

    /// Take the owned fields out of a `z_publisher_put_options_t`.
    ///
    /// # Safety
    /// `options` must be null or a valid publisher-put-options struct whose
    /// `encoding` / `attachment` fields are null or valid moved values.
    unsafe fn take(options: *mut z_publisher_put_options_t) -> Self {
        if options.is_null() {
            return Self::default();
        }
        // SAFETY: the caller's contract.
        let opts = unsafe { &mut *options };
        // Bound before the literal so the field init stays arm-independent —
        // upstream gates the FIELD, so on the no-unstable arm there is nothing
        // to take and `crate::source_info` is not compiled.
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        // SAFETY: as above. TAKEN, for the same reason the attachment is: a
        // `z_moved_*` field transfers ownership on return, so a second put
        // through the same options struct must not see it again.
        let taken_source_info =
            unsafe { crate::source_info::borrowed_source_info(opts.source_info) };
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        let taken_source_info: Option<wz_session_core::sample::SourceInfo> = None;
        Self {
            // SAFETY: as above. TAKEN — an encoding may be heap-owned since
            // R311y564 (`z_encoding_from_str`), so a read would leak the
            // caller's label and leave their owned value non-null.
            encoding: unsafe { crate::encoding::take_moved_encoding(opts.encoding) },
            // SAFETY: as above. TAKEN — `take_payload` reclaims the box and
            // gravestones the caller's slot, so a program that puts twice with
            // one options struct does not double-free.
            attachment: unsafe { take_payload(opts.attachment) },
            source_info: taken_source_info,
            // SAFETY: as above — BORROWED, null or a live `z_timestamp_t`.
            timestamp: unsafe { crate::timestamp::timestamp_hint(opts.timestamp) },
        }
    }

    /// Apply over a publisher's declare-time bundle.
    ///
    /// Per-put encoding OVERRIDES the publisher's default (upstream's
    /// `PutBuilder::encoding` wins over `PublisherBuilder::encoding`); an
    /// absent one leaves the publisher's in place. The attachment is per-put
    /// only — `z_publisher_options_t` carries no attachment field, and is borrowed from these
    /// overrides for as long as the publish runs.
    fn apply<'a>(&'a self, base: PublishOptions<'a>) -> PublishOptions<'a> {
        let with_encoding = match &self.encoding {
            Some(hint) => base.with_encoding_lent(hint),
            None => base,
        };
        let with_attachment = match self.attachment.as_deref() {
            Some(blob) => with_encoding.with_attachment(blob),
            None => with_encoding,
        };
        let with_source_info = match &self.source_info {
            Some(info) => with_attachment.with_source_info(info.clone()),
            None => with_attachment,
        };
        match &self.timestamp {
            Some(hint) => with_source_info.with_timestamp(hint.clone()),
            None => with_source_info,
        }
    }
}

/// What the handle slot of a publisher holds: a publisher of the registry of faces, or, in a
/// build with `router-node`, one declared on a node.
pub(crate) enum PublisherHandle {
    /// A publisher that fans out through the faces of the registry.
    Registry(PublisherState),
    /// A publisher that publishes as the session of a node.
    #[cfg(wz_tokio_node)]
    Node(NodePublisher),
}

impl PublisherHandle {
    /// What the publisher's matching is asked of: the engine of its session, the subscribers of
    /// its key, counted where it sends.
    pub(crate) fn match_subject(&self) -> crate::matching::MatchSubject<'_> {
        match self {
            Self::Registry(state) => crate::matching::MatchSubject {
                engine: state.engine.clone(),
                plane: wz_capi_port::FilterPlane::Subscribers,
                key: &state.keyexpr.keyexpr,
                locality: state.destination(),
                #[cfg(feature = "os-host")]
                filter: state.interest,
            },
            #[cfg(wz_tokio_node)]
            Self::Node(node) => crate::matching::MatchSubject {
                engine: node.node.as_engine(),
                plane: wz_capi_port::FilterPlane::Subscribers,
                key: node.key(),
                locality: node.destination(),
            },
        }
    }

    /// Hold a background matching listener with the publisher, retiring any previous one.
    pub(crate) fn attach_matching(&self, hold: crate::matching::MatchingHold) {
        match self {
            Self::Registry(state) => state.attach_matching(hold),
            #[cfg(wz_tokio_node)]
            Self::Node(node) => node.attach_matching(hold),
        }
    }
}

/// A publisher declared on a node: the key it publishes on and the options every put on it
/// starts from, and the data plane it publishes through, held counted so that the publisher
/// can be used and dropped after the session handle has been let go of.
///
/// A node names every key whole on the wire, so the publisher takes no declaration of its key.
#[cfg(wz_tokio_node)]
pub(crate) struct NodePublisher {
    node: Arc<wz_capi_core::drive::RouterState>,
    /// The identity of the session, which `z_publisher_id` answers.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    zid: [u8; 16],
    keyexpr: KeyexprState,
    loaned_keyexpr: z_loaned_keyexpr_t,
    base: PublishOptions<'static>,
    /// The id of the interest the publisher declared on the node's data plane, which tells the
    /// publisher's node the subscribers beyond its router: what its matching reads.
    interest: u64,
    /// The background matching listener this publisher declared, if any: retired with it.
    matching: wz_host_sync::Mutex<Option<crate::matching::MatchingHold>>,
    /// What the node's session copies a large put into its provider by, as on the registry.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    promotion: Option<crate::shm::Promotion>,
}

#[cfg(wz_tokio_node)]
impl NodePublisher {
    /// Point the cached view at this state's own field, once it sits at its final address.
    fn bind(&mut self) {
        self.loaned_keyexpr =
            z_loaned_keyexpr_t::from_handle(&self.keyexpr as *const KeyexprState as *mut c_void);
    }

    /// The key the publisher publishes on.
    pub(crate) fn key(&self) -> &str {
        &self.keyexpr.keyexpr
    }

    /// Where the publisher's puts go: its peers, its own session, or both.
    pub(crate) fn destination(&self) -> Locality {
        self.base.allowed_destination
    }

    /// Record a background matching listener, retiring any previous one.
    pub(crate) fn attach_matching(&self, hold: crate::matching::MatchingHold) {
        let previous = self.matching.lock().replace(hold);
        drop(previous);
    }
}

#[cfg(wz_tokio_node)]
impl Drop for NodePublisher {
    fn drop(&mut self) {
        self.node
            .forwarder()
            .undeclare_local_interest(self.interest, false);
    }
}

impl PublisherHandle {
    /// The cached view of the key the publisher publishes on.
    fn loaned_keyexpr(&self) -> *const z_loaned_keyexpr_t {
        match self {
            Self::Registry(state) => &state.loaned_keyexpr,
            #[cfg(wz_tokio_node)]
            Self::Node(node) => &node.loaned_keyexpr,
        }
    }

    /// Point the cached view at the state's own field, once the handle sits at its final address.
    fn bind(&mut self) {
        match self {
            Self::Registry(state) => state.bind(),
            #[cfg(wz_tokio_node)]
            Self::Node(node) => node.bind(),
        }
    }
}

/// Read the handle behind a loaned publisher.
///
/// # Safety
/// `this_` must be null, or a valid loaned publisher whose handle slot holds a
/// live `PublisherHandle` pointer.
pub(crate) unsafe fn publisher_handle<'a>(
    this_: *const z_loaned_publisher_t,
) -> Option<&'a PublisherHandle> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `Box<PublisherHandle>` this crate leaked.
    Some(unsafe { &*(handle as *const PublisherHandle) })
}

/// Fill in the default publisher options (zenoh-c `z_publisher_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_options_default(this_: *mut z_publisher_options_t) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = z_publisher_options_t {
            encoding: std::ptr::null_mut(),
            // DROP, and it is 1 here — see the constant's own note. Writing 0
            // spelled BLOCK to every C program that read the field back.
            congestion_control: Z_CONGESTION_CONTROL_DROP,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            reliability: Z_RELIABILITY_RELIABLE,
            allowed_destination: ZC_LOCALITY_ANY,
        }
    };
}

/// Fill in the default publisher-put options (zenoh-c
/// `z_publisher_put_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_put_options_default(this_: *mut z_publisher_put_options_t) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = z_publisher_put_options_t {
            encoding: std::ptr::null_mut(),
            timestamp: std::ptr::null(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: std::ptr::null_mut(),
            attachment: std::ptr::null_mut(),
        }
    };
}

/// Declare a publisher (zenoh-c `z_declare_publisher`).
///
/// R311y545 — `options` is READ. Encoding, congestion control, priority and
/// express are folded into the publish bundle every put on this publisher
/// starts from, which is what upstream's `_declare_publisher_inner` does with
/// the same four. R311y554 makes it FIVE: `allowed_destination` is honoured
/// too, declared once here and inherited by every `z_publisher_put`.
/// R2947 makes it SIX: `reliability` is folded too. This comment used to say
/// upstream does not put it on the wire, quoting half of upstream's note; the
/// other half says it IS "a marker on the wire" (see `reliability_from_c`).
///
/// # Safety
/// `session` must be a valid loaned session; `publisher` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `options` must be null
/// or a valid publisher-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_declare_publisher(
    session: *const z_loaned_session_t,
    publisher: *mut z_owned_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_publisher_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a publisher that states nothing beyond its options.
    unsafe {
        declare_publisher_stated(
            session,
            publisher,
            key_expr,
            options,
            Ok(PublishStatement::default()),
        )
    }
}

/// The body of [`z_declare_publisher`], for a publisher that may state more than the options do.
/// `statement` is what the declaration stated or the code its refusal answers; a refused
/// declaration leaves the publisher in its gravestone state and declares nothing. Every put and
/// delete on the publisher starts from what it stated.
///
/// # Safety
/// As [`z_declare_publisher`].
pub(crate) unsafe fn declare_publisher_stated(
    session: *const z_loaned_session_t,
    publisher: *mut z_owned_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_publisher_options_t,
    statement: Result<PublishStatement, ZResult>,
) -> ZResult {
    guarded(|| {
        if publisher.is_null() {
            return Z_ENULL;
        }
        // The gravestone contract, written before any fallible work.
        unsafe { *publisher = z_owned_publisher_t::null_value() };
        let statement = match statement {
            Ok(statement) => statement,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        let keyexpr = ke.to_owned();
        // The same outbound canonicity gate the session put applies, hoisted to
        // the DECLARATION so a program learns its keyexpr is unusable when it
        // declares rather than on every later put.
        if wz_session_core::keyexpr_canon::check_outbound_keyexpr_pico_safe(&keyexpr).is_err() {
            return Z_EINVAL;
        }
        // A node names every key whole on the wire: the publisher keeps the options its puts start
        // from, and the data plane it puts through.
        #[cfg(wz_tokio_node)]
        if let SessionHandle::Node(node) = held {
            // The QoS the configuration gives the key is the publisher's, over what the
            // declaration states, as upstream's declaration takes it.
            // SAFETY: the caller's contract for `options`.
            let base =
                held.publication_options(&keyexpr, unsafe { resolve_publisher_options(options) });
            // The node writes to its faces by its own tables and reads none of what a
            // statement asks of the links: it does not carry the call, and declares nothing.
            if statement != PublishStatement::default() {
                return Z_EUNAVAILABLE;
            }
            // The node holds the declarations of every face it serves, and its router tells
            // a peer below it a declaration only for an interest it holds: so a publisher
            // asks for the subscribers of its key, as the Rust API's node does.
            let interest = crate::matching::next_interest_id();
            node.forwarder()
                .declare_local_interest(interest, &keyexpr, false);
            let mut boxed = Box::new(PublisherHandle::Node(NodePublisher {
                node: Arc::clone(node),
                interest,
                matching: wz_host_sync::Mutex::new(None),
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                zid: held.zid(),
                // SAFETY: the caller's contract for `key_expr`.
                keyexpr: crate::keyexpr::KeyexprState::aliased(keyexpr, unsafe {
                    crate::keyexpr::keyexpr_mapping(key_expr)
                }),
                loaned_keyexpr: z_loaned_keyexpr_t::null_value(),
                base,
                #[cfg(all(
                    feature = "zenoh-c-shared-memory",
                    not(feature = "zenoh-c-no-unstable-api")
                ))]
                promotion: crate::shm::Promotion::of(held),
            }));
            boxed.bind();
            // SAFETY: the caller's contract; the slot was gravestoned above.
            unsafe {
                *publisher = z_owned_publisher_t::from_handle(Box::into_raw(boxed) as Handle)
            };
            return Z_OK;
        }
        // Every other publisher is declared through the session's engine, which it holds counted
        // so that the declarations it took can be let go of after the session handle has been.
        let engine = held.engine();
        // A closed session declares no publisher, whatever its destination, as zenoh's refuses
        // one (`zenoh/src/api/session.rs` @ `fn declare_publisher_inner`).
        if engine.is_closed() {
            return Z_EGENERIC;
        }
        // A publisher declared over a DECLARED keyexpr inherits its alias, so every put on
        // the handle rides it. One declared over a plain key declares the key itself, as
        // zenoh-pico does for every publisher: the peer then reads each put as an id, and
        // does not match the key's text against its tables once per message, which the
        // reader measured at about a third of what it spends on a literal put. The
        // declaration is held for the publisher's life and let go when it is dropped
        // (`PublisherState::drop`); a session that has no id left publishes the literal.
        // SAFETY: the caller's contract for `key_expr`, already read above by `keyexpr_str`.
        let declared = unsafe { crate::keyexpr::keyexpr_mapping(key_expr) };
        let own_declaration = if declared.is_none() {
            engine.acquire_keyexpr(&keyexpr).ok()
        } else {
            None
        };
        // What the declaration stated is part of the options every put on the handle starts from,
        // and a statement of links, a retry or all-or-none is what makes `plain_put_params`
        // answer `None`, so no put on this publisher takes the plain lane past it. The QoS the
        // configuration gives the key is the publisher's, over what the declaration states, as
        // upstream's declaration takes it.
        // SAFETY: the caller's contract for `options`.
        let base = statement.apply(
            held.publication_options(&keyexpr, unsafe { resolve_publisher_options(options) }),
        );
        let plain = base.plain_put_params();
        // A publisher asks every face for the subscribers of its key, once for the future and
        // for what stands now, and holds the question for its life, as upstream's declaration
        // asks (`zenoh/src/api/session.rs` @ `fn declare_publisher_inner`): a peer or router
        // tells a client the declarations it holds an Interest in, and without the question the
        // publisher's matching status never sees a subscriber, whether or not a matching
        // listener is declared. Under `aggregation/publishers` it asks as the aggregate that
        // includes the key, once for every publisher under it. One that writes to its own
        // session alone asks nobody (`let declared_pub = (destination != Locality::SessionLocal)`).
        // The filter's row names the key as the puts do, and holds that declaration as long as it
        // stands; its Interest names the key whole.
        let wire = match &own_declaration {
            Some(hold) => {
                wz_capi_port::WireKey::aliased_whole(hold.mapping_id()).at_row(hold.row())
            }
            None => crate::bytes::wire_key(declared),
        };
        let interest = if base.allowed_destination.allows_remote() {
            let asked = engine.declare_write_filter(
                wz_capi_port::FilterPlane::Subscribers,
                &keyexpr,
                &wire,
                Some(wz_session_core::declare_form::InterestAsk {
                    mapping_id: 0,
                    suffix: Some(keyexpr.as_str()),
                    aggregate: false,
                }),
                base.allowed_destination,
                None,
            );
            match asked {
                Ok(declared) => Some(declared.id),
                // The session has no entity id left to ask by, or is closed: the declaration is
                // refused, as a publisher that cannot ask could never be told it matches.
                Err(_) => {
                    if let Some(hold) = own_declaration {
                        hold.release(&*engine);
                    }
                    return Z_EGENERIC;
                }
            }
        } else {
            None
        };
        let rides = interest
            .zip(plain.as_ref())
            .and_then(|(filter, params)| plain_way(&engine, filter, params, wire.declared()));
        let mut boxed = Box::new(PublisherHandle::Registry(PublisherState {
            engine,
            // The mapping travels with the keyexpr rather than with the session, which is
            // upstream's shape. Only a declaration the CALLER made rides in it: the view
            // `z_publisher_keyexpr` hands out points at this field, and a program may
            // keep a copy of it past the publisher, where the publisher's own
            // declaration is already let go.
            keyexpr: crate::keyexpr::KeyexprState::aliased(keyexpr, declared),
            held_declaration: own_declaration,
            interest,
            loaned_keyexpr: z_loaned_keyexpr_t::null_value(),
            matching: wz_host_sync::Mutex::new(None),
            base,
            plain,
            rides,
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            promotion: crate::shm::Promotion::of(held),
        }));
        // Bind AFTER the box, never before: the cached view must point at the
        // state's final address.
        boxed.bind();
        unsafe { *publisher = z_owned_publisher_t::from_handle(Box::into_raw(boxed) as Handle) };
        Z_OK
    })
}

/// How the puts of a publisher whose options are plain (`params`) ride where they go the plain way
/// its write filter `filter` keeps, the filter lifted so that it holds none of them back, as no
/// put of upstream's publisher is (`zenoh/src/api/builders/publisher.rs` @
/// `self.publisher.session.resolve_put(`). `None` where the session's clock stamps each of its
/// publications, which no plain put is, and on an engine that lifts no filter.
fn plain_way(
    engine: &crate::session::EngineHold,
    filter: wz_capi_port::FilterId,
    params: &wz_session_core::publish_options::PlainPutParams,
    key: wz_session_core::session_tables::KeyexprRef,
) -> Option<wz_capi_port::BareWrite> {
    #[cfg(feature = "os-host")]
    if crate::session::stamps_publications(engine) {
        return None;
    }
    if !engine.lift_write_filter(filter) {
        return None;
    }
    engine.keep_write_filter_plain(filter, Some((*params, key)));
    Some(wz_capi_port::BareWrite::of_plain(params))
}

/// Publish on a declared publisher's keyexpr (zenoh-c `z_publisher_put`).
///
/// The payload is CONSUMED on every path, as upstream specifies ("the payload and
/// all owned options fields are consumed upon function return") — so an error
/// return still invalidates the caller's value rather than leaving them a
/// double-free.
///
/// # Safety
/// `this_` must be null or a valid loaned publisher; `payload` must be a valid
/// moved bytes; `options` must be null or a valid publisher-put-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_put(
    this_: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_publisher_put_options_t,
) -> ZResult {
    guarded(|| {
        // Taken FIRST and unconditionally — see the doc note. The options'
        // owned fields go the same way, and for the same reason, which is why
        // `apply_publisher_put_options` runs before the null check below.
        // SAFETY: the caller's contract.
        let payload = unsafe { crate::bytes::take_outbound(payload) };
        // SAFETY: the caller's contract for the options struct.
        let overrides = unsafe { PutOverrides::take(options) };
        // SAFETY: the caller's contract.
        let (Some(held), Some(payload)) = (unsafe { publisher_handle(this_) }, payload) else {
            return Z_ENULL;
        };
        // A build without `router-node` holds the registry alone, and the match has the one arm.
        #[cfg_attr(not(wz_tokio_node), allow(clippy::infallible_destructuring_match))]
        let state = match held {
            PublisherHandle::Registry(state) => state,
            // The put starts from the options the publisher was declared with, as the
            // publisher of the registry does.
            #[cfg(wz_tokio_node)]
            PublisherHandle::Node(node) => {
                let publish = overrides.apply(node.base.clone());
                let engine: &wz_capi_port::PortEngine = &*node.node;
                // A large plain payload the session copies into its provider, as a put made
                // on the session itself is.
                #[cfg(all(
                    feature = "zenoh-c-shared-memory",
                    not(feature = "zenoh-c-no-unstable-api")
                ))]
                if let Some(handle) = node.promotion.as_ref().and_then(|promotion| {
                    promotion.promote(
                        wz_open_plan::session_defaults::PromotedMessage::Put,
                        &payload,
                    )
                }) {
                    return match crate::put::publish_promoted(
                        engine,
                        &node.keyexpr.keyexpr,
                        None,
                        handle,
                        &publish,
                    ) {
                        Ok(_) => Z_OK,
                        Err(why) => publish_refusal(why),
                    };
                }
                // A node names every key whole on the wire, so the put states no declaration.
                return match crate::bytes::publish_outbound(
                    engine,
                    &node.keyexpr.keyexpr,
                    None,
                    payload,
                    &publish,
                ) {
                    Ok(_) => Z_OK,
                    Err(why) => publish_refusal(why),
                };
            }
        };
        // A large plain payload the session copies into its provider, as a put made on the
        // session itself is. Asked before the plain lane, which sends bytes.
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        if let Some(handle) = state.promotion.as_ref().and_then(|promotion| {
            promotion.promote(
                wz_open_plan::session_defaults::PromotedMessage::Put,
                &payload,
            )
        }) {
            let publish = overrides.apply(state.base.clone());
            return match crate::put::publish_promoted(
                state.engine.as_ref(),
                &state.keyexpr.keyexpr,
                state.wire_mapping(),
                handle,
                &publish,
            ) {
                Ok(_) => Z_OK,
                Err(why) => publish_refusal(why),
            };
        }
        // A put that brings nothing of its own, from a publisher whose options are plain, is sent
        // from the facts worked out at declare time. A put this node's own subscriber wants, or
        // one a face stamps, is answered `None` and takes the general publish below.
        let plain = match &payload {
            crate::bytes::Outbound::Bytes(bytes) if overrides.is_empty() => state.put_plain(bytes),
            _ => None,
        };
        if let Some(sent) = plain {
            return match sent {
                Ok(_) => Z_OK,
                Err(why) => publish_refusal(why),
            };
        }
        // The publisher's declare-time bundle is the base; the per-put options
        // taken above override it field by field.
        let publish = overrides.apply(state.base.clone());
        // A payload that is a chunk of shared memory goes out as its descriptor on
        // either key (R3059).
        let sent = crate::bytes::publish_outbound(
            state.engine.as_ref(),
            &state.keyexpr.keyexpr,
            state.wire_mapping(),
            payload,
            &publish,
        );
        match sent {
            Ok(_) => Z_OK,
            Err(why) => publish_refusal(why),
        }
    })
}

/// Publish a Del on a declared publisher's keyexpr (zenoh-c
/// `z_publisher_delete`).
///
/// # Safety
/// `this_` must be null or a valid loaned publisher; `options` must be null or a
/// valid publisher-delete options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_delete(
    this_: *const z_loaned_publisher_t,
    options: *mut z_publisher_delete_options_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(held) = (unsafe { publisher_handle(this_) }) else {
            return Z_ENULL;
        };
        let declared = match held {
            PublisherHandle::Registry(state) => &state.base,
            #[cfg(wz_tokio_node)]
            PublisherHandle::Node(node) => &node.base,
        };
        // R311y545 — the publisher's declare-time QoS applies to its Del as
        // well as its Put, which is upstream's shape (`z_publisher_delete`
        // resolves off the same `Publisher`). Only the kind differs; the
        // encoding is dropped because a Del body has no encoding slot
        // (`_z_msg_del_t`).
        let options = {
            let base = declared
                .clone()
                .with_kind(wz_session_core::sample::SampleKind::Del);
            // R311y568 — the per-call TIMESTAMP, which is the struct's only
            // field and is now HONOURED rather than accepted-and-ignored. It
            // reaches the same `with_timestamp` seam the session-level
            // `z_delete_options_t` uses, so a publisher Del and a session Del
            // stamp the wire identically.
            if options.is_null() {
                base
            } else {
                // SAFETY: the caller's contract — BORROWED, a concrete struct
                // the caller keeps, exactly as on the put side.
                match unsafe {
                    crate::timestamp::timestamp_hint((*options).timestamp as *const c_void)
                } {
                    Some(hint) => base.with_timestamp(hint),
                    None => base,
                }
            }
        };
        let sent = match held {
            PublisherHandle::Registry(state) => crate::bytes::delete_outbound(
                state.engine.as_ref(),
                &state.keyexpr.keyexpr,
                state.wire_mapping(),
                &options,
            ),
            // A node names every key whole on the wire, so the Del states no declaration.
            #[cfg(wz_tokio_node)]
            PublisherHandle::Node(node) => {
                crate::bytes::delete_outbound(&*node.node, &node.keyexpr.keyexpr, None, &options)
            }
        };
        match sent {
            Ok(_) => Z_OK,
            Err(why) => publish_refusal(why),
        }
    })
}

/// This publisher's GLOBAL ENTITY ID (zenoh-c `z_publisher_id`).
///
/// R311y566 — added because the `source_info` foreign adjudicator needs it:
/// `z_entity_global_id_t` is OPAQUE upstream with accessors and NO constructor,
/// so a C program cannot mint one. The only way to obtain one is to ask an
/// entity for its own, and `z_publisher_id` is the entry point a publisher-side
/// `z_source_info_new` is written against.
///
/// The zid half is the SESSION's, which is what upstream reports too — a
/// publisher is not a separate node. The eid half is wz's per-publisher id; a
/// gravestoned publisher answers the empty id rather than a stale one.
///
/// UNSTABLE-gated as upstream gates it (`#if defined(Z_FEATURE_UNSTABLE_API)`),
/// and it has to be: `z_entity_global_id_t` lives in [`crate::advanced`], which
/// is not compiled on the other arm. A helper's cfg must be the OR of every arm
/// that calls it, and this one's return TYPE fixes the arm for it.
///
/// # Safety
/// `publisher` must be null or a valid loaned publisher.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_publisher_id(
    publisher: *const z_loaned_publisher_t,
) -> crate::entity::z_entity_global_id_t {
    // R311y568 — through the shared constructor, which is where the zid/eid
    // convention is now stated once for all five entity-id accessors.
    guard_val(crate::entity::z_entity_global_id_t::empty(), || {
        // SAFETY: the caller's contract.
        match unsafe { publisher_handle(publisher) } {
            Some(PublisherHandle::Registry(state)) => {
                crate::entity::z_entity_global_id_t::for_entity_of(
                    state.engine.zid(),
                    publisher as *const c_void,
                )
            }
            #[cfg(wz_tokio_node)]
            Some(PublisherHandle::Node(node)) => {
                crate::entity::z_entity_global_id_t::for_entity_of(
                    node.zid,
                    publisher as *const c_void,
                )
            }
            None => crate::entity::z_entity_global_id_t::empty(),
        }
    })
}

/// This publisher's keyexpr (zenoh-c `z_publisher_keyexpr`).
///
/// # Safety
/// `this_` must be null or a valid loaned publisher. The returned view borrows
/// the publisher and is valid for as long as it is.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_keyexpr(
    this_: *const z_loaned_publisher_t,
) -> *const z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract.
        match unsafe { publisher_handle(this_) } {
            // The cached view, bound at declaration time — no second allocation
            // whose lifetime would then need managing.
            Some(held) => held.loaned_keyexpr(),
            None => std::ptr::null(),
        }
    })
}

/// Undeclare a publisher (zenoh-c `z_undeclare_publisher`).
///
/// # Safety
/// `this_` must be null or a valid moved publisher.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_publisher(this_: *mut z_moved_publisher_t) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_OK;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_)._this.handle };
        if !handle.is_null() {
            // SAFETY: a live `Box<PublisherHandle>` this crate leaked. Nothing goes
            // on the wire: wz declares no publisher entity, so there is no
            // UndeclPublisher to emit — see the module note.
            drop(unsafe { Box::from_raw(handle as *mut PublisherHandle) });
            unsafe { (*this_)._this = z_owned_publisher_t::null_value() };
        }
        Z_OK
    })
}

/// Drop a publisher (zenoh-c `z_publisher_drop`) — what `z_drop(z_move(pub))`
/// dispatches to.
///
/// # Safety
/// `this_` must be null or a valid moved publisher.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_drop(this_: *mut z_moved_publisher_t) {
    // SAFETY: the caller's contract, delegated — the slot is nulled there, so a
    // double drop is a no-op.
    let _ = unsafe { z_undeclare_publisher(this_) };
}

/// Borrow a publisher (zenoh-c `z_publisher_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_loan(
    this_: *const z_owned_publisher_t,
) -> *const z_loaned_publisher_t {
    this_ as *const z_loaned_publisher_t
}

/// Mutably borrow a publisher (zenoh-c `z_publisher_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_loan_mut(
    this_: *mut z_owned_publisher_t,
) -> *mut z_loaned_publisher_t {
    this_ as *mut z_loaned_publisher_t
}

/// `true` iff the owned publisher holds a live handle (zenoh-c
/// `z_internal_publisher_check`).
///
/// # Safety
/// `this_` must be null or a valid owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_internal_publisher_check(this_: *const z_owned_publisher_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned publisher (zenoh-c `z_internal_publisher_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_internal_publisher_null(this_: *mut z_owned_publisher_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_publisher_t::null_value() };
    }
}

#[cfg(test)]
mod locality_tests {
    use super::*;

    /// R311y554 — the publisher declares its locality ONCE and every
    /// `z_publisher_put` inherits it, which is upstream's shape:
    /// `z_publisher_put_options_t` carries no locality field of its own, so the
    /// declaration is the only place a program can express it.
    #[test]
    fn publisher_options_carry_the_callers_allowed_destination() {
        for (c_value, expected) in [
            (ZC_LOCALITY_ANY, Locality::Any),
            (ZC_LOCALITY_SESSION_LOCAL, Locality::SessionLocal),
            (ZC_LOCALITY_REMOTE, Locality::Remote),
        ] {
            let mut o = z_publisher_options_t {
                encoding: std::ptr::null_mut(),
                congestion_control: Z_CONGESTION_CONTROL_DROP,
                priority: Z_PRIORITY_DATA,
                is_express: false,
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                reliability: Z_RELIABILITY_RELIABLE,
                allowed_destination: c_value,
            };
            // SAFETY: a live local whose owned field is null.
            let resolved = unsafe { resolve_publisher_options(&mut o) };
            assert_eq!(
                resolved.allowed_destination, expected,
                "z_publisher_options_t.allowed_destination = {c_value} -> {expected:?}",
            );
        }
    }
}

/// R2947 — `z_publisher_put`'s per-put timestamp reaches the publish bundle.
#[cfg(test)]
mod put_timestamp_tests {
    use super::*;

    /// A caller-minted timestamp on `z_publisher_put_options_t` is read into
    /// the bundle (trailing zid zeros trimmed, as every timestamp reader here
    /// does); a null one leaves the bundle unstamped. Before R2947 the field was
    /// skipped, so the first assertion is the one a regression reds.
    #[test]
    fn a_publisher_put_timestamp_reaches_the_bundle() {
        let mut id = [0u8; crate::zid::Z_ID_SIZE];
        id[..3].copy_from_slice(&[0xA1, 0xB2, 0xC3]);
        let ts = crate::timestamp::z_timestamp_t {
            _time: 0x0123_4567_89AB_CDEF,
            _id: id,
        };
        let mut opts = std::mem::MaybeUninit::<z_publisher_put_options_t>::uninit();
        // SAFETY: a live, writable options slot.
        unsafe { z_publisher_put_options_default(opts.as_mut_ptr()) };
        // SAFETY: written by the default above.
        let mut opts = unsafe { opts.assume_init() };
        opts.timestamp = &ts as *const _ as *const c_void;
        // SAFETY: a live struct whose owned fields are null and whose timestamp
        // borrows `ts`, which outlives the call.
        let stamped_overrides = unsafe { PutOverrides::take(&mut opts) };
        let stamped = stamped_overrides.apply(publisher_put_options());
        let hint = stamped.timestamp.expect("the per-put timestamp is carried");
        assert_eq!(hint.time, 0x0123_4567_89AB_CDEF);
        assert_eq!(hint.zid, vec![0xA1, 0xB2, 0xC3]);

        opts.timestamp = std::ptr::null();
        // SAFETY: as above, with a null timestamp.
        let unstamped_overrides = unsafe { PutOverrides::take(&mut opts) };
        let unstamped = unstamped_overrides.apply(publisher_put_options());
        assert!(
            unstamped.timestamp.is_none(),
            "null is upstream's unstamped"
        );
    }
}

/// R2946 (open-debt item 403) — the congestion mapping in both directions,
/// per ABI arm.
#[cfg(test)]
mod congestion_tests {
    use super::*;

    /// Every value of the arm's enum maps to the variant upstream's `From`
    /// gives it, and back. The damage this catches is the one it replaced:
    /// `BLOCK_FIRST => Block` makes the round trip report `BLOCK`.
    #[test]
    fn every_c_congestion_value_round_trips_through_the_typed_enum() {
        #[allow(unused_mut)]
        let mut arm = vec![
            (Z_CONGESTION_CONTROL_BLOCK, CongestionControl::Block),
            (Z_CONGESTION_CONTROL_DROP, CongestionControl::Drop),
        ];
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        arm.push((
            Z_CONGESTION_CONTROL_BLOCK_FIRST,
            CongestionControl::BlockFirst,
        ));
        for (c, typed) in arm {
            assert_eq!(congestion_from_c(c), typed, "{c} -> {typed:?}");
            assert_eq!(congestion_to_c(typed), c, "{typed:?} -> {c}");
        }
    }

    /// A `BLOCK_FIRST` publisher option reaches the packed QoS byte as
    /// upstream's block-first flag (bit 5), `nodrop` clear.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_block_first_publisher_option_packs_the_block_first_flag() {
        let mut o = z_publisher_options_t {
            encoding: std::ptr::null_mut(),
            congestion_control: Z_CONGESTION_CONTROL_BLOCK_FIRST,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            reliability: Z_RELIABILITY_RELIABLE,
            allowed_destination: ZC_LOCALITY_ANY,
        };
        // SAFETY: a live local whose owned field is null.
        let resolved = unsafe { resolve_publisher_options(&mut o) };
        let qos = resolved.qos.expect("a publisher bundle carries its QoS");
        assert_eq!(qos.congestion(), CongestionControl::BlockFirst);
        assert_eq!(qos.raw & 0x28, 0x20, "block-first flag set, nodrop clear");
    }

    /// R2947 — the publisher's declared reliability reaches the bundle every
    /// put on it starts from. `BEST_EFFORT` is the probe because the default is
    /// `RELIABLE`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_publisher_carries_its_declared_reliability() {
        let mut o = z_publisher_options_t {
            encoding: std::ptr::null_mut(),
            congestion_control: Z_CONGESTION_CONTROL_DROP,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            reliability: Z_RELIABILITY_BEST_EFFORT,
            allowed_destination: ZC_LOCALITY_ANY,
        };
        // SAFETY: a live local whose owned field is null.
        let resolved = unsafe { resolve_publisher_options(&mut o) };
        assert_eq!(
            resolved.reliability,
            wz_session_core::reliability::Reliability::BestEffort
        );
        assert_eq!(
            reliability_from_c(Z_RELIABILITY_RELIABLE),
            wz_session_core::reliability::Reliability::Reliable
        );
        assert_eq!(
            reliability_from_c(7),
            wz_session_core::reliability::Reliability::Reliable
        );
    }

    /// Without the unstable API upstream cannot name `BLOCK_FIRST`, and the
    /// zenoh under it decodes the flag alone as `Drop`.
    #[cfg(feature = "zenoh-c-no-unstable-api")]
    #[test]
    fn a_block_first_sample_reads_as_drop_without_the_unstable_api() {
        assert_eq!(
            congestion_to_c(CongestionControl::BlockFirst),
            Z_CONGESTION_CONTROL_DROP
        );
    }
}

/// `qos/publication` on this ABI: the session a configuration opens holds the rules, a put or a
/// delete is published with what they give its key, and a publisher is declared with it. Each
/// case is one the Rust API preset is held to as well
/// (`wz_open_plan::session_defaults::PUBLICATION_QOS_CASES`), on the registry and on a node.
// The tests open a peer that listens, which a build does with `peer`.
#[cfg(all(test, feature = "peer"))]
mod publication_qos_tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::{z_moved_session_t, z_owned_session_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::session::quiet_peer::open_stating;
    use crate::session::{z_close, z_session_drop, z_session_loan, z_session_loan_mut};
    use wz_open_plan::session_defaults::{PublicationQosCase, PUBLICATION_QOS_CASES};

    /// A session of `mode` that listens on the loopback and scouts for nobody, configured with
    /// `rules` as its `qos/publication`.
    unsafe fn open(mode: &str, rules: &str) -> z_owned_session_t {
        open_stating(mode, &[("qos/publication", rules)])
    }

    /// `given` is `stated` with what `case` gives its key written over it, and nothing else.
    fn holds(case: &PublicationQosCase, stated: &PublishOptions, given: &PublishOptions, on: &str) {
        let label = format!("{on}: {} on {}", case.rules, case.key);
        let stated_qos = stated.qos.expect("a publication carries its QoS");
        let qos = given.qos.expect("a publication carries its QoS");
        let expected = &case.expected;
        assert_eq!(
            qos.priority(),
            expected.priority.unwrap_or(stated_qos.priority()),
            "{label}"
        );
        assert_eq!(
            qos.congestion(),
            expected
                .congestion_control
                .unwrap_or(stated_qos.congestion()),
            "{label}"
        );
        assert_eq!(
            qos.is_express(),
            expected.express.unwrap_or(stated_qos.is_express()),
            "{label}"
        );
        assert_eq!(
            given.reliability,
            expected.reliability.unwrap_or(stated.reliability),
            "{label}"
        );
        assert_eq!(
            given.allowed_destination,
            expected
                .allowed_destination
                .unwrap_or(stated.allowed_destination),
            "{label}"
        );
    }

    /// Every shared case, on a session of `mode`: the rules the open compiled, a put's options,
    /// and the options a publisher is declared with.
    fn every_case_on(mode: &str) {
        for case in PUBLICATION_QOS_CASES {
            // SAFETY: a session this test opens and closes, loaned for each call; every owned
            // out-parameter is a local.
            unsafe {
                let mut session = open(mode, case.rules);
                let loaned = z_session_loan(&session);
                let held = session_handle(loaned).expect("an open session");
                assert_eq!(
                    held.session_defaults()
                        .publication_qos
                        .defaults_for(case.key),
                    case.expected,
                    "{mode}: the rules the open compiled"
                );

                // A put, with the options a NULL `z_put_options_t` resolves to.
                let stated = publisher_put_options();
                let put = held.publication_options(case.key, stated.clone());
                holds(case, &stated, &put, &format!("{mode} put"));

                // A publisher declared with NULL options.
                let key = CString::new(case.key).unwrap();
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(
                    z_declare_publisher(
                        loaned,
                        &mut publisher,
                        z_view_keyexpr_loan(&view),
                        std::ptr::null_mut()
                    ),
                    Z_OK
                );
                let declared = match publisher_handle(z_publisher_loan(&publisher))
                    .expect("a declared publisher")
                {
                    PublisherHandle::Registry(state) => state.base.clone(),
                    #[cfg(wz_tokio_node)]
                    PublisherHandle::Node(node) => node.base.clone(),
                };
                holds(case, &stated, &declared, &format!("{mode} publisher"));
                assert_eq!(
                    z_undeclare_publisher(
                        (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );

                let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
                z_session_drop(
                    (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
            }
        }
    }

    #[test]
    fn the_registry_gives_each_publication_what_its_key_is_configured_with() {
        every_case_on("peer");
    }

    #[cfg(wz_tokio_node)]
    #[test]
    fn a_node_gives_each_publication_what_its_key_is_configured_with() {
        every_case_on("router");
    }
}

/// A publisher of the registry is declared through the session's engine, and what it took there
/// is let go of there.
// The tests open a peer that listens, which a build does with `peer`.
#[cfg(all(test, feature = "peer"))]
mod engine_tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::{z_owned_session_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::session::quiet_peer::{close, engine_of, open, open_as};
    use crate::session::{z_close, z_session_loan, z_session_loan_mut};
    use wz_capi_port::HoldRefused;
    // The cooperative engine answers a hold of a key by the trait; the tokio engine is reached as
    // the trait's object, whose calls need no import.
    #[cfg(feature = "os-host")]
    use wz_capi_port::KeyHolds;

    const KEY: &str = "wz/publisher/engine";

    /// Declare a publisher on [`KEY`] that sends to `destination`, answering the code.
    unsafe fn declare(
        session: &z_owned_session_t,
        publisher: &mut z_owned_publisher_t,
        destination: zc_locality_t,
    ) -> ZResult {
        let key = CString::new(KEY).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut options: z_publisher_options_t = std::mem::zeroed();
        z_publisher_options_default(&mut options);
        options.allowed_destination = destination;
        z_declare_publisher(
            z_session_loan(session),
            publisher,
            z_view_keyexpr_loan(&view),
            &mut options,
        )
    }

    /// The publisher holds the session's own engine, takes its key's declaration and its question
    /// there, and gives the declaration back there when it is undeclared: the row is gone after.
    #[test]
    fn a_publisher_lets_its_key_go_on_the_engine_it_took_it_of() {
        // SAFETY: a session and a publisher this test declares, loaned for each call.
        unsafe {
            let session = open();
            let held = session_handle(z_session_loan(&session)).expect("an open session");
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(declare(&session, &mut publisher, ZC_LOCALITY_ANY), Z_OK);
            let (engine, row) = match publisher_handle(z_publisher_loan(&publisher))
                .expect("a declared publisher")
            {
                PublisherHandle::Registry(state) => {
                    assert!(
                        std::ptr::eq::<crate::session::Engine>(&*state.engine, &*held.engine()),
                        "the publisher holds the session's engine"
                    );
                    assert!(state.interest.is_some(), "a publisher to peers asks them");
                    let hold = state
                        .held_declaration
                        .as_ref()
                        .expect("an undeclared key is declared by its publisher");
                    assert_eq!(state.wire_mapping(), Some(hold.mapping_id()));
                    (
                        state.engine.clone(),
                        hold.row().expect("a hold of an open session names its row"),
                    )
                }
                #[cfg(wz_tokio_node)]
                PublisherHandle::Node(_) => unreachable!("a peer's session is the registry"),
            };
            assert_eq!(
                engine.retain_keyexpr(row),
                Ok(()),
                "held while the publisher is"
            );
            engine.release_keyexpr(row);
            assert_eq!(
                z_undeclare_publisher(
                    (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
            assert_eq!(
                engine.retain_keyexpr(row),
                Err(HoldRefused::Gone),
                "the publisher's hold was the last, and it went with the publisher"
            );
            close(session);
        }
    }

    /// A closed session refuses a publisher to peers and one to itself alike, and the slot stays
    /// the gravestone.
    #[test]
    fn a_closed_session_declares_no_publisher() {
        for destination in [
            ZC_LOCALITY_ANY,
            ZC_LOCALITY_REMOTE,
            ZC_LOCALITY_SESSION_LOCAL,
        ] {
            // SAFETY: a session this test opens and closes, loaned for each call.
            unsafe {
                let mut session = open();
                assert_eq!(
                    z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                    Z_OK
                );
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(
                    declare(&session, &mut publisher, destination),
                    Z_EGENERIC,
                    "destination {destination}"
                );
                assert!(
                    !z_internal_publisher_check(&publisher),
                    "destination {destination}"
                );
                close(session);
            }
        }
    }

    /// A publisher's matching status counts the subscribers where it sends: a subscriber of its
    /// own session matches a publisher to both or to the session alone, and not one to the peers
    /// alone.
    #[test]
    fn a_publisher_is_matched_only_where_it_sends() {
        matched_only_where_it_sends("peer");
    }

    /// The same of a node's publisher.
    #[cfg(wz_tokio_node)]
    #[test]
    fn a_node_publisher_is_matched_only_where_it_sends() {
        matched_only_where_it_sends("router");
    }

    fn matched_only_where_it_sends(mode: &str) {
        use crate::matching::{z_matching_status_t, z_publisher_get_matching_status};
        use wz_capi_port::{EntityOrder, SubscriberSink, WireKey};
        use wz_session_core::link_restriction::LinkRestriction;
        use wz_session_core::sink::SampleRef;

        // SAFETY: a session, a subscription and publishers this test declares, loaned for each
        // call.
        unsafe {
            let session = open_as(mode);
            let engine = engine_of(&session);
            let row = engine
                .declare_entity_on_link_set(
                    KEY,
                    WireKey::literal(),
                    LinkRestriction::Any,
                    None,
                    EntityOrder::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("an open session with ids left declares")
                .id;
            for (destination, matched) in [
                (ZC_LOCALITY_ANY, true),
                (ZC_LOCALITY_SESSION_LOCAL, true),
                (ZC_LOCALITY_REMOTE, false),
            ] {
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(declare(&session, &mut publisher, destination), Z_OK);
                let mut status = z_matching_status_t { matching: !matched };
                assert_eq!(
                    z_publisher_get_matching_status(z_publisher_loan(&publisher), &mut status),
                    Z_OK
                );
                assert_eq!(
                    status.matching, matched,
                    "{mode}: destination {destination}"
                );
                assert_eq!(
                    z_undeclare_publisher(
                        (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );
            }
            engine.undeclare_entity(row);
            close(session);
        }
    }

    /// A publisher's matching listener counts the subscribers where the publisher sends, as its
    /// status does: the session's own subscriber turns the listener of a publisher to both or to
    /// the session alone true while it stands and false once it goes, and the listener of a
    /// publisher to the peers alone never hears a match.
    #[test]
    fn a_publishers_listener_hears_its_own_session_only_where_it_sends() {
        listener_hears_only_where_it_sends("peer");
    }

    /// The same of a node's publisher.
    #[cfg(wz_tokio_node)]
    #[test]
    fn a_node_publishers_listener_hears_its_own_session_only_where_it_sends() {
        listener_hears_only_where_it_sends("router");
    }

    fn listener_hears_only_where_it_sends(mode: &str) {
        use std::sync::Mutex;

        use crate::matching::{
            z_closure_matching_status, z_matching_status_t, z_moved_closure_matching_status_t,
            z_owned_closure_matching_status_t, z_publisher_declare_background_matching_listener,
        };
        use wz_capi_port::{EntityOrder, SubscriberSink, WireKey};
        use wz_session_core::link_restriction::LinkRestriction;
        use wz_session_core::sink::SampleRef;

        unsafe extern "C" fn record(status: *const z_matching_status_t, context: *mut c_void) {
            // SAFETY: the context is the test's log, which outlives the listener.
            let log = unsafe { &*(context as *const Mutex<Vec<bool>>) };
            // SAFETY: the status is valid for the call.
            log.lock()
                .expect("test mutex")
                .push(unsafe { (*status).matching });
        }

        // SAFETY: a session, publishers, their listeners and a subscription this test declares,
        // loaned for each call; each listener goes with its publisher, before its log does.
        unsafe {
            let session = open_as(mode);
            let engine = engine_of(&session);
            for (destination, heard) in [
                (ZC_LOCALITY_ANY, true),
                (ZC_LOCALITY_SESSION_LOCAL, true),
                (ZC_LOCALITY_REMOTE, false),
            ] {
                let log = Mutex::new(Vec::<bool>::new());
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(declare(&session, &mut publisher, destination), Z_OK);
                let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
                z_closure_matching_status(
                    &mut closure,
                    Some(record),
                    None,
                    (&log as *const Mutex<Vec<bool>>)
                        .cast_mut()
                        .cast::<c_void>(),
                );
                assert_eq!(
                    z_publisher_declare_background_matching_listener(
                        z_publisher_loan(&publisher),
                        (&mut closure as *mut z_owned_closure_matching_status_t)
                            .cast::<z_moved_closure_matching_status_t>(),
                    ),
                    Z_OK
                );
                let row = engine
                    .declare_entity_on_link_set(
                        KEY,
                        WireKey::literal(),
                        LinkRestriction::Any,
                        None,
                        EntityOrder::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                        ),
                    )
                    .expect("an open session with ids left declares")
                    .id;
                let told = |matching: bool| {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                    while std::time::Instant::now() < deadline {
                        if log.lock().expect("test mutex").last() == Some(&matching) {
                            return true;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    false
                };
                assert_eq!(
                    told(true),
                    heard,
                    "destination {destination}: the subscriber came"
                );
                engine.undeclare_entity(row);
                if heard {
                    assert!(
                        told(false),
                        "destination {destination}: the subscriber went"
                    );
                }
                assert_eq!(
                    log.lock().expect("test mutex").contains(&true),
                    heard,
                    "destination {destination}"
                );
                assert_eq!(
                    z_undeclare_publisher(
                        (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );
            }
            close(session);
        }
    }
}
