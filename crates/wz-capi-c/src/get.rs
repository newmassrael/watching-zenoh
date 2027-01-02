// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The GET plane: `z_get`, the reply closure it consumes, and the borrowed
//! reply a callback reads.
//!
//! ## The C `drop(context)` IS the completion signal
//!
//! zenoh-c reports "this get is over" by running the reply closure's
//! `drop(context)`, not by a distinct final callback. So the closure is adopted
//! FIRST and the source nulled, and every early error return below completes the
//! get exactly as upstream does — including the zero-face case, where the
//! caller's own clone is the last one and the drop runs on the C thread before
//! `z_get` returns.
//!
//! ## The fan holds a guard for the whole loop
//!
//! One C get is issued on every connected face. The C thread keeps its own
//! `Arc` clone across the loop, because a face that answers and finalises before
//! the NEXT face's query is issued would otherwise take the refcount to zero and
//! complete the get while it was still being issued.
//!
//! ## Replies are admitted by the get's own row
//!
//! A foreign peer is free to answer under a key the query does not cover, and
//! upstream drops such a reply BEFORE building it — the callback never sees it.
//! The engine's row of the get judges each reply by the acceptance it reads off
//! the query's selector (`ReplyAcceptance::for_query`, `_anyke` among it), the
//! registry's and a node's alike, so the door judges none again.

use std::ffi::{c_char, c_int, c_void, CStr};

use wz_session_core::bounded::heap_box;
use wz_session_core::query_options::{QueryOptions, QueryOptionsOf};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sample::SampleKind;

use crate::abi::{
    z_closure_drop_callback_t, z_closure_reply_callback_t, z_loaned_bytes_t, z_loaned_encoding_t,
    z_loaned_keyexpr_t, z_loaned_reply_err_t, z_loaned_reply_t, z_loaned_sample_t,
    z_loaned_session_t, z_moved_bytes_t, z_moved_closure_reply_t, z_moved_reply_err_t,
    z_moved_reply_t, z_owned_closure_reply_t, z_owned_reply_err_t, z_owned_reply_t, Handle,
    Z_SAMPLE_KIND_PUT,
};
use crate::bytes::{lent_run, BytesState, Payload};
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::result::{ZResult, Z_EINVAL, Z_ENULL, Z_EUNAVAILABLE, Z_OK};
use crate::sample::{sample_kind_of, SampleMarshal};
use crate::session::session_handle;
use crate::statement::QueryStatement;

use wz_capi_port::cancellation::CancellationToken;
use wz_capi_port::cancellation::TokenRef;
use wz_capi_port::lodge::Strong;
use wz_capi_port::SessionApi;
use wz_capi_port::{CCall, Refusal, ReplyCallback};

/// The Rust-side wrapper a get's per-face reply callbacks share.
pub(crate) type CReplyClosure = FfiClosure<z_closure_reply_callback_t>;

/// The function of a C reply closure ([`z_closure_reply_callback_t`]).
type ReplyFn = unsafe extern "C" fn(*mut z_loaned_reply_t, *mut c_void);

// A get's `call` runs on the drive task for what a peer answers and inside the `z_get` for what
// the session's own queryable answers, as zenoh-c runs it; the closure's contract covers both
// (`crate::ffi::CClosure`).

/// `Z_QUERY_TARGET_BEST_MATCHING` = 0.
pub const Z_QUERY_TARGET_BEST_MATCHING: c_int = 0;
/// `Z_CONSOLIDATION_MODE_AUTO` = -1. NEGATIVE, which is why the field is a
/// signed `c_int` and not an index.
pub const Z_CONSOLIDATION_MODE_AUTO: c_int = -1;

/// `ZC_REPLY_KEYEXPR_ANY` = 0 — replies to any keyexpr query.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const ZC_REPLY_KEYEXPR_ANY: c_int = 0;
/// `ZC_REPLY_KEYEXPR_MATCHING_QUERY` = 1 — upstream's default
/// (`ReplyKeyExpr::default()`); replies only to intersecting queries.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const ZC_REPLY_KEYEXPR_MATCHING_QUERY: c_int = 1;

/// `Z_CONSOLIDATION_MODE_NONE` = 0 — every reply is delivered.
pub const Z_CONSOLIDATION_MODE_NONE: c_int = 0;
/// `Z_CONSOLIDATION_MODE_MONOTONIC` = 1 — replies are filtered so a key never
/// goes backwards, without waiting for the query to complete.
pub const Z_CONSOLIDATION_MODE_MONOTONIC: c_int = 1;
/// `Z_CONSOLIDATION_MODE_LATEST` = 2 — only the newest reply per key.
pub const Z_CONSOLIDATION_MODE_LATEST: c_int = 2;

/// zenoh's default accepted reply-keyexpr policy (zenoh-c
/// `z_reply_keyexpr_default`).
///
/// `ZC_REPLY_KEYEXPR_MATCHING_QUERY` (1) — upstream's
/// `ReplyKeyExpr::default()`, and the value R311y545 MEASURED against the real
/// `libzenohc.so` after this crate had it as 0. Read from the constant rather
/// than restated, so the two cannot drift.
///
/// R2239 — RENAMED from `zc_reply_keyexpr_default`. zenoh-c defines
/// `z_reply_keyexpr_default` and NO `zc_` spelling
/// (`zenoh-c/src/commons.rs` @ `pub extern "C" fn z_reply_keyexpr_default() -> z_reply_keyexpr_t {`), so the old name was a symbol wz exported and the
/// reference did not while the new one was a symbol a C program could name and
/// not link. One rename closes both halves. Note the contrast with its
/// neighbour: upstream kept BOTH spellings of `locality_default`, which is why
/// that one is an addition below rather than a rename.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub extern "C" fn z_reply_keyexpr_default() -> c_int {
    ZC_REPLY_KEYEXPR_MATCHING_QUERY
}

/// zenoh-c `z_query_consolidation_t` — a one-field wrapper around the mode.
#[repr(C)]
pub struct z_query_consolidation_t {
    /// The consolidation mode.
    pub mode: c_int,
}

// --- R311y568: the five consolidation constructors --------------------------
//
// Returned BY VALUE, which is the whole reason they exist as functions rather
// than as C macros: `z_get_options_t.consolidation` is a struct field and
// upstream's header offers no aggregate initialiser for it. Five symbols a C
// program could name and not link.

/// AUTO consolidation (zenoh-c `z_query_consolidation_auto`), mode `-1`.
#[no_mangle]
pub extern "C" fn z_query_consolidation_auto() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_AUTO,
    }
}

/// The DEFAULT consolidation (zenoh-c `z_query_consolidation_default`).
///
/// AUTO, and read from [`z_query_consolidation_auto`] rather than restated:
/// upstream's `zenoh_constants.h:16` defines `Z_CONSOLIDATION_MODE_DEFAULT` as
/// `Z_CONSOLIDATION_MODE_AUTO`, so one is the other by upstream's own
/// definition and writing `-1` twice would let them drift.
#[no_mangle]
pub extern "C" fn z_query_consolidation_default() -> z_query_consolidation_t {
    z_query_consolidation_auto()
}

/// NONE consolidation (zenoh-c `z_query_consolidation_none`), mode `0`.
#[no_mangle]
pub extern "C" fn z_query_consolidation_none() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_NONE,
    }
}

/// MONOTONIC consolidation (zenoh-c `z_query_consolidation_monotonic`), mode
/// `1`.
#[no_mangle]
pub extern "C" fn z_query_consolidation_monotonic() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_MONOTONIC,
    }
}

/// LATEST consolidation (zenoh-c `z_query_consolidation_latest`), mode `2`.
#[no_mangle]
pub extern "C" fn z_query_consolidation_latest() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_LATEST,
    }
}

/// zenoh-c `z_get_options_t`.
///
/// Mirrored FIELD FOR FIELD, both feature arms, so rustc computes the size from
/// the same list the header declares — the discipline R311y538 established for
/// the publisher options structs. That discipline is what made zenoh 1.10.0's
/// new `cancellation_token` a one-line addition rather than a re-derived
/// literal, and the size is deliberately not restated here: a transcribed one
/// is what Layer C1cc's footprint leg exists to catch, and it caught the two
/// siblings of this struct at that version bump.
#[repr(C)]
pub struct z_get_options_t {
    /// Reply target hint. CARRIED.
    pub target: c_int,
    /// Reply consolidation. CARRIED.
    pub consolidation: z_query_consolidation_t,
    /// Query VALUE payload. CARRIED — consumed by [`z_get`].
    pub payload: *mut z_moved_bytes_t,
    /// Value encoding for the query payload. R311y547 — READ, and carried in
    /// the Query value ext alongside the payload. Typed now that it is used.
    pub encoding: *mut crate::abi::z_moved_encoding_t,
    /// Congestion control. R311y551 — HONOURED: packed into the Request QoS
    /// ext alongside `priority` / `is_express`.
    pub congestion_control: c_int,
    /// Express flag. R311y551 — HONOURED (bit 4 of the Request QoS byte).
    pub is_express: bool,
    /// Destination locality. R311y554 — HONOURED. Note what "ignored" meant
    /// before: `QueryOptions`' own default is `Any`, so a caller who wrote
    /// REMOTE still got the in-process fan.
    pub allowed_destination: c_int,
    /// Which reply keyexprs are accepted — present only under
    /// `Z_FEATURE_UNSTABLE_API`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub accept_replies: c_int,
    /// Priority. R311y551 — HONOURED (bits 0-2 of the Request QoS byte).
    pub priority: c_int,
    /// Querier source info — unstable-only. R311y563: READ and CONSUMED,
    /// stamped onto the outbound Query body's source_info ext.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub source_info: *const crate::source_info::z_source_info_t,
    /// Query attachment. CARRIED — consumed by [`z_get`].
    pub attachment: *mut z_moved_bytes_t,
    /// Timeout in milliseconds. CARRIED.
    pub timeout_ms: u64,
    /// Cancellation token — unstable-only, NEW at zenoh 1.10.0.
    ///
    /// R2949 — HONOURED and typed. It used to be an untyped slot IGNORED on the
    /// premise that no token family existed to put in it; `crate::cancellation`
    /// has declared that family since R2203, and the slot was the one reader
    /// left behind. TAKEN on every path, as upstream's options drop takes it.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t,
}

/// R2949 — TAKE a get-options' cancellation token, on the arm that declares one.
///
/// # Safety
/// `options` must be null or a valid get-options struct.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
unsafe fn take_get_token(options: *mut z_get_options_t) -> Option<CancelToken> {
    if options.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    unsafe { crate::cancellation::take_moved_cancellation_token((*options).cancellation_token) }
}

/// The no-unstable arm: upstream declares no token field there.
///
/// # Safety
/// `options` is unused; the signature matches the sibling above.
#[cfg(feature = "zenoh-c-no-unstable-api")]
unsafe fn take_get_token(_options: *mut z_get_options_t) -> Option<CancelToken> {
    None
}

/// The default target (zenoh-c `z_query_target_default`).
///
/// # Safety
/// Takes no pointers; `unsafe` only because every export here shares one
/// signature discipline.
#[no_mangle]
pub unsafe extern "C" fn z_query_target_default() -> c_int {
    Z_QUERY_TARGET_BEST_MATCHING
}

/// Fill default get options (zenoh-c `z_get_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_get_options_default(this_: *mut z_get_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), GET_DEFAULTS) };
}

/// The defaults [`z_get_options_default`] writes, over null pointers, no express and no
/// cancellation token, which is what upstream's own default writes. Congestion is BLOCK, which is
/// 0 in zenoh-c (the enum is inverted against zenoh-pico's): upstream's request-side default
/// (`CongestionControl::DEFAULT_REQUEST`), which the zenoh preset states. The reply keys are
/// MATCHING_QUERY (1), measured against the real libzenohc on the unstable oracle. A timeout of 0
/// means the session's, not never: the runtime resolves it, as upstream does.
const GET_DEFAULTS: Defaults = defaults!(
    z_get_options_t,
    &[
        preset!(z_get_options_t, target: c_int = Z_QUERY_TARGET_BEST_MATCHING),
        preset!(z_get_options_t, consolidation.mode: c_int = Z_CONSOLIDATION_MODE_AUTO),
        preset!(
            z_get_options_t,
            congestion_control: c_int = crate::publisher::REQUEST_CONGESTION
        ),
        preset!(
            z_get_options_t,
            allowed_destination: c_int = crate::publisher::ZC_LOCALITY_ANY
        ),
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        preset!(z_get_options_t, accept_replies: c_int = ZC_REPLY_KEYEXPR_MATCHING_QUERY),
        preset!(z_get_options_t, priority: c_int = crate::publisher::Z_PRIORITY_DATA),
    ]
);

/// The owned marshal behind a borrowed `z_loaned_reply_t`.
///
/// The Ok arm reuses [`SampleMarshal`] because `z_reply_ok` must hand back a
/// `z_loaned_sample_t*` — so every sample accessor serves this plane unchanged.
#[repr(C)]
pub(crate) struct ReplyMarshal {
    /// This marshal's own address, set by [`Self::bind`]: the first word a loaned pointer
    /// names (`crate::loan_at`), so a pointer to the marshal and a pointer to an owned reply
    /// that holds it both read back as this marshal.
    me: usize,
    is_ok: bool,
    sample: SampleMarshal,
    /// The Err blob, meaningful iff `!is_ok`.
    err_payload: BytesState,
    /// R311y568 — the Err VALUE's own encoding, meaningful iff `!is_ok`.
    ///
    /// A separate field from the sample's, and that is a fidelity point rather
    /// than bookkeeping: a reply carries at most one encoding, the one of its arm
    /// ([`ReplyRef::encoding`]), and `z_reply_err_encoding` must report the
    /// ERROR's. Reading it off the sample half — which the sibling pico ABI does — would report the Put
    /// encoding of a reply that has no Put arm, i.e. always the default.
    err_encoding: wz_session_core::sample::EncodingHint,
    loaned_err_payload: z_loaned_bytes_t,
    loaned_err_encoding: crate::abi::z_loaned_encoding_t,
    /// The node and entity the Response names in its responder extension, `None` for one that
    /// names none: what `z_reply_replier_id` answers. Not the sample's source, which a router
    /// or a queryable stating its own source info makes another node's.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    replier: Option<crate::entity::z_entity_global_id_t>,
}

impl ReplyMarshal {
    /// Build the marshal for one inbound reply, cached views still UNBOUND, with the key, the
    /// payload and the attachment LENT where the session holds them, as a sample's marshal lends
    /// them (`SampleMarshal::reload`): a holder that keeps the reply past the call copies them
    /// then ([`Self::taken`]). `None` when what the reply holds lies in several slices and
    /// the heap has no room for them together.
    ///
    /// # Safety
    /// The marshal goes before `view`'s borrow ends, and nothing else reads `view`'s payload after
    /// when the view says this is the last call that does.
    unsafe fn lending(view: &ReplyRef<'_>) -> Option<Self> {
        let reply = *view;
        let kind = reply.kind;
        let is_ok = !matches!(kind, ReplyKind::Err);
        // A Del reply carries no payload bytes; an Err's payload is the error
        // blob and belongs on the err arm, not the sample.
        //
        // The payload, a value's or an error's, stays where the session delivered it: the marshal
        // holds a second reference to the frame the reply arrived in, or a hold of the chunk of
        // shared memory a queryable answered with, exactly as a sample's marshal does
        // (`Payload::received`).
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        let last = reply.last_call;
        #[cfg(not(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        )))]
        let last = false;
        let none = || Payload::Owned(Vec::new());
        let payload = match (kind, reply.payload_shared) {
            (ReplyKind::Del, _) => none(),
            // SAFETY: the caller's contract.
            (_, Some(shared)) => unsafe { Payload::received(shared, last) },
            // SAFETY: the caller's contract.
            (_, None) => unsafe { lent_run(&reply.payload) }?,
        };
        let (sample_payload, err_payload) = match kind {
            ReplyKind::Err => (none(), payload),
            ReplyKind::Put | ReplyKind::Del => (payload, none()),
        };
        let attachment = match reply.attachment.as_ref() {
            // SAFETY: the caller's contract.
            Some(attachment) => Some(unsafe { lent_run(attachment) }?),
            None => None,
        };
        // The record holds the encoding of the arm the reply is: the value's rides the sample,
        // the error's the err arm.
        let (put_encoding, err_encoding) = match kind {
            ReplyKind::Err => (None, reply.encoding),
            ReplyKind::Put | ReplyKind::Del => (reply.encoding, None),
        };
        let sample_kind = match kind {
            ReplyKind::Del => sample_kind_of(SampleKind::Del),
            // Only Put/Del reach a sample; the Err arm's value is inert (the C
            // side must gate on `z_reply_is_ok` before `z_reply_ok`).
            _ => Z_SAMPLE_KIND_PUT,
        };
        Some(Self {
            me: 0,
            is_ok,
            sample: SampleMarshal::new(
                String::new(),
                sample_payload,
                sample_kind,
                // R311y568 — [`SampleOptionals`] rather than eight positional
                // arguments. A reply is not a sample, so each field of its record
                // is named here.
                crate::sample::SampleOptionals::default()
                    // The reply's attachment rides its sample: it is carried on
                    // the Put reply's inner body, and dropping it here would
                    // make a foreign queryable's metadata invisible.
                    .with_attachment(attachment)
                    // R311y557 — a reply's sample carries its timestamp too,
                    // read through the same `z_sample_timestamp` accessor.
                    .with_timestamp(reply.timestamp.map(|stamp| {
                        crate::timestamp::z_timestamp_t::from_parts(stamp.time, stamp.zid)
                    }))
                    // R311y563 — a REPLY carries a source identity too
                    // (`has_source_info` precedes the `_is_put` split), so the
                    // sample built from one must surface it.
                    .with_source_info(
                        reply
                            .source_info
                            .map(wz_session_core::sample::SourceRef::to_info),
                    )
                    // R311y568 — the Put arm's E-flag, so `z_sample_encoding` on
                    // `z_reply_ok(reply)` reports what the queryable stamped.
                    .with_encoding(encoding_hint_from_wire(put_encoding)),
            )
            .lending_key(reply.keyexpr),
            err_payload: BytesState::of(err_payload),
            err_encoding: encoding_hint_from_wire(err_encoding)
                .unwrap_or_else(crate::encoding::default_encoding),
            loaned_err_payload: z_loaned_bytes_t::null_value(),
            loaned_err_encoding: crate::abi::z_loaned_encoding_t::null_value(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            replier: view
                .responder
                .map(|(zid, eid)| crate::entity::z_entity_global_id_t {
                    zid: crate::zid::z_id_t::from_wire(zid),
                    eid,
                }),
        })
    }

    /// Point every cached view at this marshal's own fields.
    fn bind(&mut self) {
        self.me = self as *const ReplyMarshal as usize;
        self.sample.bind();
        self.loaned_err_payload =
            z_loaned_bytes_t::from_handle(&self.err_payload as *const BytesState as *mut c_void);
        self.loaned_err_encoding = crate::abi::z_loaned_encoding_t::from_handle(
            &self.err_encoding as *const wz_session_core::sample::EncodingHint as *mut c_void,
        );
    }

    /// An INDEPENDENT copy, or `None` when the heap has no room for it
    /// ([`SampleMarshal::deep_copy`]).
    fn deep_copy(&self) -> Option<Self> {
        let sample = self.sample.deep_copy()?;
        let err_payload = BytesState::of(self.err_payload.payload.kept()?);
        Some(self.copy_over(sample, err_payload))
    }

    /// [`Self::deep_copy`] with the payload moved out of this marshal and not shared with it
    /// ([`SampleMarshal::taken`]).
    fn taken(&mut self) -> Option<Self> {
        // An error's sample has no payload to lose, so a heap that fails either leaves the payload
        // where it is.
        let sample = self.sample.taken()?;
        let err_payload = self.err_payload.taken()?;
        Some(self.copy_over(sample, err_payload))
    }

    /// The reply this marshal describes, over `sample` and `err_payload`.
    fn copy_over(&self, sample: SampleMarshal, err_payload: BytesState) -> Self {
        Self {
            me: 0,
            is_ok: self.is_ok,
            sample,
            err_payload,
            err_encoding: self.err_encoding.clone(),
            loaned_err_payload: z_loaned_bytes_t::null_value(),
            loaned_err_encoding: crate::abi::z_loaned_encoding_t::null_value(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            replier: self.replier,
        }
    }
}

/// R311y568 — a [`ReplyRef`]'s wire encoding pair as an [`EncodingHint`].
///
/// `ReplyRef` holds `(id, schema)` because that is what the codec read;
/// [`SampleOptionals`](crate::sample::SampleOptionals) and [`crate::encoding`] both speak
/// [`EncodingHint`]. One conversion, used by both the Put and the Err arm, so the
/// two cannot decode the same wire pair differently.
fn encoding_hint_from_wire(
    wire: Option<(u32, Option<wz_session_core::byte_run::ReplyRun<'_>>)>,
) -> Option<wz_session_core::sample::EncodingHint> {
    let (id, schema) = wire?;
    Some(wz_session_core::encoding_hint::hint_from_schema_bytes(
        // The wire id is a `u16` field the codec widened; a value past `u16`
        // cannot have come off the wire, and saturating keeps this total rather
        // than adding a panic path inside a dispatch.
        u16::try_from(id).unwrap_or(wz_codecs::encoding_ids::ENCODING_ID_UNKNOWN),
        &schema.map(|schema| schema.as_cow()).unwrap_or_default(),
    ))
}

/// Read the marshal behind a loaned reply.
///
/// # Safety
/// `this_` must be null or a pointer this crate handed to a reply callback (or
/// minted by [`z_reply_loan`]) whose marshal is still alive.
unsafe fn reply_marshal<'a>(this_: *const z_loaned_reply_t) -> Option<&'a ReplyMarshal> {
    // SAFETY: the caller's contract — the first word at `this_` is the marshal's address,
    // whether `this_` is the marshal or the owned value that holds it (`crate::loan_at`).
    let at = unsafe { crate::loan_at::state_at(this_ as *const c_void) };
    if at.is_null() {
        return None;
    }
    // SAFETY: as above.
    Some(unsafe { &*at.cast::<ReplyMarshal>() })
}

/// [`reply_marshal`] for a caller that writes the marshal.
///
/// # Safety
/// As [`reply_marshal`], and nothing else reaches the marshal while the borrow lives.
unsafe fn reply_marshal_mut<'a>(this_: *mut z_loaned_reply_t) -> Option<&'a mut ReplyMarshal> {
    // SAFETY: the caller's contract.
    let at = unsafe { crate::loan_at::state_at(this_.cast_const().cast()) };
    // SAFETY: as above, null or the marshal, which was lent to be written.
    unsafe { at.cast_mut().cast::<ReplyMarshal>().as_mut() }
}

/// `reply` on the heap, bound at its final address, as an owned value's handle; null for no reply
/// and for a heap with no room.
fn boxed_handle(reply: Option<ReplyMarshal>) -> Handle {
    let Some(reply) = reply else {
        return std::ptr::null_mut();
    };
    let Ok(mut boxed) = heap_box(|| reply) else {
        return std::ptr::null_mut();
    };
    boxed.bind();
    Box::into_raw(boxed) as Handle
}

/// Take a callback's reply onto the heap: what a reply CHANNEL does when the callback hands it a
/// reply, as [`crate::sample::take_sample`] does for a sample's.
///
/// # Safety
/// `src` must be null or a pointer this crate handed to a reply callback, which nothing else
/// reaches for the length of this call.
pub(crate) unsafe fn take_reply(src: *mut z_loaned_reply_t) -> Handle {
    // SAFETY: the caller's contract, delegated.
    boxed_handle(unsafe { reply_marshal_mut(src) }.and_then(ReplyMarshal::taken))
}

/// The marshal of a get's C closure ([`reply_callback`]): hand `call` one reply the get's row
/// admitted. A reply that lies in several slices the heap has no room for together is not handed
/// over.
///
/// # Safety
/// `call` is the `z_closure_reply_callback_t` function [`reply_callback`] erased, and `context` its
/// closure's.
unsafe fn fire_reply(call: CCall, context: *mut c_void, view: &ReplyRef<'_>) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe { core::mem::transmute::<CCall, ReplyFn>(call) };
    // SAFETY: the marshal goes with this call, inside the borrow of `view`.
    let Some(mut marshal) = (unsafe { ReplyMarshal::lending(view) }) else {
        return;
    };
    // Bind AFTER the move out of `lending` — final address only here.
    marshal.bind();
    let reply_ptr = &mut marshal as *mut ReplyMarshal as *mut z_loaned_reply_t;
    // SAFETY: `call` is the C callback and `marshal` outlives it; the borrowed
    // reply is valid only for its duration. A panic unwinding across the C
    // boundary is UB, so it is caught.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        call(reply_ptr, context);
    }));
}

// --- the closure exports ----------------------------------------------------

/// Construct a reply closure from its parts (zenoh-c `z_closure_reply`).
///
/// # Safety
/// `this_` must be valid and writable; `call` / `drop` must be null or valid C
/// function pointers.
#[no_mangle]
pub unsafe extern "C" fn z_closure_reply(
    this_: *mut z_owned_closure_reply_t,
    call: z_closure_reply_callback_t,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = z_owned_closure_reply_t {
                context,
                call,
                drop,
            }
        };
    });
}

/// Drop a reply closure that was never used (zenoh-c `z_closure_reply_drop`).
///
/// # Safety
/// `closure_` must be null or a valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_closure_reply_drop(closure_: *mut z_moved_closure_reply_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_reply_t,
        z_moved_closure_reply_t,
        crate::handlers::z_internal_closure_reply_null,
        crate::handlers::z_internal_closure_reply_check,
        z_closure_reply_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::retire(closure_, |v| crate::abi::release_closure(v.context, v.drop)) };
        Z_OK
    });
}

// --- the reply accessors ----------------------------------------------------

/// `true` iff the reply carries data rather than an error (zenoh-c
/// `z_reply_is_ok`).
///
/// A gravestone reads as NOT ok, so a C program that checks this before
/// `z_reply_ok` never dereferences one.
///
/// # Safety
/// `this_` must be null or a live loaned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_is_ok(this_: *const z_loaned_reply_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { reply_marshal(this_) }.is_some_and(|m| m.is_ok)
    })
}

/// Borrow the reply's sample (zenoh-c `z_reply_ok`).
///
/// # Safety
/// `this_` must be null or a live loaned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_ok(this_: *const z_loaned_reply_t) -> *const z_loaned_sample_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { reply_marshal(this_) } {
            Some(m) if m.is_ok => m.sample.as_loaned(),
            _ => std::ptr::null(),
        }
    })
}

/// Borrow the reply's ERROR (zenoh-c `z_reply_err`).
///
/// Exported even though no upstream example in the corpus calls it: a C program
/// that branches on `!z_reply_is_ok` has nothing to read without it, so leaving
/// it out would ship a reply plane whose error arm is unreachable.
///
/// # Safety
/// `this_` must be null or a live loaned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err(
    this_: *const z_loaned_reply_t,
) -> *const z_loaned_reply_err_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { reply_marshal(this_) } {
            Some(m) if !m.is_ok => m as *const ReplyMarshal as *const z_loaned_reply_err_t,
            _ => std::ptr::null(),
        }
    })
}

/// Borrow the error's payload (zenoh-c `z_reply_err_payload`).
///
/// # Safety
/// `this_` must be null or a live loaned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_payload(
    this_: *const z_loaned_reply_err_t,
) -> *const z_loaned_bytes_t {
    guard_val(std::ptr::null(), || {
        if this_.is_null() {
            return std::ptr::null();
        }
        // SAFETY: `z_reply_err` mints this pointer from a `ReplyMarshal`.
        let m = unsafe { &*(this_ as *const ReplyMarshal) };
        &m.loaned_err_payload as *const z_loaned_bytes_t
    })
}

// --- R311y568: the OWNED reply-error family + the four mutable accessors -----
//
// Eleven symbols the real `libzenohc.so` defines and this cdylib did not. The
// crate's previous position was that a borrow-only error arm was enough because
// no corpus example constructs an owned one; the census asks whether a C program
// CAN name them, and eleven of these were link errors.
//
// The loan model is the same one the pico ABI argued for at y559 and it is
// load-bearing rather than stylistic: `z_reply_err_loan` hands back the boxed
// [`ReplyMarshal`], NOT the owned struct's own address, because the OTHER
// producer of a `z_loaned_reply_err_t*` is `z_reply_err(reply)` — which hands
// back the dispatcher's marshal. An accessor cannot tell two pointee types apart
// behind one C pointer type, so both producers must yield a `ReplyMarshal` or
// `z_reply_err_payload` would read a `bool` field as a pointer on one of the two
// paths.

/// Read the marshal behind a loaned reply ERROR.
///
/// # Safety
/// `this_` must be null or a pointer minted by [`z_reply_err`] /
/// [`z_reply_err_loan`] whose marshal is still alive.
unsafe fn reply_err_marshal<'a>(this_: *const z_loaned_reply_err_t) -> Option<&'a ReplyMarshal> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract — both producers aim this at a
    // `ReplyMarshal`; see the section note.
    Some(unsafe { &*(this_ as *const ReplyMarshal) })
}

/// The error VALUE's encoding (zenoh-c `z_reply_err_encoding`).
///
/// Reads `ReplyMarshal::err_encoding`, which is an Err reply's `ReplyRef::encoding`
/// pair — not the sample half's Put encoding. See that field for why the two are
/// separate.
///
/// # Safety
/// `this_` must be null or a live loaned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_encoding(
    this_: *const z_loaned_reply_err_t,
) -> *const z_loaned_encoding_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { reply_err_marshal(this_) } {
            Some(m) => &m.loaned_err_encoding as *const z_loaned_encoding_t,
            None => std::ptr::null(),
        }
    })
}

/// Mutably borrow the error's payload (zenoh-c `z_reply_err_payload_mut`).
///
/// # Safety
/// `this_` must be null or a live loaned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_payload_mut(
    this_: *mut z_loaned_reply_err_t,
) -> *mut z_loaned_bytes_t {
    guard_val(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { reply_err_marshal(this_) } {
            Some(m) => &m.loaned_err_payload as *const z_loaned_bytes_t as *mut z_loaned_bytes_t,
            None => std::ptr::null_mut(),
        }
    })
}

/// Deep-copy a borrowed reply error into an owned one (zenoh-c
/// `z_reply_err_clone`).
///
/// Copies the WHOLE marshal rather than just the error blob: the owned value has
/// to answer `z_reply_err_payload` AND `z_reply_err_encoding` after the callback
/// frame is gone, and both read the marshal.
///
/// # Safety
/// `dst` must be null or valid and writable; `this_` must be null or a live
/// loaned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_clone(
    dst: *mut z_owned_reply_err_t,
    this_: *const z_loaned_reply_err_t,
) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // The gravestone first, so cloning a null error yields an empty owned
        // value rather than leaving a stale stack one.
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_reply_err_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        let Some(m) = (unsafe { reply_err_marshal(this_) }) else {
            return;
        };
        // A heap with no room for the copy leaves the gravestone.
        // SAFETY: `dst` is writable per the caller's contract.
        unsafe { *dst = z_owned_reply_err_t::from_handle(boxed_handle(m.deep_copy())) };
    });
}

/// Borrow an owned reply error (zenoh-c `z_reply_err_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_loan(
    this_: *const z_owned_reply_err_t,
) -> *const z_loaned_reply_err_t {
    guard_val(std::ptr::null(), || {
        if this_.is_null() {
            return std::ptr::null();
        }
        // The handle IS the marshal pointer — see the section note.
        // SAFETY: the caller's contract.
        unsafe { (*this_).handle as *const z_loaned_reply_err_t }
    })
}

/// Mutably borrow an owned reply error (zenoh-c `z_reply_err_loan_mut`).
///
/// # Safety
/// As [`z_reply_err_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_loan_mut(
    this_: *mut z_owned_reply_err_t,
) -> *mut z_loaned_reply_err_t {
    guard_val(std::ptr::null_mut(), || {
        if this_.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's contract.
        unsafe { (*this_).handle as *mut z_loaned_reply_err_t }
    })
}

/// `true` iff the owned reply error holds a live marshal (zenoh-c
/// `z_internal_reply_err_check`).
///
/// # Safety
/// `this_` must be null or a valid owned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_internal_reply_err_check(this_: *const z_owned_reply_err_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned reply error (zenoh-c `z_internal_reply_err_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_internal_reply_err_null(this_: *mut z_owned_reply_err_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_reply_err_t::null_value() };
    }
}

/// Free an owned reply error (zenoh-c `z_reply_err_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_drop(this_: *mut z_moved_reply_err_t) {
    crate::abi::owned_row!(
        drop z_owned_reply_err_t,
        z_moved_reply_err_t,
        z_internal_reply_err_null,
        z_internal_reply_err_check,
        z_reply_err_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<ReplyMarshal>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut ReplyMarshal))
            })
        };
        Z_OK
    });
}

/// Mutably borrow the reply's ERROR (zenoh-c `z_reply_err_mut`).
///
/// The mutable mirror of [`z_reply_err`], with the same Ok/Err gate: a reply that
/// carries data yields null, so a C program that reaches for the error arm
/// without checking gets a null rather than a sample reinterpreted as an error.
///
/// # Safety
/// `this_` must be null or a live loaned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_mut(
    this_: *mut z_loaned_reply_t,
) -> *mut z_loaned_reply_err_t {
    guard_val(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { reply_marshal(this_) } {
            Some(m) if !m.is_ok => m as *const ReplyMarshal as *mut z_loaned_reply_err_t,
            _ => std::ptr::null_mut(),
        }
    })
}

/// Mutably borrow the reply's SAMPLE (zenoh-c `z_reply_ok_mut`).
///
/// # Safety
/// `this_` must be null or a live loaned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_ok_mut(this_: *mut z_loaned_reply_t) -> *mut z_loaned_sample_t {
    guard_val(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract; the first word is the marshal's address.
        let at = unsafe { crate::loan_at::state_at(this_.cast_const().cast()) };
        let m = at.cast_mut().cast::<ReplyMarshal>();
        // SAFETY: as above, a live marshal, and the field projection makes no reference that a read
        // through `this_` would end.
        unsafe {
            if m.is_null() || !(*m).is_ok {
                return std::ptr::null_mut();
            }
            std::ptr::addr_of_mut!((*m).sample).cast()
        }
    })
}

/// Mutably borrow an owned reply (zenoh-c `z_reply_loan_mut`).
///
/// The loan is the owned value's own address, as zenoh-c's is, so that
/// [`z_reply_take_from_loaned`] can empty the value it takes from (`crate::loan_at`).
///
/// # Safety
/// `this_` must be null or a valid owned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_loan_mut(this_: *mut z_owned_reply_t) -> *mut z_loaned_reply_t {
    this_ as *mut z_loaned_reply_t
}

/// Deep-copy a borrowed reply into an owned one (zenoh-c `z_reply_clone`).
///
/// # Safety
/// `dst` must be null or valid and writable; `this_` must be null or a live
/// loaned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_clone(dst: *mut z_owned_reply_t, this_: *const z_loaned_reply_t) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_reply_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        let copy = unsafe { reply_marshal(this_) }.and_then(ReplyMarshal::deep_copy);
        // SAFETY: `dst` is writable per the caller's contract; a null handle is the gravestone.
        unsafe { *dst = z_owned_reply_t::from_handle(boxed_handle(copy)) };
    });
}

/// Take ownership of a mutably borrowed reply (zenoh-c
/// `z_reply_take_from_loaned`).
///
/// A MOVE, as [`crate::sample::z_sample_take_from_loaned`] spells out: the loaned pointer names
/// either a live owned value, which is emptied, or a stack frame's marshal, whose payload is moved
/// out (`crate::loan_at`).
///
/// # Safety
/// `dst` must be null or valid and writable; `src` must be null, a live owned reply or a live
/// loaned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_take_from_loaned(
    dst: *mut z_owned_reply_t,
    src: *mut z_loaned_reply_t,
) {
    if dst.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    match unsafe { crate::loan_at::take_slot(src as *mut c_void, z_owned_reply_t::null_value()) } {
        Some(handle) => {
            // SAFETY: the caller's contract — `dst` is writable. The word moved is not followed.
            unsafe { *dst = z_owned_reply_t::from_handle(handle) }
        }
        None => guard_val((), || {
            // The gravestone first, so a null reply leaves an empty owned value.
            // SAFETY: the caller's contract.
            unsafe { *dst = z_owned_reply_t::null_value() };
            // SAFETY: the caller's contract, delegated.
            let handle = unsafe { take_reply(src) };
            // SAFETY: as above; a null handle is the gravestone.
            unsafe { *dst = z_owned_reply_t::from_handle(handle) };
        }),
    }
}

/// The REPLIER's global entity id, if the reply carried one (zenoh-c
/// `z_reply_replier_id`).
///
/// Returns `false` and leaves `out_id` untouched when the Response named no
/// responder, which is upstream's contract, and is why the id is an out-param
/// rather than a return value: a zero id and an absent id are different facts
/// and a by-value return could not distinguish them.
///
/// Read from the Response's responder extension, for an Ok reply and an Err
/// alike, as upstream reads `Reply::replier_id` off it, and not from the source
/// info of the reply's sample: a reply routed through a node, or one whose
/// queryable stated a source info of its own, names a source other than its
/// replier.
///
/// UNSTABLE-gated, as upstream gates it and as `z_entity_global_id_t` requires.
///
/// # Safety
/// `this_` must be null or a live loaned reply; `out_id` must be null or valid
/// and writable.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_reply_replier_id(
    this_: *const z_loaned_reply_t,
    out_id: *mut crate::entity::z_entity_global_id_t,
) -> bool {
    guard_val(false, || {
        if out_id.is_null() {
            return false;
        }
        // SAFETY: the caller's contract, delegated.
        let Some(replier) = unsafe { reply_marshal(this_) }.and_then(|m| m.replier) else {
            return false;
        };
        // SAFETY: `out_id` is writable per the caller's contract.
        unsafe { *out_id = replier };
        true
    })
}

/// Borrow an owned reply (zenoh-c `z_reply_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_loan(this_: *const z_owned_reply_t) -> *const z_loaned_reply_t {
    guard_val(std::ptr::null(), || {
        if this_.is_null() {
            return std::ptr::null();
        }
        // The handle IS the marshal pointer — a loan reads slot 0.
        // SAFETY: the caller's contract.
        unsafe { (*this_).handle as *const z_loaned_reply_t }
    })
}

/// `true` iff the owned reply holds a live marshal (zenoh-c
/// `z_internal_reply_check`).
///
/// # Safety
/// `this_` must be null or a valid owned reply.
#[no_mangle]
pub unsafe extern "C" fn z_internal_reply_check(this_: *const z_owned_reply_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned reply (zenoh-c `z_internal_reply_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned reply.
#[no_mangle]
pub unsafe extern "C" fn z_internal_reply_null(this_: *mut z_owned_reply_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_reply_t::null_value() };
    }
}

/// Free an owned reply (zenoh-c `z_reply_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_drop(this_: *mut z_moved_reply_t) {
    crate::abi::owned_row!(
        drop z_owned_reply_t,
        z_moved_reply_t,
        z_internal_reply_null,
        z_internal_reply_check,
        z_reply_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<ReplyMarshal>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut ReplyMarshal))
            })
        };
        Z_OK
    });
}

// --- z_get ------------------------------------------------------------------

/// Issue one get through the engine's one issue of a get ([`SessionApi::issue_get`]), a
/// registry's or a node's: the registry fans it across every face and, where its destination
/// admits it, the session's own queryables; a node asks it by its own face, which routes it. Each
/// leg holds a count of the get's one callback.
///
/// Shared with [`crate::querier`], which differs only in where the keyexpr and
/// options come from, and in the owner its gets are asked for (`owner`), which the querier's
/// undeclaration ends them by; a get of the session is asked for none.
///
/// The token is the engine's to register, before any leg is asked, as upstream registers a
/// query's cancellation before it sends it; a token whose cancel has started refuses the get,
/// which upstream fails with "Query was cancelled" (`zenoh/src/api/session.rs` @
/// `bail!("Query was cancelled")`), `Z_EGENERIC` in zenoh-c. A refused get lets its callback go
/// within the call, so the C `drop(context)` still reports it over; one that reached nobody is
/// over the same way, with `Z_OK`.
// The parts a door reads of one get, each its own: none of them travels with another.
#[allow(clippy::too_many_arguments)]
pub(crate) fn issue_get(
    engine: &crate::session::Engine,
    keyexpr: &str,
    parameters: Option<&[u8]>,
    opts: QueryOptionsOf<'_>,
    value: crate::bytes::ValueChunk,
    callback: ReplyCallback,
    owner: Option<wz_capi_port::GetsOwner>,
    token: Option<CancelToken>,
) -> ZResult {
    let opts = match parameters {
        Some(params) if !params.is_empty() => opts.with_parameters_lent(params),
        _ => opts,
    };
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    if let Some(buffer) = value {
        return issue_shm_get(engine, keyexpr, opts, buffer, callback, owner, token);
    }
    #[cfg(not(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    )))]
    if let Some(never) = value {
        match never {}
    }
    let wire = wz_capi_port::WireKey::literal();
    // The query written where the order holds it, the one record of the get.
    let order = wz_capi_port::GetOrder::plain(
        keyexpr,
        &wire,
        wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk {
            owner,
            ..opts.ask()
        }),
    );
    // Named by the trait: the cooperative engine has an issue of its own beside the port's.
    let issued = SessionApi::issue_get(engine, &order, token.map(TokenRef::shared), callback);
    crate::session::shut_or(engine, get_answer(issued))
}

/// The get's one callback, made of its C closure: each reply the get's row admitted is handed to
/// the C function through [`fire_reply`], and the engine's letting go of it, the get's end, runs
/// the closure's `drop(context)`. The closure's words lie in the callback itself, so none of the
/// heap is asked for them.
pub(crate) fn reply_callback(closure: CReplyClosure) -> ReplyCallback {
    let (call, context, drop) = closure.into_parts();
    // SAFETY: two function pointers of one size; `fire_reply` alone calls it, as the type it is
    // erased from here.
    let call = call.map(|call| unsafe { core::mem::transmute::<ReplyFn, CCall>(call) });
    // SAFETY: zenoh-c's closure contract (`crate::ffi::CClosure`): the context is usable from any
    // thread, and the drop runs once, after the last call, which the callback owes from here.
    unsafe { ReplyCallback::c(fire_reply, call, context, drop, None) }
}

/// The code a get answers for what the engine made of it: `Z_OK` for a get it took, a zero-leg
/// one among them; for a refusal, upstream's code for the same cause. A query the codec cannot
/// build is `Z_EINVAL`. A token whose cancel had
/// started is "Query was cancelled", `Z_EGENERIC`; a closed session is `Z_ESESSION_CLOSED`, as
/// upstream's query on a session whose primitives are gone fails
/// (`zenoh/src/api/session.rs` @ `let primitives = state.primitives()?;`); a session with no room
/// for the get, or none for its registration on its token, or that does not carry what the get
/// states, is `Z_EUNAVAILABLE`; anything else is `Z_EGENERIC`.
pub(crate) fn get_answer(issued: Result<usize, Refusal>) -> ZResult {
    match issued {
        Ok(_) => Z_OK,
        Err(Refusal::Closed) => crate::result::Z_ESESSION_CLOSED,
        Err(Refusal::ExceedsCapacity) => Z_EINVAL,
        Err(Refusal::TableFull | Refusal::NoRoom | Refusal::NotHonoured(_) | Refusal::NotBuilt) => {
            Z_EUNAVAILABLE
        }
        Err(_) => crate::result::Z_EGENERIC,
    }
}

/// The get of a query whose value is a chunk of shared memory, through the engine's get of one
/// ([`SessionApi::get_shm_on_wire`]): a face that negotiated shared memory is
/// sent the chunk's descriptor and every other leg its bytes, the local leg included, the token
/// and the answer as [`issue_get`]'s.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
fn issue_shm_get(
    engine: &crate::session::Engine,
    keyexpr: &str,
    opts: QueryOptionsOf<'_>,
    value: wz_session_core::extshm::ShmSendHandle,
    callback: ReplyCallback,
    owner: Option<wz_capi_port::GetsOwner>,
    token: Option<CancelToken>,
) -> ZResult {
    let issued = engine.get_shm_on_wire(
        keyexpr,
        &wz_capi_port::WireKey::literal(),
        &wz_session_core::query_parts::QueryAsk {
            owner,
            ..opts.ask()
        },
        value,
        token.map(TokenRef::shared),
        callback,
    );
    crate::session::shut_or(engine, get_answer(issued))
}

/// The options and the value buffer of a get once its session has decided whether to copy the
/// value into its provider, as upstream's transport does for a query
/// (`io/zenoh-transport/src/common/shm/interop.rs` @ `let p = if policy.query {`). A value that
/// is a chunk already is sent as itself and `promote` is not asked. A value of plain bytes that
/// `promote` copies leaves the options and rides beside them as the copy, as a chunk does, so
/// the query does not carry it twice; any other stays in the options and goes as its bytes.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) fn with_promoted_value<'a>(
    mut opts: QueryOptionsOf<'a>,
    value: crate::bytes::ValueChunk,
    promote: impl FnOnce(&[u8]) -> Option<wz_session_core::extshm::ShmSendHandle>,
) -> (QueryOptionsOf<'a>, crate::bytes::ValueChunk) {
    if value.is_some() {
        return (opts, value);
    }
    let promoted = opts.payload.as_deref().and_then(promote);
    if promoted.is_some() {
        opts.payload = None;
    }
    (opts, promoted)
}

/// `opts` with the session's `queries_default_timeout` (`session_ms`) where they state no
/// timeout, as upstream's get and querier leave such a query the session's
/// (`zenoh-c/src/get.rs` @ `if options.timeout_ms != 0 {`). The raw field is read for whether the
/// call stated one; a build without `query-timeout` keeps no timeout to state either way.
pub(crate) fn with_session_timeout(opts: QueryOptions, session_ms: u32) -> QueryOptions {
    if opts.timeout_ms == 0 {
        opts.with_timeout_ms(session_ms)
    } else {
        opts
    }
}

/// A token a get was handed, one count of the token both C ABIs share.
pub(crate) type CancelToken = Strong<CancellationToken>;

/// The bytes a get's options moved in, its value and its attachment, held as they were for as long
/// as the get is being asked: it reads them where they are, so none is copied for it.
#[derive(Default)]
pub(crate) struct Carried {
    value: Option<Payload>,
    attachment: Option<Payload>,
}

impl Carried {
    /// Take the value and the attachment out of a get's options, and beside them the chunk of
    /// shared memory the value is, when it is one (R3059): it is not bytes the options hold, and
    /// the fan-out hands it to each leg beside them.
    ///
    /// # Safety
    /// Both must be null or valid moved bytes, which are consumed.
    pub(crate) unsafe fn take(
        value: *mut z_moved_bytes_t,
        attachment: *mut z_moved_bytes_t,
    ) -> (Self, crate::bytes::ValueChunk) {
        // SAFETY: the caller's contract, for both.
        let ((value, chunk), attachment) = unsafe {
            (
                crate::bytes::take_query_value(value),
                crate::bytes::take_payload(attachment),
            )
        };
        (Self { value, attachment }, chunk)
    }

    /// `opts` carrying what was moved in, read here for as long as the get is being asked.
    pub(crate) fn lent<'a>(&'a self, opts: QueryOptionsOf<'a>) -> QueryOptionsOf<'a> {
        let opts = match self.value.as_deref() {
            Some(value) => opts.with_payload_lent(value),
            None => opts,
        };
        match self.attachment.as_deref() {
            Some(attachment) => opts.with_attachment_lent(attachment),
            None => opts,
        }
    }
}

/// Turn a `z_get_options_t` into wz [`QueryOptions`], or `Z_EINVAL` for a value of an enum field
/// the enum does not name, with what it moved in beside them ([`Carried::take`]).
///
/// A NULL pointer is upstream's "defaults", not an error.
///
/// # Safety
/// `options` must be null or a valid get options struct; its `payload` and
/// `attachment` are CONSUMED.
unsafe fn get_options(
    options: *mut z_get_options_t,
) -> (
    Result<QueryOptions, ZResult>,
    Carried,
    crate::bytes::ValueChunk,
) {
    let mut opts = QueryOptions::default();
    if options.is_null() {
        return (Ok(opts), Carried::default(), None);
    }
    // SAFETY: the caller's contract.
    let o = unsafe { &mut *options };
    // The owned fields are taken whatever the enum fields read, so a refused get consumes them as
    // a sent one does; the fields are read last, by the body a querier's are read through.
    // SAFETY: the caller's contract — both are moved values this consumes.
    let (carried, value_chunk) = unsafe { Carried::take(o.payload, o.attachment) };
    // R311y547 — the query VALUE's encoding. `payload` + `encoding` collapse
    // into the wire `_z_value_t` pair that `QueryMetadata::value` threads onto
    // `RequestQueryBuilder::query_value` (the Q_B / Q_E value ext 0x03), so a
    // querier that set one was previously sending its payload with the default
    // label. TAKEN, for the reason `crate::encoding::take_stated_encoding`
    // documents.
    // SAFETY: the caller's contract.
    if let Some(hint) = unsafe { crate::encoding::take_stated_encoding(&mut o.encoding) } {
        opts = opts.with_encoding(hint);
    }
    // R311y563 — the query's SOURCE INFO (the Query body's ext 0x01). TAKEN,
    // not read: upstream types it `z_moved_source_info_t*`, so ownership
    // transfers on return. Until the `z_owned_source_info_t` family existed
    // there was no type to point the field at, which is why it was `c_void`.
    // SAFETY: the caller's contract.
    // R311y563 — the two arms exist because upstream gates the FIELD, not just
    // the functions: `source_info` sits behind `#if defined(Z_FEATURE_UNSTABLE_API)`
    // in every option struct, so on the no-unstable arm there is nothing to read
    // and `crate::source_info` is not compiled at all. Binding the value once and
    // branching HERE keeps the rest of the fold arm-independent, which is what a
    // `#[cfg]` in the middle of an expression cannot do.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    // SAFETY: the caller's contract.
    let taken_source_info = unsafe { crate::source_info::borrowed_source_info(o.source_info) };
    #[cfg(feature = "zenoh-c-no-unstable-api")]
    let taken_source_info: Option<wz_session_core::sample::SourceInfo> = None;
    if let Some(info) = taken_source_info {
        opts = opts.with_source_info(info);
    }
    let stated =
        reach_stated(opts, o.timeout_ms, o.target, o.consolidation.mode).and_then(|opts| {
            levels_stated(
                opts,
                o.priority,
                o.congestion_control,
                o.is_express,
                o.allowed_destination,
            )
        });
    (stated, carried, value_chunk)
}

/// Let go of what `options` moves, for a door over [`z_get`] that refuses before it issues one.
///
/// # Safety
/// `options` must be null or a valid get options struct; what it moves is CONSUMED.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) unsafe fn let_go_of_options(options: *mut z_get_options_t) {
    // SAFETY: the caller's contract.
    drop(unsafe { (get_options(options), take_get_token(options)) });
}

/// `opts` with the timeout, the target and the consolidation a get's or a querier's options state
/// as their C values, each enum value read into the one it names, or `Z_EINVAL` for one the enum
/// does not name: what both doors read those fields through, straight into the core's options.
pub(crate) fn reach_stated(
    opts: QueryOptions,
    timeout_ms: u64,
    target: c_int,
    consolidation: c_int,
) -> Result<QueryOptions, ZResult> {
    // wz's timeout field is a `u32`; SATURATE rather than wrap, because a
    // wrapped huge timeout becomes a tiny one and expires the get immediately.
    let mut opts = opts.with_timeout_ms(timeout_ms.min(u32::MAX as u64) as u32);
    if let Some(target) = query_target_of(target)? {
        opts = opts.with_target(target);
    }
    if let Some(mode) = consolidation_of(consolidation)? {
        opts = opts.with_consolidation(mode);
    }
    Ok(opts)
}

/// `opts` with the levels and the destination a get's or a querier's options state as their C
/// values, or `Z_EINVAL` for a value its enum does not name, as [`reach_stated`] reads the rest.
pub(crate) fn levels_stated(
    opts: QueryOptions,
    priority: crate::publisher::z_priority_t,
    congestion_control: crate::publisher::z_congestion_control_t,
    is_express: bool,
    allowed_destination: crate::publisher::zc_locality_t,
) -> Result<QueryOptions, ZResult> {
    // The request-side QoS trio rides ONE packed byte (the Request outer ext
    // `_Z_MSG_EXT_ENC_ZINT | 0x01`), so all three are set unconditionally rather than each
    // behind an is-it-non-default test: the suppression of a fully-default byte belongs at
    // the single wire seam in `build_request_query_with_meta`. The destination keeps the
    // local half of `fan_get` from running when a caller wrote REMOTE.
    Ok(opts
        .with_priority(crate::publisher::priority_of(priority)?)
        .with_congestion_control(crate::publisher::congestion_of(congestion_control)?)
        .with_express(is_express)
        .with_allowed_destination(crate::put::locality_of(allowed_destination)?))
}

/// zenoh-c's target constant as a wz target, or `Z_EINVAL` for a value the enum does not name.
/// `BEST_MATCHING` is `None`, which leaves the wire byte elided and the peer reading its own
/// default.
pub(crate) const fn query_target_of(
    target: c_int,
) -> Result<Option<wz_session_core::query_mode::QueryTarget>, ZResult> {
    use wz_session_core::query_mode::QueryTarget;
    match target {
        Z_QUERY_TARGET_BEST_MATCHING => Ok(None),
        1 => Ok(Some(QueryTarget::All)),
        2 => Ok(Some(QueryTarget::AllComplete)),
        _ => Err(Z_EINVAL),
    }
}

/// zenoh-c's consolidation constant as a wz mode, or `Z_EINVAL` for a value the enum does not
/// name. `AUTO` (-1) is what this build of zenoh-c makes of it. With the unstable API it is `None`,
/// named nothing, which the session resolves as zenoh's does: LATEST, or NONE for a selector with a
/// time range. Without it, zenoh's session never reads the range (`zenoh/src/api/session.rs` @
/// `ConsolidationMode::Auto if parameters.time_range().is_some() => ConsolidationMode::None,` sits
/// under its `unstable` feature), so AUTO is LATEST whatever the selector says, named here for the
/// session to keep.
pub(crate) const fn consolidation_of(
    mode: c_int,
) -> Result<Option<wz_session_core::query_mode::ConsolidationMode>, ZResult> {
    use wz_session_core::query_mode::ConsolidationMode;
    match mode {
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        Z_CONSOLIDATION_MODE_AUTO => Ok(None),
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        Z_CONSOLIDATION_MODE_AUTO => Ok(Some(ConsolidationMode::Latest)),
        0 => Ok(Some(ConsolidationMode::None)),
        1 => Ok(Some(ConsolidationMode::Monotonic)),
        2 => Ok(Some(ConsolidationMode::Latest)),
        _ => Err(Z_EINVAL),
    }
}

/// Query the network (zenoh-c `z_get`). Consumes the moved closure on every
/// path.
///
/// # Safety
/// `session` must be a valid loaned session; `key_expr` must be a valid loaned
/// keyexpr; `parameters` must be null or NUL-terminated; `callback` must be a
/// valid moved reply closure; `options` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_get(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    parameters: *const c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated. The selector is read as a
    // NUL-terminated string here and handed to the shared core as bytes.
    unsafe {
        get_with_selector(
            session,
            key_expr,
            nul_terminated(parameters),
            callback,
            options,
            Ok(QueryStatement::default()),
        )
    }
}

/// R311y568 — `z_get` with an explicit selector LENGTH (zenoh-c
/// `z_get_with_parameters_substr`).
///
/// The general form: upstream's NUL-terminated `z_get` is the special case where
/// the length is measured for you, which is why both route through one core
/// rather than one calling the other. A selector that is a SLICE of a larger
/// buffer — the shape a C program parsing a URL ends up with — cannot be passed
/// through the NUL-terminated entry point without copying it first.
///
/// # Safety
/// As [`z_get`], except that `parameters` must be null or point at
/// `parameters_len` readable bytes rather than being NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_get_with_parameters_substr(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    parameters: *const c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe {
        get_with_selector(
            session,
            key_expr,
            counted_bytes(parameters, parameters_len),
            callback,
            options,
            Ok(QueryStatement::default()),
        )
    }
}

/// The bytes of a NUL-terminated selector where the program keeps them, or `None` for a null
/// pointer.
///
/// # Safety
/// `parameters` must be null or NUL-terminated, and stay as it is for `'a`.
pub(crate) unsafe fn nul_terminated<'a>(parameters: *const c_char) -> Option<&'a [u8]> {
    if parameters.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    Some(unsafe { CStr::from_ptr(parameters) }.to_bytes())
}

/// The bytes of a counted selector where the program keeps them, or `None` for a null pointer.
///
/// A null pointer with a NON-ZERO length is also `None` rather than a read: the
/// caller's arguments contradict each other, and upstream's own guard is the
/// same shape ([`crate::bytes::z_bytes_copy_from_buf`] states it explicitly).
///
/// # Safety
/// `parameters` must be null or point at `parameters_len` readable bytes, which stay as they are for
/// `'a`.
pub(crate) unsafe fn counted_bytes<'a>(
    parameters: *const c_char,
    parameters_len: usize,
) -> Option<&'a [u8]> {
    if parameters.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    Some(unsafe { std::slice::from_raw_parts(parameters as *const u8, parameters_len) })
}

/// The body BOTH `z_get` spellings share.
///
/// One core rather than two, because the closure and the moved options fields
/// must be consumed on every path in both — and "consumed on every path" is
/// exactly the property a second copy loses first.
///
/// `stated` is what the get stated beyond its options (the links it may be asked on, the node it
/// is addressed to) or the code its refusal answers, read after the closure and the options'
/// owned fields are consumed, so a refused get consumes them as a sent one does.
///
/// # Safety
/// As [`z_get`], with `params` already read out of whichever selector form the
/// caller used.
pub(crate) unsafe fn get_with_selector(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    params: Option<&[u8]>,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
    stated: Result<QueryStatement, ZResult>,
) -> ZResult {
    guarded(|| {
        // Adopt the closure FIRST (consume-on-all-paths): from here every early
        // return completes the get, which is upstream's behaviour: the C
        // `drop(context)` IS the get's completion signal.
        // SAFETY: the caller's contract.
        let closure = unsafe { CReplyClosure::take(callback) };
        // The options' moved payload / attachment are consumed here too, on
        // every path, for the same reason.
        // SAFETY: the caller's contract.
        let (opts, carried, value) = unsafe { get_options(options) };
        // R2949 — the token too, on the same every-path line.
        // SAFETY: the caller's contract.
        let token = unsafe { take_get_token(options) };
        let Some(closure) = closure else {
            return Z_ENULL;
        };
        let opts = match opts {
            Ok(opts) => opts,
            Err(refusal) => return refusal,
        };
        let stated = match stated {
            Ok(stated) => stated,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        let opts = with_session_timeout(opts, held.queries_default_timeout_ms());
        let opts = carried.lent(stated.apply(opts));
        // A large value the session copies into its provider, so that a peer that negotiated
        // shared memory is sent its descriptor.
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        let (opts, value) = with_promoted_value(opts, value, |bytes| {
            crate::shm::promoted(
                held,
                wz_open_plan::session_defaults::PromotedMessage::Query,
                bytes,
            )
        });
        let callback = reply_callback(closure);
        issue_get(
            held.engine_ref(),
            ke,
            params,
            opts,
            value,
            callback,
            None,
            token,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a default get under a time range resolves to, as the session resolves the mode the
    /// options name: zenoh's session reads the time range only where its `unstable` feature is
    /// compiled in (`zenoh/src/api/session.rs` @ `#[cfg(feature = "unstable")]` above
    /// `zenoh/src/api/session.rs` @
    /// `ConsolidationMode::Auto if parameters.time_range().is_some() => ConsolidationMode::None,`),
    /// so a build without zenoh-c's unstable API, zenoh-c's own default
    /// (`zenoh-c/CMakeLists.txt` @
    /// `declare_cache_var(ZENOHC_BUILD_WITH_UNSTABLE_API FALSE BOOL "Enable unstable API feature")`),
    /// resolves AUTO to LATEST whatever the selector says, and one with it to NONE. Turned red by a
    /// build that reads the range where its original does not.
    #[test]
    fn auto_under_a_time_range_resolves_as_the_build_of_zenoh_c_does() {
        use wz_session_core::query_mode::ConsolidationMode;
        let named = consolidation_of(Z_CONSOLIDATION_MODE_AUTO).expect("a mode of the enum");
        let resolved = ConsolidationMode::resolve_auto(named, "_time=[now(-3s)..]");
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        assert_eq!(resolved, ConsolidationMode::Latest);
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        assert_eq!(resolved, ConsolidationMode::None);
        // With no range both builds resolve to LATEST (`ConsolidationMode::Auto => ConsolidationMode::Latest,`).
        assert_eq!(
            ConsolidationMode::resolve_auto(named, ""),
            ConsolidationMode::Latest
        );
    }

    /// A query whose call states no timeout takes the session's `queries_default_timeout`, and
    /// one that states a timeout keeps it (the CONTROL). Turned red by a get that leaves an
    /// unstated timeout to the engine's own constant.
    #[test]
    fn a_query_that_states_no_timeout_takes_the_sessions() {
        let stated = with_session_timeout(QueryOptions::default().with_timeout_ms(99), 1234);
        assert_eq!(
            stated.timeout_ms,
            QueryOptions::default().with_timeout_ms(99).timeout_ms,
            "CONTROL: a timeout the call states"
        );
        let unstated = with_session_timeout(QueryOptions::default(), 1234);
        assert_eq!(
            unstated.timeout_ms,
            QueryOptions::default().with_timeout_ms(1234).timeout_ms
        );
    }

    /// A get the engine took answers `Z_OK`, one that reached nobody among them; each refusal
    /// answers upstream's code for its cause: a token cancelled before the call
    /// `Z_EGENERIC`, a closed session `Z_ESESSION_CLOSED`, no room or a call the engine does not
    /// carry `Z_EUNAVAILABLE`. Turned red by a refusal answered `Z_OK`, or one answered another
    /// cause's code (`get_answer`).
    #[test]
    fn a_gets_answer_is_upstreams_code_for_what_the_engine_made_of_it() {
        use crate::result::{Z_EGENERIC, Z_EINVAL, Z_ESESSION_CLOSED};
        assert_eq!(get_answer(Ok(0)), Z_OK, "a get that reached nobody is over");
        assert_eq!(get_answer(Ok(3)), Z_OK);
        assert_eq!(get_answer(Err(Refusal::Cancelled)), Z_EGENERIC);
        assert_eq!(get_answer(Err(Refusal::Closed)), Z_ESESSION_CLOSED);
        for refused in [Refusal::TableFull, Refusal::NoRoom, Refusal::NotBuilt] {
            assert_eq!(get_answer(Err(refused)), Z_EUNAVAILABLE, "{refused:?}");
        }
        assert_eq!(
            get_answer(Err(Refusal::ExceedsCapacity)),
            Z_EINVAL,
            "no query to build"
        );
        assert_eq!(get_answer(Err(Refusal::GroupsPastBound)), Z_EGENERIC);
    }

    /// R3059 -- a query's value that is a chunk of shared memory stays a chunk: the options
    /// carry no bytes for it and the chunk rides beside them, so the fan-out can send its
    /// descriptor; a value of plain bytes is the other way round. The pair is what makes
    /// the first half mean something: a `get_options` that copied every value into the
    /// options would leave the chunk `None` for both.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    fn a_value_that_is_a_chunk_rides_beside_the_options_and_plain_bytes_ride_in_them() {
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::shm::*;

        let mut provider = z_owned_shm_provider_t::null_value();
        // SAFETY: a live local.
        assert_eq!(
            unsafe { z_shm_provider_default_new(&mut provider, 4096) },
            crate::result::Z_OK
        );
        let mut alloc: z_buf_layout_alloc_result_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live provider and a writable result.
        unsafe { z_shm_provider_alloc(&mut alloc, z_shm_provider_loan(&provider), 5) };
        assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
        // SAFETY: the status says the buffer is live.
        unsafe {
            std::ptr::copy_nonoverlapping(
                b"chunk".as_ptr(),
                z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
                5,
            )
        };
        let mut chunk_payload = z_owned_bytes_t::null_value();
        // SAFETY: both are live locals; the buffer is consumed.
        assert_eq!(
            unsafe {
                z_bytes_from_shm_mut(
                    &mut chunk_payload,
                    &mut alloc.buf as *mut z_owned_shm_mut_t as *mut z_moved_shm_mut_t,
                )
            },
            crate::result::Z_OK
        );

        let mut o: z_get_options_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live, writable local.
        unsafe { z_get_options_default(&mut o) };
        let mut moved = z_moved_bytes_t {
            _this: chunk_payload,
        };
        o.payload = &mut moved;
        // SAFETY: a live local whose other owned pointer fields are null.
        let (opts, carried, chunk) = unsafe { get_options(&mut o) };
        let opts = carried.lent(opts.expect("the defaults are values the enums name"));
        assert!(
            opts.payload.is_none(),
            "a chunk is not copied into the options"
        );
        assert_eq!(
            chunk.expect("the chunk rides beside the options").bytes(),
            b"chunk"
        );

        let mut plain = z_owned_bytes_t::null_value();
        // SAFETY: a live local.
        assert_eq!(
            unsafe { crate::bytes::z_bytes_copy_from_buf(&mut plain, b"plain".as_ptr(), 5) },
            crate::result::Z_OK
        );
        let mut moved = z_moved_bytes_t { _this: plain };
        o.payload = &mut moved;
        // SAFETY: as above.
        let (opts, carried, chunk) = unsafe { get_options(&mut o) };
        let opts = carried.lent(opts.expect("the defaults are values the enums name"));
        assert_eq!(opts.payload.as_deref(), Some(&b"plain"[..]));
        assert!(chunk.is_none(), "plain bytes are not a chunk");

        // SAFETY: dropped once.
        unsafe {
            z_shm_provider_drop(
                &mut provider as *mut z_owned_shm_provider_t as *mut z_moved_shm_provider_t,
            )
        };
    }

    /// A query's value of plain bytes from the threshold up leaves the options for the session's
    /// copy, as upstream's transport copies a query; one below the threshold, one whose kind the
    /// list does not name and one the session has no promotion for stay in the options; and a
    /// value that is a chunk already is sent as itself, the promotion not asked.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    fn a_large_query_value_is_copied_into_the_sessions_provider_as_the_configuration_says() {
        use wz_open_plan::session_defaults::{PromotedMessage, PromotedMessages, ShmPromotion};
        let queries = crate::shm::Promotion::ready_for_test(ShmPromotion {
            threshold: 64,
            messages: PromotedMessages::ALL,
        });
        let not_queries = crate::shm::Promotion::ready_for_test(ShmPromotion {
            threshold: 64,
            messages: PromotedMessages {
                put: true,
                query: false,
                reply: true,
            },
        });
        let valued = |len: usize| QueryOptions::default().with_payload(vec![5u8; len]);

        let (opts, value) = with_promoted_value(valued(128), None, |bytes| {
            queries.promote_bytes(PromotedMessage::Query, bytes)
        });
        assert!(
            opts.payload.is_none(),
            "a copied value is not carried in the options as well"
        );
        assert_eq!(
            value
                .expect("a value above the threshold is copied")
                .bytes(),
            &[5u8; 128][..]
        );

        let (opts, value) = with_promoted_value(valued(64), None, |bytes| {
            queries.promote_bytes(PromotedMessage::Query, bytes)
        });
        assert!(opts.payload.is_none());
        assert!(value.is_some(), "a value at the threshold is copied");

        let (opts, value) = with_promoted_value(valued(63), None, |bytes| {
            queries.promote_bytes(PromotedMessage::Query, bytes)
        });
        assert_eq!(opts.payload.as_deref(), Some(&[5u8; 63][..]));
        assert!(value.is_none(), "a value below the threshold goes as bytes");

        let (opts, value) = with_promoted_value(valued(128), None, |bytes| {
            not_queries.promote_bytes(PromotedMessage::Query, bytes)
        });
        assert_eq!(opts.payload.as_deref(), Some(&[5u8; 128][..]));
        assert!(
            value.is_none(),
            "a value whose kind the list does not name goes as bytes"
        );

        let (opts, value) = with_promoted_value(valued(128), None, |_| None);
        assert_eq!(opts.payload.as_deref(), Some(&[5u8; 128][..]));
        assert!(
            value.is_none(),
            "a session without a promotion copies nothing"
        );

        let chunk = queries
            .promote_bytes(PromotedMessage::Query, &[9u8; 128])
            .expect("a buffer to stand for a chunk");
        let mut asked = false;
        let (opts, value) =
            with_promoted_value(QueryOptions::default(), Some(chunk.clone()), |_| {
                asked = true;
                None
            });
        assert!(!asked, "a chunk is not offered for a copy");
        assert!(opts.payload.is_none());
        assert_eq!(value, Some(chunk), "a chunk is sent as itself");
    }

    /// R311y554 — `z_get_options_t.allowed_destination` reaches
    /// [`QueryOptions`], on every value.
    ///
    /// The pre-y554 behaviour was not "ignored": `QueryOptions`' own default is
    /// `Locality::Any`, so a caller who wrote REMOTE still got the in-process
    /// fan. A field that is dropped in the direction that RELAXES the request is
    /// worse than one that is dropped symmetrically, which is why the REMOTE row
    /// of this table is the load-bearing one.
    #[test]
    fn get_options_carry_the_callers_allowed_destination() {
        use wz_session_core::locality::Locality;
        for (c_value, expected) in [
            (crate::publisher::ZC_LOCALITY_ANY, Locality::Any),
            (
                crate::publisher::ZC_LOCALITY_SESSION_LOCAL,
                Locality::SessionLocal,
            ),
            (crate::publisher::ZC_LOCALITY_REMOTE, Locality::Remote),
        ] {
            let mut o: z_get_options_t = unsafe { std::mem::zeroed() };
            // SAFETY: a live, writable local.
            unsafe { z_get_options_default(&mut o) };
            o.allowed_destination = c_value;
            // SAFETY: a live local whose owned pointer fields are all null.
            let resolved = unsafe { get_options(&mut o) }
                .0
                .expect("values the enums name");
            assert_eq!(
                resolved.allowed_destination, expected,
                "z_get_options_t.allowed_destination = {c_value} -> {expected:?}",
            );
        }
    }

    /// R311y547 — the query VALUE's encoding reaches [`QueryOptions`].
    ///
    /// ## Why this is a unit test and not a foreign witness
    ///
    /// Stated rather than left to be inferred from its absence: no zenoh-pico
    /// example RENDERS the encoding of a query it received. `z_queryable.c`
    /// prints the query's keyexpr, parameters and value; the build-time patch
    /// this repo applies to it adds the source_info; neither reaches
    /// `z_query_encoding`, and pico's own `z_get_attachment` prints the
    /// encoding of a REPLY, which is the direction
    /// `a_wz_capi_c_queryable_reply_encoding_reaches_a_real_pico_as_it_does_on_libzenohc`
    /// witnesses foreign-side. So this half is proven where it can be proven —
    /// at the seam — and the wire leg is a NON-CLAIM, not an oversight.
    ///
    /// The seam is the load-bearing part regardless: `QueryOptions::encoding`
    /// collapses with `payload` into the `QueryMetadata::value` pair that
    /// `RequestQueryBuilder::query_value` puts on the wire (ext 0x03), and that
    /// path is already byte-pinned by its own tests.
    #[test]
    fn a_get_options_encoding_reaches_the_query_options() {
        let mut opts = z_get_options_t {
            target: crate::get::Z_QUERY_TARGET_BEST_MATCHING,
            consolidation: z_query_consolidation_t {
                mode: crate::get::Z_CONSOLIDATION_MODE_AUTO,
            },
            payload: std::ptr::null_mut(),
            encoding: std::ptr::null_mut(),
            congestion_control: crate::publisher::Z_CONGESTION_CONTROL_BLOCK,
            is_express: false,
            allowed_destination: crate::publisher::ZC_LOCALITY_ANY,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            accept_replies: ZC_REPLY_KEYEXPR_MATCHING_QUERY,
            priority: crate::publisher::Z_PRIORITY_DATA,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: std::ptr::null_mut(),
            attachment: std::ptr::null_mut(),
            timeout_ms: 0,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            cancellation_token: std::ptr::null_mut(),
        };
        // No encoding set: the slot stays empty, so the assertion below cannot
        // pass on a build that hard-codes one.
        // SAFETY: a live local.
        let bare = unsafe { get_options(&mut opts) }
            .0
            .expect("values the enums name");
        assert!(
            bare.encoding.is_none(),
            "an unset encoding must not synthesise one"
        );

        // `z_encoding_text_plain()` hands back a `'static` loaned view; the
        // moved wrapper the C side would build is the owned value at offset 0,
        // which is the same footprint.
        let mut owned = crate::abi::z_owned_encoding_t::null_value();
        // SAFETY: live locals, valid for the call.
        unsafe {
            crate::encoding::z_encoding_clone(&mut owned, crate::encoding::z_encoding_text_plain())
        };
        let mut moved = crate::abi::z_moved_encoding_t { _this: owned };
        opts.encoding = &mut moved as *mut crate::abi::z_moved_encoding_t;
        // SAFETY: a live local.
        let resolved = unsafe { get_options(&mut opts) }
            .0
            .expect("values the enums name");
        let carried = resolved
            .encoding
            .expect("a set encoding reaches QueryOptions");
        let hint = carried.view();
        // `text/plain` is zenoh wire id 4, so the packed word is `4 << 1`. The
        // NUMBER is asserted rather than the label, because the number is what
        // goes on the wire.
        assert_eq!(hint.packed_id, 8);
        assert_eq!(hint.schema, None);
    }

    /// R311y551 — the request-side QoS trio reaches [`QueryOptions`] AND the
    /// wire, end to end, from the zenoh-c option struct.
    ///
    /// This half ends at `QueryOptions.qos`, which is exactly where
    /// `wz-runtime-tokio`'s `query_options_qos_reaches_the_request_wire` picks
    /// it up (`QueryOptions` -> `query_metadata()` -> the Request bytes). The
    /// two meet at that field and nothing between the C struct and the wire is
    /// taken on trust; the split is because `query_metadata` is `pub(super)`
    /// and widening it to prove a test would be the tail wagging the ABI.
    ///
    /// The VALUES matter as much as the plumbing here. zenoh-c's
    /// `z_congestion_control_t` is INVERTED against zenoh-pico's (BLOCK is 0
    /// here, 1 there — R311y545 found that by measurement after shipping the
    /// pico values in this crate), so a mapping that read the sibling ABI's
    /// constant would produce a byte that is wrong in exactly the way no
    /// layout or link check can see.
    #[test]
    fn a_get_options_qos_trio_reaches_the_query_options_and_the_wire() {
        use wz_session_core::qos::{CongestionControl, Priority};

        let mut opts = z_get_options_t {
            target: crate::get::Z_QUERY_TARGET_BEST_MATCHING,
            consolidation: z_query_consolidation_t {
                mode: crate::get::Z_CONSOLIDATION_MODE_AUTO,
            },
            payload: std::ptr::null_mut(),
            encoding: std::ptr::null_mut(),
            // DROP, which is 1 in zenoh-c. Deliberately the value that is BLOCK
            // in zenoh-pico: a mapping cribbed from the sibling ABI inverts the
            // `nodrop` bit and this assertion is what catches it.
            congestion_control: crate::publisher::Z_CONGESTION_CONTROL_DROP,
            is_express: true,
            allowed_destination: crate::publisher::ZC_LOCALITY_ANY,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            accept_replies: ZC_REPLY_KEYEXPR_MATCHING_QUERY,
            // Z_PRIORITY_REAL_TIME = 1, distinct from the default (5) so an
            // implementation that ignored the field and kept the default would
            // fail rather than coincide.
            priority: 1,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: std::ptr::null_mut(),
            attachment: std::ptr::null_mut(),
            timeout_ms: 0,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            cancellation_token: std::ptr::null_mut(),
        };
        // SAFETY: a live local.
        let resolved = unsafe { get_options(&mut opts) }
            .0
            .expect("values the enums name");
        let qos = resolved.qos.expect("the QoS trio reaches QueryOptions");
        assert_eq!(qos.priority(), Priority::RealTime, "priority");
        assert_eq!(qos.congestion(), CongestionControl::Drop, "congestion");
        assert!(qos.is_express(), "express");

        // The DEFAULT options must ALSO populate the slot rather than leaving
        // it `None`: upstream's request-side default is BLOCK, which is NOT the
        // wire DEFAULT byte (DROP), so a default `z_get` legitimately carries a
        // QoS ext. Leaving it unset here would silently downgrade every default
        // query to Drop — the same class of defect as the inverted enum, one
        // layer up.
        // SAFETY: a live local.
        unsafe { z_get_options_default(&mut opts) };
        // SAFETY: a live local.
        let defaulted = unsafe { get_options(&mut opts) }
            .0
            .expect("values the enums name");
        let default_qos = defaulted
            .qos
            .expect("the options-default QoS reaches QueryOptions too");
        assert_eq!(default_qos.congestion(), CongestionControl::Block);
        assert_eq!(default_qos.priority(), Priority::Data);
        assert!(!default_qos.is_express());
    }

    /// A get and a querier asked with zenoh-c's default options ask at the zenoh preset's request
    /// default, which blocks, and so does the request default getter. The CONTROL is the push
    /// default, which drops. Turned red by a default door that writes DROP, or by one that no
    /// longer reads the preset's value.
    #[test]
    fn the_default_get_and_querier_options_ask_at_the_presets_request_qos() {
        use crate::publisher::{
            congestion_of, z_internal_congestion_control_default_push,
            z_internal_congestion_control_default_request,
        };
        use crate::querier::{z_querier_options_default, z_querier_options_t};
        use wz_session_core::qos::CongestionControl;

        let contract = Ok(CongestionControl::DEFAULT_REQUEST);
        assert_eq!(
            congestion_of(z_internal_congestion_control_default_push()),
            Ok(CongestionControl::Drop),
            "CONTROL: a put's default drops"
        );
        assert_eq!(
            congestion_of(z_internal_congestion_control_default_request()),
            contract
        );
        // SAFETY: each struct is zeroed, live and writable, and filled by its own door.
        let (get, querier) = unsafe {
            let mut get: z_get_options_t = std::mem::zeroed();
            z_get_options_default(&mut get);
            let mut querier: z_querier_options_t = std::mem::zeroed();
            z_querier_options_default(&mut querier);
            (get, querier)
        };
        assert_eq!(congestion_of(get.congestion_control), contract, "z_get");
        assert_eq!(
            congestion_of(querier.congestion_control),
            contract,
            "z_querier"
        );
    }

    /// The defaults are upstream's, and `timeout_ms` is 0 meaning "resolve the
    /// default" — not "never expire", which would leave a get that no peer
    /// answers hanging forever.
    #[test]
    fn the_get_options_default_matches_upstreams() {
        let mut opts = z_get_options_t {
            target: 99,
            consolidation: z_query_consolidation_t { mode: 99 },
            payload: std::ptr::null_mut(),
            encoding: std::ptr::null_mut(),
            congestion_control: 99,
            is_express: true,
            allowed_destination: 99,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            accept_replies: 99,
            priority: 99,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: std::ptr::null_mut(),
            attachment: std::ptr::null_mut(),
            timeout_ms: 99,
            // Non-null, so `z_get_options_default` writing the null back is a
            // real observation rather than a value that was already there.
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            cancellation_token: core::ptr::without_provenance_mut::<
                crate::cancellation::z_moved_cancellation_token_t,
            >(99),
        };
        // SAFETY: `opts` is a live local.
        unsafe { z_get_options_default(&mut opts) };
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        assert!(opts.cancellation_token.is_null());
        assert_eq!(opts.target, Z_QUERY_TARGET_BEST_MATCHING);
        assert_eq!(opts.consolidation.mode, Z_CONSOLIDATION_MODE_AUTO);
        assert_eq!(opts.timeout_ms, 0);
        assert!(!opts.is_express);
        // SAFETY: no pointers.
        assert_eq!(unsafe { z_query_target_default() }, opts.target);
    }

    /// AUTO is NEGATIVE (-1), which is the detail an unsigned field or a
    /// zero-default would silently get wrong: it would land on
    /// `Z_CONSOLIDATION_MODE_NONE` and disable consolidation rather than
    /// resolving it. With the unstable API it names nothing, for the session to resolve; without
    /// it, it is LATEST, which zenoh's session resolves it to there.
    #[test]
    fn auto_consolidation_is_negative_and_named_as_the_build_resolves_it() {
        assert_eq!(Z_CONSOLIDATION_MODE_AUTO, -1);
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        assert_eq!(consolidation_of(Z_CONSOLIDATION_MODE_AUTO), Ok(None));
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        assert_eq!(
            consolidation_of(Z_CONSOLIDATION_MODE_AUTO),
            Ok(Some(wz_session_core::query_mode::ConsolidationMode::Latest))
        );
        assert!(matches!(consolidation_of(0), Ok(Some(_))));
        assert_eq!(query_target_of(Z_QUERY_TARGET_BEST_MATCHING), Ok(None));
        assert!(matches!(query_target_of(2), Ok(Some(_))));
    }

    /// A target, a consolidation, a priority, a congestion control or a destination zenoh-c's
    /// enum does not name is refused, `Z_EINVAL`, by the body a get's and a querier's options
    /// are read through; the CONTROL is the defaults, which are read. Turned red by a field read
    /// through a conversion that takes every value.
    #[test]
    fn a_gets_options_outside_their_enums_are_refused() {
        assert_eq!(query_target_of(3), Err(Z_EINVAL));
        assert_eq!(query_target_of(-1), Err(Z_EINVAL));
        assert_eq!(consolidation_of(3), Err(Z_EINVAL));
        assert_eq!(consolidation_of(-2), Err(Z_EINVAL));
        let read = |change: &dyn Fn(&mut z_get_options_t)| {
            // SAFETY: a live, writable local whose owned fields the default leaves null.
            let mut o: z_get_options_t = unsafe { std::mem::zeroed() };
            // SAFETY: as above.
            unsafe { z_get_options_default(&mut o) };
            change(&mut o);
            // SAFETY: as above.
            unsafe { get_options(&mut o) }.0.map(|_| ())
        };
        assert_eq!(read(&|_| ()), Ok(()), "CONTROL: the defaults");
        assert_eq!(read(&|o| o.target = 3), Err(Z_EINVAL), "target");
        assert_eq!(
            read(&|o| o.consolidation.mode = 3),
            Err(Z_EINVAL),
            "consolidation"
        );
        assert_eq!(read(&|o| o.priority = 0), Err(Z_EINVAL), "priority");
        assert_eq!(read(&|o| o.priority = 8), Err(Z_EINVAL), "priority");
        assert_eq!(
            read(&|o| o.congestion_control = 7),
            Err(Z_EINVAL),
            "congestion control"
        );
        assert_eq!(
            read(&|o| o.allowed_destination = 3),
            Err(Z_EINVAL),
            "destination"
        );
    }

    /// A reply whose Response names `responder` in its responder extension and whose sample
    /// names `source` as its source.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    struct Answered {
        kind: ReplyKind,
        responder: Option<(&'static [u8], u32)>,
        source: Option<wz_session_core::sample::SourceInfo>,
    }

    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    impl Answered {
        fn record(&self) -> ReplyRef<'_> {
            ReplyRef {
                responder: self.responder,
                source_info: self
                    .source
                    .as_ref()
                    .map(wz_session_core::sample::SourceInfo::view),
                ..ReplyRef::new(1, "demo/answered", self.kind, b"v")
            }
        }
    }

    /// What `z_reply_replier_id` answers for `marshal`: whether it named one, and the id it
    /// left, which starts as a pattern no reply names.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    fn replier_answer(marshal: &ReplyMarshal) -> (bool, [u8; 16], u32) {
        let mut out = crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t { id: [0xa5; 16] },
            eid: 0xa5a5,
        };
        let at = marshal as *const ReplyMarshal as *const z_loaned_reply_t;
        // SAFETY: a bound marshal, as a callback is lent it, and a writable id.
        let named = unsafe { z_reply_replier_id(at, &mut out) };
        (named, out.zid.id, out.eid)
    }

    /// The replier is the node and entity the Response's responder extension names, not the
    /// source of the reply's sample, for an Ok reply and an Err alike; a kept copy names the
    /// same one; a Response that names none has none, whatever its sample's source, and the id
    /// is left as it was. Turned red by a door that answers the sample's source info
    /// (`z_reply_replier_id`), by a marshal that does not read the view's responder
    /// (`ReplyMarshal::lending`), or by a copy that drops it (`ReplyMarshal::deep_copy`).
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_replier_is_the_responder_the_response_names_not_the_sample_source() {
        let mut zid = [0u8; 16];
        zid[0] = 0x11;
        zid[1] = 0x22;
        let source = || {
            Some(wz_session_core::sample::SourceInfo::new(
                &[0x99, 0x88],
                3,
                1,
            ))
        };
        for kind in [ReplyKind::Put, ReplyKind::Err] {
            let routed = Answered {
                kind,
                responder: Some((&[0x11, 0x22][..], 7)),
                source: source(),
            };
            let mut marshal = lent_marshal(&routed.record());
            marshal.bind();
            assert_eq!(replier_answer(&marshal), (true, zid, 7), "{kind:?}");
            let mut kept = marshal.deep_copy().expect("room for the copy");
            drop(marshal);
            kept.bind();
            assert_eq!(replier_answer(&kept), (true, zid, 7), "a kept {kind:?}");
        }
        let anonymous = Answered {
            kind: ReplyKind::Put,
            responder: None,
            source: source(),
        };
        let mut marshal = lent_marshal(&anonymous.record());
        marshal.bind();
        assert_eq!(
            replier_answer(&marshal),
            (false, [0xa5; 16], 0xa5a5),
            "no replier, and the id left as it was"
        );
    }

    /// The marshal of `view`, which the test keeps for longer than it.
    fn lent_marshal(view: &ReplyRef<'_>) -> ReplyMarshal {
        // SAFETY: each caller's record borrows what outlives the marshal it asks for.
        unsafe { ReplyMarshal::lending(view) }.expect("a reply in one slice")
    }

    /// A reply whose timestamp lies only as parts, carrying `encoding` on the arm its kind is.
    fn parts_reply(
        kind: ReplyKind,
        encoding: Option<(u32, Option<&'static [u8]>)>,
    ) -> ReplyRef<'static> {
        ReplyRef {
            encoding: encoding
                .map(|(id, schema)| (id, schema.map(wz_session_core::byte_run::ReplyRun::of))),
            timestamp: Some(wz_session_core::reply_stage::TimestampParts {
                time: 0x99,
                zid: &[0x05, 0x06],
            }),
            ..ReplyRef::new(1, "demo/r", kind, b"body")
        }
    }

    /// The wire id of `text/plain`, what a reply's encoding names.
    fn text_plain() -> u32 {
        wz_codecs::encoding_ids::lookup_id(b"text/plain")
            .map(|id| id as u32)
            .expect("text/plain is in the table")
    }

    /// A Put reply's encoding and its timestamp, held only as parts, ride its sample, and its
    /// error arm reads the default encoding.
    #[test]
    fn a_put_replys_encoding_and_timestamp_ride_its_sample() {
        let view = parts_reply(ReplyKind::Put, Some((text_plain(), Some(&b"utf8"[..]))));
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        let reply = &marshal as *const ReplyMarshal as *const z_loaned_reply_t;
        // SAFETY: `reply` aims at a live, bound marshal on this frame.
        unsafe {
            let sample = z_reply_ok(reply);
            assert!(!sample.is_null());
            let label = crate::encoding::encoding_label(crate::sample::z_sample_encoding(sample));
            assert_eq!(label.as_deref(), Some("text/plain;utf8"));
            let stamp = crate::sample::z_sample_timestamp(sample);
            assert!(!stamp.is_null(), "the timestamp it holds as parts");
            let stamp = *stamp;
            assert_eq!(stamp._time, 0x99);
            assert_eq!(stamp._id[..3], [0x05, 0x06, 0]);
        }
        assert_eq!(marshal.err_encoding, crate::encoding::default_encoding());
    }

    /// An Err reply's encoding is its error's, and its sample reads the default.
    #[test]
    fn an_err_replys_encoding_is_its_errors() {
        let view = parts_reply(ReplyKind::Err, Some((text_plain(), Some(&b"utf8"[..]))));
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        assert_eq!(
            wz_session_core::encoding_hint::hint_to_string_in(
                &marshal.err_encoding,
                wz_session_core::encoding_hint::EncodingDialect::ZenohC,
            ),
            "text/plain;utf8"
        );
        let reply = &marshal as *const ReplyMarshal as *const z_loaned_reply_t;
        // SAFETY: as above; the sample half is there for an Err, inert.
        let label = unsafe {
            crate::encoding::encoding_label(crate::sample::z_sample_encoding(
                marshal.sample.as_loaned(),
            ))
        };
        assert_eq!(label.as_deref(), Some("zenoh/bytes"));
        // SAFETY: as above.
        assert!(
            unsafe { z_reply_ok(reply) }.is_null(),
            "an Err has no sample"
        );
    }

    /// Every accessor answers a NULL reply without dereferencing it, and a
    /// gravestone reads as NOT ok — the order `z_get.c` relies on.
    #[test]
    fn the_reply_accessors_answer_null_without_dereferencing_it() {
        // SAFETY: passing NULL is exactly what these guards exist for.
        unsafe {
            assert!(!z_reply_is_ok(std::ptr::null()));
            assert!(z_reply_ok(std::ptr::null()).is_null());
            assert!(z_reply_err(std::ptr::null()).is_null());
            assert!(z_reply_loan(std::ptr::null()).is_null());
            assert!(!z_internal_reply_check(std::ptr::null()));
            z_reply_drop(std::ptr::null_mut());
        }
    }
}
