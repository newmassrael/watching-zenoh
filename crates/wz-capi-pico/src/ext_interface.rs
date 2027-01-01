// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_interface_*`: what the doors of the additional features ask of the core beyond the
//! pico ABI, as a versioned C interface.
//!
//! The additional features are the end-to-end protection, the reception supervision, the instance
//! key, the replay cache and the message catalog. Their doors are layered over the core: a door
//! names the core through the pico ABI's public functions and types and through this module, and
//! the core names none of them (`scripts/lib/layer_direction_gate.py` holds both). So the features
//! can be built as a library of their own, which calls this interface through C as the doors call
//! it through Rust here.
//!
//! # The shape of every door here
//!
//! - A session and a payload cross as the pico ABI's loans: the core made them and frees them.
//! - What the core answers is written into storage the caller supplies; a struct the caller
//!   supplies states its own size in its first field, so a caller and a core of different minor
//!   versions agree on what was written.
//! - Nothing allocated on one side is freed on the other, and no Rust type crosses.
//!
//! # Versions
//!
//! `zext_interface_version` answers a major and a minor number. The major moves when a door or a
//! field changes meaning or goes; the minor when one is added, a field always at the end of its
//! struct. A library written against major M and minor N runs over a core of major M and minor N
//! or later.
//!
//! The major version is also the name of a function the core exports, `zext_interface_major_3`
//! for major 2. The doors of the additional features call it, so a library of them built apart
//! from the core (`docs/capi-pico-additional-library.md`) names it among its imports, and the
//! system's loader refuses to load that library over a core of another major version before any
//! door runs. A minor version adds functions, which that library imports by name too, so a core
//! older than its minor version is refused the same way. `zext_additional_interface` asks both
//! at run time.

use core::ffi::c_void;
#[cfg(feature = "replay-cache")]
use core::mem::align_of;
use core::mem::size_of;
#[cfg(feature = "replay-cache")]
use core::ptr::addr_of_mut;
#[cfg(feature = "replay-cache")]
use core::sync::atomic::{AtomicU32, Ordering};

use crate::abi::z_loaned_bytes_t;
use crate::bytes::bytes_ref;
use crate::ffi::{guarded, InCallback};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
#[cfg(wz_session_facts)]
use crate::session::{session_handle, z_loaned_session_t};
use crate::sized::{sized_out, Out};
#[cfg(feature = "query")]
use wz_session_core::limit_binding::Quota;

pub use crate::interface_version::{
    zext_interface_call_role_t, ZEXT_INTERFACE_CALL_ASIDE, ZEXT_INTERFACE_CALL_PROGRAM,
    ZEXT_INTERFACE_CALL_STEP, ZEXT_INTERFACE_MAJOR, ZEXT_INTERFACE_MINOR,
};

/// What `replay_reply_shape` of the session facts says.
pub type zext_replay_shape_kind_t = u8;
/// `replay_reply_shape` of the session facts: one reply per frame, as it was sent.
pub const ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE: zext_replay_shape_kind_t = 0;
/// `replay_reply_shape` of the session facts: each frame as the pieces of its segment profile.
pub const ZEXT_REPLAY_SHAPE_SEGMENTED: zext_replay_shape_kind_t = 1;
/// What `replay_live_before_answer` of the session facts says.
pub type zext_replay_live_t = u8;
/// `replay_live_before_answer` of the session facts: a live sample is handed on as it arrives.
pub const ZEXT_REPLAY_LIVE_DELIVER: zext_replay_live_t = 0;
/// `replay_live_before_answer` of the session facts: live samples wait for the first round.
pub const ZEXT_REPLAY_LIVE_HOLD_BACK: zext_replay_live_t = 1;

/// The version of this interface. 16 bytes on a 64-bit target, 8 on a 32-bit one.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_interface_version_t {
    /// In: the size of this struct as the caller was compiled with it. Out: the bytes written.
    pub struct_size: usize,
    pub major: u16,
    pub minor: u16,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 4],
}

/// What the core says of a session that a door of the additional features reads: the numbers, then
/// the flags, each of which says what the session can do, its policy and the build together. 40 bytes
/// on a 64-bit target, 24 on a 32-bit one.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_session_facts_t {
    /// In: the size of this struct as the caller was compiled with it. Out: the bytes written.
    pub struct_size: usize,
    /// How many queries one querier of the session may have in flight at once, 0 for no bound.
    pub querier_max_pending_queries: usize,
    /// How many frames one instance's ring of a replay cache made on the session may keep
    /// (`REPLAY_DEPTH_MAX`), 0 for no bound.
    pub replay_depth_max: usize,
    /// Whether the session has been closed.
    pub closed: bool,
    /// The session's `replay-reply-shape`: `ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE` or `_SEGMENTED`.
    pub replay_reply_shape: zext_replay_shape_kind_t,
    /// The session's `replay-serve-holds-sends`.
    pub replay_serve_holds_sends: bool,
    /// The session's `replay-live-before-answer`: `ZEXT_REPLAY_LIVE_DELIVER` or `_HOLD_BACK`.
    pub replay_live_before_answer: zext_replay_live_t,
    /// Whether a get the session asks may be addressed to one node (`zext_get`'s destination): the
    /// session's `targeted-query` is on, in a build whose domain of it holds on.
    pub targeted_query: bool,
    /// Whether a put the session makes may be addressed to one node (`zext_put`'s destination):
    /// its `targeted-publication` is on. Written in a build with a transfer endpoint, the door that
    /// reads it, and off in one without.
    pub targeted_publication: bool,
    /// Whether an entity or a call of the session may state a set of its links
    /// (`zext_link_set_t`): its `entity-link-restriction` is on, in a build with `switch-doors`.
    pub entity_link_restriction: bool,
    /// Whether a put of the session may state a retry (`zext_retry_t`): its
    /// `publisher-admission-retry` is on, in a build whose engine carries a retry out. A build that
    /// carries none may still have the policy on.
    pub publisher_admission_retry: bool,
    /// Whether the session's engine carries the node at the far end of the link each sample came
    /// over, which `zext_sample_get_link_peer` answers. Written in a build with a transfer endpoint
    /// and the link peer's doors, off in any other.
    pub link_peer_carried: bool,
    /// Zero: the struct's end, held to its alignment with no padding the compiler adds.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
}

/// Whether the session facts are read by a transfer endpoint's binding, the door that asks
/// `targeted_publication` and `link_peer_carried`: a build without it writes both off, and keeps
/// no read of either. The core alone writes them as the one library does, since the binding of
/// the two is the doors' library's, which reads them here.
#[cfg(wz_session_facts)]
const BINDING_READS: bool = cfg!(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
));

/// Whether the engine carries a sample's link peer, as the session facts say it.
#[cfg(all(wz_session_facts, feature = "link-peer"))]
const LINK_PEER_CARRIED: bool = BINDING_READS && crate::link_peer::CARRIED;
#[cfg(all(wz_session_facts, not(feature = "link-peer")))]
const LINK_PEER_CARRIED: bool = false;

/// Whether the build limits an entity or a call to a set of the session's links.
#[cfg(wz_session_facts)]
const LINK_SETS_CARRIED: bool = cfg!(feature = "switch-doors");

/// Whether the build's engine carries out the retry a put states.
#[cfg(all(wz_session_facts, feature = "publish-retry"))]
const RETRY_CARRIED: bool = wz_capi_coop::CARRIES_ADMISSION_RETRY;
#[cfg(all(wz_session_facts, not(feature = "publish-retry")))]
const RETRY_CARRIED: bool = false;

// The layout `zext_spi.h` declares, with no padding, on every target.
const _: () = {
    use core::mem::offset_of;
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_session_facts_t, struct_size) == 0);
    assert!(offset_of!(zext_session_facts_t, querier_max_pending_queries) == WORD);
    assert!(offset_of!(zext_session_facts_t, replay_depth_max) == 2 * WORD);
    assert!(offset_of!(zext_session_facts_t, closed) == 3 * WORD);
    assert!(offset_of!(zext_session_facts_t, replay_reply_shape) == 3 * WORD + 1);
    assert!(offset_of!(zext_session_facts_t, replay_serve_holds_sends) == 3 * WORD + 2);
    assert!(offset_of!(zext_session_facts_t, replay_live_before_answer) == 3 * WORD + 3);
    assert!(offset_of!(zext_session_facts_t, targeted_query) == 3 * WORD + 4);
    assert!(offset_of!(zext_session_facts_t, targeted_publication) == 3 * WORD + 5);
    assert!(offset_of!(zext_session_facts_t, entity_link_restriction) == 3 * WORD + 6);
    assert!(offset_of!(zext_session_facts_t, publisher_admission_retry) == 3 * WORD + 7);
    assert!(offset_of!(zext_session_facts_t, link_peer_carried) == 3 * WORD + 8);
    assert!(offset_of!(zext_session_facts_t, reserved) == 3 * WORD + 9);
    assert!(size_of::<zext_session_facts_t>() == 4 * WORD + 8);
};

/// What the core says of the process's runtime that a door of the additional features reads: the
/// rows its limits lend each machine the door makes, under the build's values. 56 bytes on a 64-bit
/// target, 28 on a 32-bit one.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_runtime_facts_t {
    /// In: the size of this struct as the caller was compiled with it. Out: the bytes written.
    pub struct_size: usize,
    /// How many messages one message catalog may declare (`MESSAGE_CATALOG_ENTRIES`).
    pub message_catalog_entries: usize,
    /// How many streams one reception supervisor may hold (`E2E_SUPERVISED_STREAMS`).
    pub e2e_supervised_streams: usize,
    /// How many sender slots one receiving judge may keep (`E2E_SENDER_SLOTS`).
    pub e2e_sender_slots: usize,
    /// How many key fields one instance keyer may name (`INSTANCE_KEY_FIELDS`).
    pub instance_key_fields: usize,
    /// How many instances one instance keyer may tell apart (`INSTANCES_PER_MESSAGE`).
    pub instances_per_message: usize,
    /// The deepest replay one message of a message catalog may state (`CATALOG_REPLAY_DEPTH_MAX`).
    pub catalog_replay_depth_max: usize,
}

/// `quota` as a count of this interface, whose fields write no bound as `0`: the number, or `0`
/// for none. A quota of `0`, which admits nothing, has no count of its own here; no open of this
/// ABI holds a session to it, for a document that states a bound as `0` is refused and the build
/// reads its `0` as no bound.
#[cfg(feature = "query")]
fn count_of_quota(quota: Quota) -> usize {
    quota.most().unwrap_or(0)
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
sized_out!(unsafe zext_interface_version_t);
// SAFETY: as above.
sized_out!(unsafe zext_runtime_facts_t);
// SAFETY: as above.
#[cfg(wz_session_facts)]
sized_out!(unsafe zext_session_facts_t);

/// Whether the session `session` loans may declare the histories the doors of the replay cache
/// make: `ZEXT_ERR_BEHAVIOUR_UNNAMED` for a session opened without them, `Z_OK` for any other,
/// for a loan the door refuses itself, and in a build with no open that names behaviours.
///
/// # Safety
/// `session` is null or a live loaned session.
#[cfg(feature = "replay-cache")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_admits_histories(
    session: *const crate::session::z_loaned_session_t,
) -> ZResult {
    guarded(|| {
        #[cfg(feature = "open-named")]
        if crate::behaviours::withheld(session, crate::behaviours::HISTORIES) {
            return crate::result::ZEXT_ERR_BEHAVIOUR_UNNAMED;
        }
        let _ = session;
        Z_OK
    })
}

/// [`zext_interface_admits_histories`] for the transfers of an endpoint bound to the session.
///
/// # Safety
/// `session` is null or a live loaned session.
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_admits_bindings(
    session: *const crate::session::z_loaned_session_t,
) -> ZResult {
    guarded(|| {
        #[cfg(feature = "open-named")]
        if crate::behaviours::withheld(session, crate::behaviours::TRANSFERS) {
            return crate::result::ZEXT_ERR_BEHAVIOUR_UNNAMED;
        }
        let _ = session;
        Z_OK
    })
}

/// [`zext_interface_admits_histories`] for the transfers put on `publisher`. Inside a callback of
/// a link, where the session cannot be read, the code every door that cannot wait answers there.
///
/// # Safety
/// `publisher` is null or a live loaned publisher.
#[cfg(feature = "transfer-sender")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_admits_transfers(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
) -> ZResult {
    guarded(|| {
        #[cfg(feature = "open-named")]
        if let Some(code) =
            crate::behaviours::publisher_refused(publisher, crate::behaviours::TRANSFERS)
        {
            return code;
        }
        let _ = publisher;
        Z_OK
    })
}

/// Write the version of this interface into `out`, whose `struct_size` the caller has set.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`; `Z_EINVAL` when `struct_size` is short of
/// the struct's base, and nothing is written.
///
/// # Safety
/// `out` is null or valid and writable for `struct_size` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_interface_version(out: *mut zext_interface_version_t) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(refused) => return refused,
        };
        out.put(&zext_interface_version_t {
            struct_size: size_of::<zext_interface_version_t>(),
            major: ZEXT_INTERFACE_MAJOR,
            minor: ZEXT_INTERFACE_MINOR,
            reserved: [0; core::mem::size_of::<usize>() - 4],
        });
        Z_OK
    })
}

/// The major version of this interface, exported under a name that carries it: a library that calls
/// it cannot be loaded over a core of another major version, whose function has another name.
#[no_mangle]
pub extern "C" fn zext_interface_major_3() -> u16 {
    ZEXT_INTERFACE_MAJOR
}

/// Write what the core says of `session` into `out`, whose `struct_size` the caller has set. A
/// closed session is answered too, with `closed` true. In a build with the requesting end of a
/// query, which every door that reads it has.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, a null session or the gravestone; `Z_EINVAL`
/// when `struct_size` is short of the struct's base. Nothing is written on a refusal.
///
/// # Safety
/// `session` is null or a loaned session of this library; `out` is null or valid and writable for
/// `struct_size` bytes.
#[cfg(wz_session_facts)]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_session_facts(
    session: *const z_loaned_session_t,
    out: *mut zext_session_facts_t,
) -> ZResult {
    use wz_session_core::policy::{ReplayLiveBeforeAnswer, ReplayReplyShape};

    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(refused) => return refused,
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        let policy = &handle.ext.policy;
        out.put(&zext_session_facts_t {
            struct_size: size_of::<zext_session_facts_t>(),
            #[cfg(feature = "query")]
            querier_max_pending_queries: count_of_quota(
                handle.ext.limits.querier_max_pending_queries,
            ),
            // No querier is declared, and no replay cache asks, in a build without queries.
            #[cfg(not(feature = "query"))]
            querier_max_pending_queries: 0,
            #[cfg(feature = "query")]
            replay_depth_max: count_of_quota(handle.ext.limits.replay_depth_max),
            #[cfg(not(feature = "query"))]
            replay_depth_max: 0,
            closed: handle.drive.is_closed(),
            replay_reply_shape: match policy.replay_reply_shape() {
                ReplayReplyShape::FramePerSample => ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE,
                ReplayReplyShape::Segmented => ZEXT_REPLAY_SHAPE_SEGMENTED,
            },
            replay_serve_holds_sends: policy.replay_serve_holds_sends(),
            replay_live_before_answer: match policy.replay_live_before_answer() {
                ReplayLiveBeforeAnswer::Deliver => ZEXT_REPLAY_LIVE_DELIVER,
                ReplayLiveBeforeAnswer::HoldBack => ZEXT_REPLAY_LIVE_HOLD_BACK,
            },
            #[cfg(feature = "query")]
            targeted_query: crate::get_to_peer::targeted_by(policy),
            // No get is asked in a build without queries.
            #[cfg(not(feature = "query"))]
            targeted_query: false,
            targeted_publication: BINDING_READS && policy.targeted_publication(),
            entity_link_restriction: LINK_SETS_CARRIED && policy.entity_link_restriction(),
            publisher_admission_retry: RETRY_CARRIED && policy.publisher_admission_retry(),
            link_peer_carried: LINK_PEER_CARRIED,
            reserved: [0; core::mem::size_of::<usize>() - 1],
        });
        Z_OK
    })
}

/// Write what the core says of the process's runtime into `out`, whose `struct_size` the caller has
/// set. A door asks it when it makes a machine, so the process's limits are taken from then on: the
/// door that states them (`zext_runtime_limits_apply_document`) refuses a statement after it.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`; `Z_EINVAL` when `struct_size` is short of
/// the struct's base. Nothing is written, and nothing taken, on a refusal.
///
/// # Safety
/// `out` is null or valid and writable for `struct_size` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_interface_runtime_facts(out: *mut zext_runtime_facts_t) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(refused) => return refused,
        };
        let rows = wz_session_core::process_limits::taken_rows();
        out.put(&zext_runtime_facts_t {
            struct_size: size_of::<zext_runtime_facts_t>(),
            message_catalog_entries: rows.message_catalog_entries,
            e2e_supervised_streams: rows.e2e_supervised_streams,
            e2e_sender_slots: rows.e2e_sender_slots(),
            instance_key_fields: rows.instance_key_fields(),
            instances_per_message: rows.instances_per_message(),
            catalog_replay_depth_max: rows.catalog_replay_depth_max,
        });
        Z_OK
    })
}

/// Declare `queryable` on `keyexpr`, answered by `callback`, as `z_declare_queryable` declares one,
/// but as a history cache's (a replay publisher's): its row is one the session's open kept for
/// caches (`MAX_HISTORY_QUERYABLES`) while the session's share of them has one, and otherwise one
/// of `MAX_QUERYABLES`, as an application's queryable takes. A door built apart from the core
/// reaches the engine's mark only through this. In a build with the replay cache, which every door
/// that calls it has.
///
/// Returns what `z_declare_queryable` returns, and consumes `callback` on every path as it does.
///
/// # Safety
/// `z_declare_queryable`'s: `session` is null or a loaned session of this library, `queryable`
/// null or writable, `keyexpr` null or a loaned key expression, `callback` null or a moved query
/// closure, `options` null or a queryable's options.
#[cfg(feature = "replay-cache")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_declare_history_queryable(
    session: *const z_loaned_session_t,
    queryable: *mut crate::query::z_owned_queryable_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut crate::query::z_moved_closure_query_t,
    options: *const crate::query::z_queryable_options_t,
) -> ZResult {
    guarded(|| {
        crate::query::declare_history_queryable(session, queryable, keyexpr, callback, options)
    })
}

/// What a `zext_after_answer_t` waits for (`ZEXT_AFTER_ANSWER_*`).
#[cfg(feature = "replay-cache")]
pub type zext_after_answer_awaits_t = u32;
/// `awaits` of `zext_after_answer_t`: the end of the answer, its final gone.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_OVER: zext_after_answer_awaits_t = wz_capi_port::Awaited::Over as u32;
/// `awaits` of `zext_after_answer_t`: room to go on with an answer, once a reply of it was refused
/// for want of it.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_ROOM: zext_after_answer_awaits_t = wz_capi_port::Awaited::Room as u32;
/// `awaits` of `zext_after_answer_t`: the end of an answer left short, whose requester is told
/// an error before the final.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_OVER_SHORT: zext_after_answer_awaits_t =
    wz_capi_port::Awaited::OverShort as u32;
/// Added to an end of an answer in `awaits` of `zext_after_answer_t`: the run puts what waited for
/// that end, and comes again for a put a link had no room for.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_PUTS: zext_after_answer_awaits_t = wz_capi_port::PUTS;
/// Set by the library in `awaits` of `zext_after_answer_t` as it runs an end of an answer, where no
/// final left behind the whole of it, and cleared where one did.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_CUT: zext_after_answer_awaits_t = wz_capi_port::CUT;
/// Added to an end of an answer with `ZEXT_AFTER_ANSWER_PUTS`: the struct is a
/// `zext_after_answer_link_t`, which stands for the link the query came by.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_LINK: zext_after_answer_awaits_t = wz_capi_port::LINK;
/// Set by the library in `awaits` of a struct with `ZEXT_AFTER_ANSWER_LINK` once the answer is over.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_ENDED: zext_after_answer_awaits_t = wz_capi_port::ENDED;

/// `awaits` of a `zext_after_answer_link_t` that waits for nothing: the call is a put of its
/// `publisher` left to the structs that stand for links (`ZEXT_AFTER_ANSWER_LINK`).
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_LEFT: zext_after_answer_awaits_t = wz_capi_port::LEFT;
/// `awaits` of a `zext_after_answer_link_t` that waits for nothing: the call asks for one more run of
/// the struct in its `context` (`ZEXT_AFTER_ANSWER_LINK`).
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_AGAIN: zext_after_answer_awaits_t = wz_capi_port::AGAIN;
/// `awaits` of a `zext_after_answer_t` that waits for nothing: the call exchanges the query its
/// `context` names with the one its kept query names for its keeper.
#[cfg(feature = "replay-cache")]
pub const ZEXT_AFTER_ANSWER_LINE: zext_after_answer_awaits_t = wz_capi_port::LINE;

/// What runs once an answer is over, and what of it the library keeps while it waits
/// (`zext_after_answer_t`): the caller sets `run`, `context` and `awaits` and zeroes the rest.
#[cfg(feature = "replay-cache")]
#[repr(C)]
pub struct zext_after_answer_t {
    /// Called with `context` once for each answer waited for.
    pub run: Option<unsafe extern "C" fn(context: *mut c_void)>,
    pub context: *mut c_void,
    /// Zero, then the library's: the next that waits.
    pub next: *mut c_void,
    /// Zero, then the library's: the queries it waits for, a bit each.
    pub waits: u32,
    /// What it waits for, a `ZEXT_AFTER_ANSWER_*`, an end of the answer with
    /// `ZEXT_AFTER_ANSWER_PUTS` added or not. The library sets and clears
    /// `ZEXT_AFTER_ANSWER_CUT` in it as it runs an end.
    pub awaits: zext_after_answer_awaits_t,
}

/// What stands for the link a query came by (`zext_after_answer_link_t`): the caller sets `after` with
/// `ZEXT_AFTER_ANSWER_LINK` in its `awaits` and `publisher`, and zeroes the rest.
#[cfg(feature = "replay-cache")]
#[repr(C)]
pub struct zext_after_answer_link_t {
    pub after: zext_after_answer_t,
    /// The publisher whose puts left to the struct pass the link over, declared on the query's session.
    pub publisher: *const crate::pubsub::z_loaned_publisher_t,
    /// Written by the library as it takes the struct: the link, by a number of its own, which another
    /// link never has in that session, one at the same address after it among them. Of a put
    /// (`ZEXT_AFTER_ANSWER_LEFT`), its number, set by the caller.
    pub link: u64,
    /// Of a put, null or its `zext_send_report_t`; else zero, then the library's: the thread its run
    /// is on.
    pub report_or_thread: *mut c_void,
    /// Zero, then the library's: its run under way.
    pub run_of: *mut c_void,
    /// Zero, then the library's: the write filter of its publisher.
    pub filter: u32,
    /// Zero, then the library's: its link's place among the session's.
    pub place: u32,
    /// Zero, then the library's.
    pub state: u32,
    /// Zero, then the library's: the id of the query.
    pub request: u32,
    /// The number of the first put that passes the link over, zero for none: the caller's alone, written
    /// by an atomic store.
    pub passes_from: u32,
    /// How many of the values kept for the link go there no more, which the caller says before it lets go of
    /// the struct: each counts once in `messages_lost_this_life` of the link, in however many puts it was
    /// to go.
    pub gives_up: u32,
}

// The struct a program lends is the engine's node.
#[cfg(feature = "replay-cache")]
const _: () = {
    use wz_capi_port::AfterAnswer;
    assert!(size_of::<zext_after_answer_t>() == size_of::<AfterAnswer>());
    assert!(align_of::<zext_after_answer_t>() == align_of::<AfterAnswer>());
    assert!(size_of::<zext_after_answer_link_t>() == size_of::<wz_capi_port::AfterLink>());
    assert!(align_of::<zext_after_answer_link_t>() == align_of::<wz_capi_port::AfterLink>());
    assert!(ZEXT_AFTER_ANSWER_LINK == wz_capi_port::LINK);
    let [publisher, link, report_or_thread, run_of, filter, place, state, request, passes_from, gives_up] =
        wz_capi_port::AfterLink::OFFSETS;
    assert!(core::mem::offset_of!(zext_after_answer_link_t, publisher) == publisher);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, link) == link);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, report_or_thread) == report_or_thread);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, run_of) == run_of);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, filter) == filter);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, place) == place);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, state) == state);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, request) == request);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, passes_from) == passes_from);
    assert!(core::mem::offset_of!(zext_after_answer_link_t, gives_up) == gives_up);
};

/// Run `after`'s `run(context)` once the answer to `query` is over: its callbacks have returned, the
/// program keeps no copy of it, and its final has left for the link, so what `run` sends is behind
/// that final. It runs on the thread that ended the answer or found it over, as one of the program's
/// callbacks and with no lock of the session held; a session closed first runs it as it closes.
/// Several may wait for one query, and one for several queries of a session, run once for each;
/// nothing is allocated for either. In a build with the replay cache, whose publisher sends what it
/// held behind the answer it was held for.
///
/// `after` may wait for something else of the query (`awaits`).
/// `ZEXT_AFTER_ANSWER_ROOM`, asked once a reply to it was refused with
/// `_Z_ERR_TRANSPORT_TX_FAILED`: it runs once the session looked at the query's link again and
/// sent what it held for it, when the caller makes that reply again and asks again where it is
/// refused, or once the answer is over. Refused with `Z_ERR_ENTITY_UNKNOWN`, no room is told of any
/// more: the answer is over, or its link is gone. While one waits so, no clock ends what that link is
/// owed, however long its peer takes nothing: the link's lease alone does.
/// `ZEXT_AFTER_ANSWER_OVER_SHORT`: the end of the answer, which takes no reply from here, whether or
/// not `after` is taken for it: its requester is told an error and then the final, each once the
/// link has room, so it does not take the answer for the whole. No final leaves where the link or
/// the session ended first.
///
/// Either end may have `ZEXT_AFTER_ANSWER_PUTS` added: `run` puts what the
/// caller held back for the answer. A put it makes on its own thread waits for no room, whatever
/// thread that is, and is not dropped for want of it, whatever its congestion control: it goes to
/// each link that has room, and answers `ZEXT_ERR_BUSY` where one had none, as does every put of the
/// run after it, which is sent nowhere. The run then returns, `after` stands, and it runs again once
/// the session looked at that link again, or it is gone, first making the same put again, which goes
/// to the links alone that did not take it and answers `ZEXT_ERR_BUSY` again where there is no room
/// yet. Every other answer is that of a put made outside a run, and ends the put. A put past the 16th
/// of a run answers `ZEXT_ERR_BUSY` too, though every link has room, so that a run with ever more to put
/// holds up nothing the session reads: it runs again once the session looked at one of its links, and
/// that put then goes as any other. One such `after` of a session is run at a time until it is
/// through, and one the session's close runs is not run again.
///
/// The run of an end is told how the answer went: `awaits` has
/// `ZEXT_AFTER_ANSWER_CUT` set as `run` is called where no final left behind the whole answer (it was
/// left short, or its link or its session ended first), and has it cleared where one did. A run with
/// `ZEXT_AFTER_ANSWER_PUTS` reads it, by a load of the word no smaller than it: no other run changes
/// it meanwhile, though the same `after` may be handed over for another query then.
///
/// An end with `ZEXT_AFTER_ANSWER_PUTS` may have `ZEXT_AFTER_ANSWER_LINK` added,
/// where `after` is the first field of a `zext_after_answer_link_t`: it stands for the link `query` came
/// by from the moment it is taken, whose number is in `link` then, until it is let go of. While it
/// stands, a put of its `publisher` made outside its run, left to it (`ZEXT_AFTER_ANSWER_LEFT`) and of a
/// number at or past its `passes_from` passes that link over: it is not counted nor waited for, and goes everywhere else as ever, `Z_OK`
/// where nothing else is left. Every other put goes to that link as ever, one of that `publisher` by
/// `z_publisher_put` among them. A put of the `publisher` made by its run goes to that link alone, where
/// a put made outside a run would go there: to no other link, no group and no subscriber of the
/// session. It waits for no room and is not dropped for want of it, and answers `ZEXT_ERR_BUSY` where
/// there is none, as does every one of the run after it; the run then returns, and runs again once the
/// session looked at the link again, first making the same put again. So does one past the 16th put of
/// a run, though its link has room, so that a run with ever more to put holds up nothing the session
/// reads: made again in the same run that put is sent, and 15 after it. No such
/// `after` holds the turn of another up. The 32 queries waited for are not counted for it.
///
/// It runs: once the answer is over, `awaits` then having `ZEXT_AFTER_ANSWER_ENDED` set from there on,
/// and `ZEXT_AFTER_ANSWER_CUT` beside it as said above; once more after each `ZEXT_ERR_BUSY`; whenever
/// it is asked to; and a last time once the link or the session is gone, both bits set,
/// `ZEXT_AFTER_ANSWER_LINK` cleared by the library, its puts refused, after which the library lets go of it by itself and touches it no more. No two runs of one
/// are under way at once.
///
/// With `ZEXT_AFTER_ANSWER_AGAIN` alone in the `awaits` of a second struct and a null `query`, the call
/// asks for one more run of the struct its `context` points at, on this thread before the call returns
/// or by whoever runs it now or once its link has room. The `publisher` is read of the second struct,
/// and nothing of the one named, which may be let go of or stand for a later query meanwhile: that one
/// is run once more then. `Z_ERR_ENTITY_UNKNOWN` where it stands no more, and where its `passes_from`
/// is zero yet, which runs nothing; `Z_EINVAL` with a `query`.
///
/// A null `query` and a struct that was taken lets go of it, with `ZEXT_AFTER_ANSWER_LINK` cleared in
/// its `awaits` and the rest left as it is, and is `Z_EINVAL` with the bit set: as the
/// call returns `Z_OK` the link is passed over no more for it, and the library touches it no more.
/// Made by its own run, on that run's thread, that call takes no lock and calls nothing of the
/// program's, and what the run puts after is put as outside a run. Made elsewhere it reads
/// `publisher` as well, and answers `ZEXT_ERR_BUSY` while another thread runs the struct, which it
/// leaves as it is, or `Z_ERR_ENTITY_UNKNOWN` where it stands no more.
///
/// With `ZEXT_AFTER_ANSWER_LEFT` alone in `awaits` and a null `query`, the call is one put of
/// `publisher`: `context` is its moved payload (`z_moved_bytes_t *`), consumed on every path, and `run`
/// is not read. It is `z_publisher_put` with no options, and answers as that does, but for the links
/// that structs of `publisher` stand for from its number on, which it passes over: the caller keeps
/// what it puts for them. Its number is in `link`, 32 bits of it, zero for one that passes none over;
/// it is at or past the `passes_from` of a struct where that is not zero and no more than 2^31 - 1
/// below it, the numbers going round, and both name `publisher` by one address, so callers that share a
/// publisher each name it by a loan of their own. The caller numbers a put and sets `passes_from`, once
/// the struct is taken and before its answer is over, under the one lock it decides under which puts it
/// keeps: a put before that number goes to the link by itself, whenever it chose its links. The library
/// keeps nothing of the struct past the call. With a `query`, or a number past 32 bits, it is
/// `Z_EINVAL`, and nothing is put.
///
/// With `ZEXT_AFTER_ANSWER_LINE` alone in `awaits`, the call exchanges the value of the owned query
/// `context` points at (`z_owned_query_t *`) with the one `query`, the loan of a query kept
/// (`z_query_clone`), names for who keeps it: none at first, the gravestone. `run` is not read. What a
/// query names is a name and no hold: nothing is cloned or dropped by it. So queries that wait are a
/// line of any length with no storage of its own. The caller alone has the query kept and reads nothing
/// of it from naming another by it until it has taken that name back. `Z_ERR_NULL` for a null `query`
/// or `context`, `Z_EINVAL` for a query lent to a callback and not kept.
///
/// Returns `Z_OK` once it is to run for `query`. Every refusal runs nothing for it, and leaves what
/// `after` waits for besides: `ZEXT_ERR_UNSUPPORTED` where `ZEXT_AFTER_ANSWER_LINK` asks for the link
/// of a query no link brought, one a session's router handed it among them, `link` zero then;
/// `Z_ERR_NULL` for a null `query` or `after`, or no `run`;
/// `Z_ERR_GENERIC` for a query no session answers; `Z_ERR_SESSION_CLOSED` for a session closed or
/// gone; `Z_ERR_ENTITY_UNKNOWN` for a query whose answer is over already; `Z_EINVAL` where `after`
/// waits for `query` already or its `awaits` names nothing; `ZEXT_ERR_BUSY` where 32 other queries
/// of the session are waited for, and `awaits` is not `ZEXT_AFTER_ANSWER_ROOM`: such an `after` stands
/// past them, once for all the queries it is so taken for and `Z_EINVAL` for one more, and runs once
/// the session looked at a link that lacked room, or as the session closes. Its run asks again of each
/// answer it goes on with, as after any.
///
/// `ZEXT_AFTER_ANSWER_ROOM` with `ZEXT_AFTER_ANSWER_PUTS` added waits for the room of what its run puts and
/// for nothing of `query`, which names the session: its answer may be over, and it counts to no 32. It
/// runs once, as soon as no other `after` with `ZEXT_AFTER_ANSWER_PUTS` has the turn, on this thread before
/// the call returns where none has it, and its puts and its coming again are those said of that above:
/// for what was held back for an answer whose end the session was not to run anything behind. It is
/// `Z_EINVAL` while a run it was taken for is yet to begin.
///
/// # Safety
/// `query` is null or a live loaned query of this library. `after` is null or writable, zero past
/// `context` before it is first handed over, and stands, unmoved and unwritten, until it has run for
/// each query it was taken for, all of one session; its `run` may be called with its `context` once
/// for each, and again where a put of a run that puts answered `ZEXT_ERR_BUSY`, on any thread.
#[cfg(feature = "replay-cache")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_after_answer(
    query: *const crate::query::z_loaned_query_t,
    after: *mut zext_after_answer_t,
) -> ZResult {
    guarded(|| {
        let lent = query;
        // SAFETY: the caller's.
        let query = unsafe { crate::query::query_marshal(lent) };
        let Some(node) = core::ptr::NonNull::new(after) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the caller's. Each field is read where it lies, since the engine may be writing
        // the ones it keeps.
        let (run, awaits) = unsafe {
            let awaits = AtomicU32::from_ptr(addr_of_mut!((*node.as_ptr()).awaits));
            ((*node.as_ptr()).run, awaits.load(Ordering::Relaxed))
        };
        if awaits == ZEXT_AFTER_ANSWER_LEFT {
            // SAFETY: the caller's: a struct that awaits this is the longer one, with a moved payload.
            return unsafe { put_left(query.is_some(), &*node.as_ptr().cast()) };
        }
        if awaits == ZEXT_AFTER_ANSWER_AGAIN {
            // SAFETY: the caller's: a struct that awaits this is the longer one.
            return unsafe { run_again(query.is_some(), &*node.as_ptr().cast()) };
        }
        if awaits == ZEXT_AFTER_ANSWER_LINE {
            // SAFETY: the caller's: a struct that awaits this has an owned query in its context.
            return unsafe {
                crate::query::exchange_next_in_line(lent, (*node.as_ptr()).context.cast())
            };
        }
        if run.is_none() {
            return Z_ERR_NULL;
        }
        if awaits & (ZEXT_AFTER_ANSWER_LINK | wz_capi_port::HELD) != 0 {
            // The library's own bit alone is of a struct that is let go of, by a call with no query:
            // with one it names nothing, and says nothing of the struct's length.
            if query.is_some() && awaits & ZEXT_AFTER_ANSWER_LINK == 0 {
                return Z_EINVAL;
            }
            // SAFETY: the caller's: what is left is the first field of the longer struct alone, which
            // is laid out as the engine's node.
            return unsafe { after_answer_link(query, node.cast(), awaits) };
        }
        let Some(query) = query else {
            return Z_ERR_NULL;
        };
        if wz_capi_port::Awaited::from_number(awaits).is_none() {
            return Z_EINVAL;
        }
        let Some((session, row)) = query.answered_on() else {
            return crate::result::Z_ERR_GENERIC;
        };
        let Some(engine) = session.upgrade() else {
            return crate::result::Z_ERR_SESSION_CLOSED;
        };
        // SAFETY: the caller's; the struct is laid out as the node, its `run` set.
        match unsafe { wz_capi_port::SessionApi::after_answer(&*engine, row, node.cast()) } {
            Err(wz_capi_port::AfterRefused::Over) if query.session_closed() => {
                crate::result::Z_ERR_SESSION_CLOSED
            }
            kept => kept_code(kept),
        }
    })
}

/// [`zext_interface_after_answer`] of a struct with `ZEXT_AFTER_ANSWER_LEFT`: the put it is, refused
/// where the call names a query (`asked`) or its number is past 32 bits.
///
/// # Safety
/// `put.after.context` is null or a moved payload, `put.publisher` null or a live loan,
/// `put.report_or_thread` null or a report as `zext_publisher_put` takes one.
#[cfg(feature = "replay-cache")]
unsafe fn put_left(asked: bool, put: &zext_after_answer_link_t) -> ZResult {
    let payload = put.after.context.cast::<crate::abi::z_moved_bytes_t>();
    let number = u32::try_from(put.link).ok().filter(|_| !asked);
    let Some(number) = number else {
        // SAFETY: the caller's.
        unsafe { crate::bytes::z_bytes_drop(payload) };
        return Z_EINVAL;
    };
    let report = put
        .report_or_thread
        .cast::<crate::publication::zext_send_report_t>();
    // SAFETY: the caller's.
    unsafe { crate::pubsub::publisher_put_left(put.publisher, payload, number, report) }
}

/// [`zext_interface_after_answer`] of a struct with `ZEXT_AFTER_ANSWER_AGAIN`: one more run of the struct
/// in its context, of which nothing is read here, refused where the call names a query (`asked`).
///
/// # Safety
/// `ask.publisher` is null or a live loan.
#[cfg(feature = "replay-cache")]
unsafe fn run_again(asked: bool, ask: &zext_after_answer_link_t) -> ZResult {
    if asked {
        return Z_EINVAL;
    }
    let node = core::ptr::NonNull::new(ask.after.context.cast::<wz_capi_port::AfterLink>());
    // SAFETY: the caller's.
    let publisher = unsafe { crate::write_filter::filtered_at(ask.publisher.cast()) };
    let (Some(node), Some(publisher)) = (node, publisher) else {
        return Z_ERR_NULL;
    };
    let Some(engine) = publisher.engine() else {
        return crate::result::Z_ERR_ENTITY_UNKNOWN;
    };
    kept_code(wz_capi_port::SessionApi::link_again(&*engine, node))
}

/// [`zext_interface_after_answer`] of the first field of a `zext_after_answer_link_t`, whose `run` is set.
///
/// # Safety
/// The door's, of a struct that long, its `awaits` with `ZEXT_AFTER_ANSWER_LINK` where a query is
/// named.
#[cfg(feature = "replay-cache")]
unsafe fn after_answer_link(
    query: Option<&crate::query::QueryMarshal>,
    node: core::ptr::NonNull<wz_capi_port::AfterLink>,
    awaits: u32,
) -> ZResult {
    use crate::session::Engine;
    use wz_capi_port::{AfterRefused, SessionApi};
    // SAFETY: the caller's.
    let kept = unsafe { node.as_ref() };
    // Nothing else is read before this: the run that lets go of it holds what guards the publisher.
    if query.is_none() {
        if awaits & ZEXT_AFTER_ANSWER_LINK != 0 {
            return Z_EINVAL;
        }
        if kept.let_go_here(<Engine as SessionApi>::run_thread()) {
            return Z_OK;
        }
    }
    // SAFETY: the caller's.
    let publisher = unsafe { crate::write_filter::filtered_at(kept.publisher()) };
    let Some(query) = query else {
        let Some(publisher) = publisher else {
            return Z_ERR_NULL;
        };
        let Some(engine) = publisher.engine() else {
            return crate::result::Z_ERR_ENTITY_UNKNOWN;
        };
        return kept_code(SessionApi::let_go_of_link(&*engine, node));
    };
    if wz_capi_port::Awaited::from_number(awaits).is_none() {
        return Z_EINVAL;
    }
    let code = 'kept: {
        let Some(publisher) = publisher else {
            break 'kept Z_ERR_NULL;
        };
        let Some((session, row)) = query.answered_on() else {
            break 'kept crate::result::Z_ERR_GENERIC;
        };
        let Some(engine) = session.upgrade() else {
            break 'kept crate::result::Z_ERR_SESSION_CLOSED;
        };
        let filter = publisher.entity().id();
        // SAFETY: the caller's; the struct is laid out as the node, its `run` set.
        match unsafe { SessionApi::after_answer_link(&*engine, row, node, filter) } {
            // It stands as it stood.
            Err(AfterRefused::Waits) => return Z_EINVAL,
            Err(AfterRefused::Over) if query.session_closed() => {
                crate::result::Z_ERR_SESSION_CLOSED
            }
            kept => kept_code(kept),
        }
    };
    if code != Z_OK {
        kept.names_none();
    }
    code
}

/// The code of what the engine did with a node, on a session that is open.
#[cfg(feature = "replay-cache")]
fn kept_code(kept: Result<(), wz_capi_port::AfterRefused>) -> ZResult {
    use wz_capi_port::AfterRefused;
    match kept {
        Ok(()) => Z_OK,
        Err(AfterRefused::Over) => crate::result::Z_ERR_ENTITY_UNKNOWN,
        Err(AfterRefused::Waits) => Z_EINVAL,
        Err(AfterRefused::Full | AfterRefused::Runs) => crate::result::ZEXT_ERR_BUSY,
        Err(AfterRefused::NoLink) => crate::result::ZEXT_ERR_UNSUPPORTED,
    }
}

/// Tell every link of the subscriber's session that is up, and that the subscriber's links admit,
/// the subscriber's declaration ahead of whatever else the link is owed, where it is not told it
/// yet. A session that paces the declarations it tells a new link would tell it in its turn, after
/// a query the same link is sent; what the session sends a link with no room for the declaration
/// waits behind it, a query among them. In a build with the replay cache, whose subscriber asks a
/// publisher for its history once the publisher's link knows the subscriber.
///
/// Returns `Z_OK`, where every link knows it already or none is up too; `Z_ERR_NULL` for a null
/// `subscriber`, or one that was undeclared through its handle; `Z_ERR_ENTITY_UNKNOWN` for one
/// whose declaration no longer stands; `Z_ERR_SESSION_CLOSED` for a closed session;
/// `ZEXT_ERR_UNSUPPORTED` for a session whose engine tells nothing ahead.
///
/// # Safety
/// `subscriber` is null or a live loaned subscriber of this library.
#[cfg(feature = "replay-cache")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_tell_subscriber_first(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's.
        let Some(handle) = (unsafe { crate::entity_handle::entity_of(subscriber.cast()) }) else {
            return Z_ERR_NULL;
        };
        let Some(engine) = handle.engine() else {
            return crate::result::Z_ERR_SESSION_CLOSED;
        };
        let told = wz_capi_port::SessionApi::tell_entity_ahead(&*engine, handle.row());
        crate::session::shut_or(&engine, told_code(told))
    })
}

/// What [`zext_interface_tell_subscriber_first`] answers for what the engine did.
#[cfg(feature = "replay-cache")]
fn told_code(told: Result<(), wz_capi_port::RedeclareRefusal>) -> ZResult {
    use wz_capi_port::RedeclareRefusal;
    match told {
        Ok(()) => Z_OK,
        Err(RedeclareRefusal::Closed) => crate::result::Z_ERR_SESSION_CLOSED,
        Err(RedeclareRefusal::Unsupported) => crate::result::ZEXT_ERR_UNSUPPORTED,
        Err(RedeclareRefusal::Undeclared) => crate::result::Z_ERR_ENTITY_UNKNOWN,
    }
}

/// A fresh cancellation token for the gets a door asks of its own, written to `token`: it takes none
/// of the tokens the program's pools state for itself (`zext_object_pool_counts_t`), as
/// `z_cancellation_token_new`'s does. In every other way it is one of the drop-in API's, which its
/// doors clone, move into a get's options, cancel and drop. In a build with the replay cache, whose
/// subscriber asks under one.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `token`; `Z_ERR_SYSTEM_OUT_OF_MEMORY` where the heap has
/// no room for it, with `token` left null.
///
/// # Safety
/// `token` is null or writable.
#[cfg(feature = "replay-cache")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_cancellation_token_new(
    token: *mut crate::cancellation::z_owned_cancellation_token_t,
) -> ZResult {
    guarded(|| crate::cancellation::own_into(token))
}

/// Another hold of the program's time base, written to `out`, which the caller ends with
/// `zext_time_base_drop`: a door that keeps its deadlines by the time base holds it for as long as
/// it lives, as a config and a session do.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, or a null time base or its gravestone, with
/// `out` the gravestone.
///
/// # Safety
/// `time_base` is null or a loan of a live time base; `out` is null or writable.
#[cfg(feature = "time-base")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_time_base_hold(
    time_base: *const crate::time_base::zext_loaned_time_base_t,
    out: *mut crate::time_base::zext_owned_time_base_t,
) -> ZResult {
    guarded(|| crate::time_base::hold_into(time_base, out))
}

/// The time base's reading now as whole milliseconds kept in 32 bits that wrap, written to
/// `out`: the form a door that compares its deadlines by wrapping difference keeps, derived by
/// the core from the program's nanoseconds.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, or a null time base or its gravestone, with
/// nothing written.
///
/// # Safety
/// `time_base` is null or a loan of a live time base; `out` is null or writable.
#[cfg(feature = "time-base")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_time_base_now_ms32(
    time_base: *const crate::time_base::zext_loaned_time_base_t,
    out: *mut u32,
) -> ZResult {
    guarded(|| crate::time_base::now_ms32_into(time_base, out))
}

/// The time base's reading now as whole milliseconds in 64 bits, written to `out`: the form a
/// door that keeps its times as one count from the time base's origin reads, derived by the core
/// from the program's nanoseconds as `zext_interface_time_base_now_ms32` is. In a build with a
/// transfer endpoint, whose binding to a session keeps its times so.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, or a null time base or its gravestone, with
/// nothing written.
///
/// # Safety
/// `time_base` is null or a loan of a live time base; `out` is null or writable.
#[cfg(all(feature = "time-base", feature = "transfer-endpoint"))]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_time_base_now_ms64(
    time_base: *const crate::time_base::zext_loaned_time_base_t,
    out: *mut u64,
) -> ZResult {
    guarded(|| crate::time_base::now_ms64_into(time_base, out))
}

/// Write where the bytes of `bytes` are into `*data` and `*len`, in place, for a payload of one
/// piece: the view is the whole payload and nothing is copied, valid while the loan is. An empty
/// payload is a length of 0.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `data` or `len`, and for a null payload or the
/// gravestone, and `Z_EINVAL` for a payload of more than one piece (a writer's appends make
/// one), as `z_bytes_get_contiguous_view` answers it, each with `*data` null and `*len` 0, of
/// the two whichever is given.
///
/// # Safety
/// `bytes` is null or a loaned payload of this library; `data` and `len` are null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_interface_bytes_view(
    bytes: *const z_loaned_bytes_t,
    data: *mut *const u8,
    len: *mut usize,
) -> ZResult {
    guarded(|| {
        if !data.is_null() {
            *data = core::ptr::null();
        }
        if !len.is_null() {
            *len = 0;
        }
        if data.is_null() || len.is_null() {
            return Z_ERR_NULL;
        }
        let Some(buf) = bytes_ref(bytes) else {
            return Z_ERR_NULL;
        };
        // A chain lies in no one view, as the contiguous view refuses it.
        let Some(view) = buf.flat() else {
            return Z_EINVAL;
        };
        *data = view.as_ptr();
        *len = view.len();
        Z_OK
    })
}

/// The threads inside a body [`zext_interface_run_in_callback`] runs, which no session's
/// deliveries note: the door names no session, so every session's waits ask this set.
#[cfg(wz_bodies_noted)]
static BODIES: wz_platform::os::ThreadSet = wz_platform::os::ThreadSet::new();

/// Whether the calling thread is inside a body [`zext_interface_run_in_callback`] runs.
#[cfg(wz_bodies_noted)]
pub(crate) fn runs_body_here() -> bool {
    BODIES.holds_current()
}

/// Run `body(context)` as one of the program's callbacks, on the calling thread: a door of the
/// core that waits for the program's callbacks to finish (an undeclare, a close) returns without
/// waiting when `body` calls it, as it does inside a callback the core runs itself, since the
/// wait would be for the callback that is waiting.
///
/// Returns `Z_OK` once `body` has returned; `Z_ERR_NULL` for no `body`, which runs nothing. Every
/// thread is marked, however many run callbacks at once, so no body is refused.
///
/// # Safety
/// `body` is null or safe to call with `context`.
#[no_mangle]
pub unsafe extern "C" fn zext_interface_run_in_callback(
    body: Option<unsafe extern "C" fn(context: *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        let Some(body) = body else {
            return Z_ERR_NULL;
        };
        // `body` is a C function: nothing unwinds out of it into this frame.
        let run = || InCallback::run(&mut || unsafe { body(context) });
        #[cfg(wz_bodies_noted)]
        BODIES.within(run);
        #[cfg(not(wz_bodies_noted))]
        run();
        Z_OK
    })
}

/// Run `body(context)` on the calling thread as `role` of a call, for the record of why a call failed
/// (`zext_call_get_cause`), and answer what `body` answered, as it is.
///
/// - [`ZEXT_INTERFACE_CALL_PROGRAM`]: `body` is a call the program made. An error it answers is the
///   thread's last failure, counted once, with the reason a step inside it gave for the same code.
/// - [`ZEXT_INTERFACE_CALL_STEP`]: `body` calls a function of this library as a step of the program's
///   call. What it is refused for is no failure of its own; its reason is told where the program's
///   call answers the same code.
/// - [`ZEXT_INTERFACE_CALL_ASIDE`]: `body` calls a function of this library whose answer is not the
///   program's. Its refusal leaves the record as it was.
///
/// `Z_ERR_NULL` for no `body` and `Z_EINVAL` for a role that is none of these, each a refusal of the
/// program's call with nothing run.
///
/// A role is no form of [`zext_interface_run_in_callback`]: that one says what waits do inside its
/// body, and a door's steps are not run as a callback of the program.
///
/// # Safety
/// `body` is null or safe to call with `context`.
#[cfg(feature = "call-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_call(
    role: zext_interface_call_role_t,
    body: Option<unsafe extern "C" fn(context: *mut c_void) -> ZResult>,
    context: *mut c_void,
) -> ZResult {
    let Some(body) = body else {
        return guarded(|| Z_ERR_NULL);
    };
    // SAFETY: the caller's; `body` is a C function, so nothing unwinds out of it into this frame.
    let run = || unsafe { body(context) };
    match role {
        ZEXT_INTERFACE_CALL_PROGRAM => guarded(run),
        ZEXT_INTERFACE_CALL_STEP => crate::ffi::step(run),
        ZEXT_INTERFACE_CALL_ASIDE => crate::ffi::aside(run),
        _ => guarded(|| Z_EINVAL),
    }
}

/// `Z_EINVAL`, the answer of a function over `len` bytes of the program's of which it takes `need`,
/// for the function to answer: the record of why a call failed (`zext_call_get_cause`) tells of the
/// call that answers it storage that many bytes short. It is asked in the body [`zext_interface_call`]
/// runs as the program's call, and is no failure of its own.
#[cfg(feature = "call-cause")]
#[no_mangle]
pub extern "C" fn zext_interface_short_storage(need: usize, len: usize) -> ZResult {
    // Not `guarded`, which would count this call beside the one it is asked for.
    crate::ffi::short_storage(need, len)
}

/// Write the `len` bytes at `text` to the library's log as a warning, as the library writes one of its
/// own: the sink of `zext_log_set_callback` is handed it where the level of the log reaches warnings.
///
/// A library of the additional features built apart from the core links a log of its own, which no
/// program gives a sink: what it has to say goes here. `Z_OK`, whether or not the level reaches it;
/// `Z_ERR_NULL` for no `text`, and `Z_EINVAL` for bytes that are not UTF-8, which write nothing.
///
/// # Safety
/// `text` is null or readable for `len` bytes.
#[cfg(all(feature = "log-sink", feature = "transfer-endpoint"))]
#[no_mangle]
pub unsafe extern "C" fn zext_interface_warn(
    text: *const core::ffi::c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if text.is_null() {
            return Z_ERR_NULL;
        }
        // SAFETY: the caller's.
        let bytes = unsafe { core::slice::from_raw_parts(text.cast::<u8>(), len) };
        let Ok(text) = core::str::from_utf8(bytes) else {
            return Z_EINVAL;
        };
        wz_session_core::diag_warn!("{text}");
        Z_OK
    })
}

/// A struct that stands for a link over a session of the simulated world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "config-drive",
    feature = "connectivity",
    feature = "multi-thread",
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "replay-cache",
    feature = "session-step",
    feature = "time-base"
))]
mod link_struct_tests {
    use super::*;
    use crate::result::Z_ERR_ENTITY_UNKNOWN;
    use crate::sim_world::World;
    use crate::{
        z_closure_query, z_closure_query_move, z_closure_reply, z_closure_reply_move,
        z_declare_publisher, z_declare_queryable, z_get, z_get_options_default, z_publisher_loan,
        z_publisher_move, z_session_loan, z_undeclare_publisher, z_view_keyexpr_from_str,
        z_view_keyexpr_loan,
    };
    use core::sync::atomic::AtomicBool;

    /// What the queryable's callback reads, and that it came.
    struct Scene {
        publisher: *const crate::pubsub::z_loaned_publisher_t,
        ran: AtomicU32,
        came: AtomicBool,
    }

    /// The run of the struct: one more.
    unsafe extern "C" fn ran(context: *mut c_void) {
        // SAFETY: the scene, which outlives its session.
        let scene = unsafe { &*context.cast::<Scene>() };
        scene.ran.fetch_add(1, Ordering::Relaxed);
    }

    /// Has a struct stand for the link of the query, asks for a run of it whose bit of a link was
    /// cleared for its answer before, as a late asking finds it, and lets go of it.
    unsafe extern "C" fn stands(
        query: *const crate::query::z_loaned_query_t,
        context: *mut c_void,
    ) {
        // SAFETY: the scene, as above; the structs are of this call, which lets go of the one it has
        // the session take; every field of them may be zero.
        unsafe {
            let scene = &*context.cast::<Scene>();
            let mut node: zext_after_answer_link_t = core::mem::zeroed();
            node.after.run = Some(ran);
            node.after.context = context;
            node.after.awaits = ZEXT_AFTER_ANSWER_PUTS | ZEXT_AFTER_ANSWER_LINK;
            node.publisher = scene.publisher;
            let node = addr_of_mut!(node);
            assert_eq!(zext_interface_after_answer(query, node.cast()), Z_OK);
            let word = |at: *mut u32| AtomicU32::from_ptr(at);
            let awaits = word(addr_of_mut!((*node).after.awaits));
            let passes_from = word(addr_of_mut!((*node).passes_from));
            let first = node.cast::<zext_after_answer_t>();
            let mut ask: zext_after_answer_link_t = core::mem::zeroed();
            ask.after.context = node.cast();
            ask.after.awaits = ZEXT_AFTER_ANSWER_AGAIN;
            ask.publisher = scene.publisher;
            let mut asks = |query| zext_interface_after_answer(query, addr_of_mut!(ask).cast());
            let lets_go = || zext_interface_after_answer(core::ptr::null(), first);
            assert_eq!(lets_go(), Z_EINVAL, "its bit says that it stands");
            awaits.fetch_and(!ZEXT_AFTER_ANSWER_LINK, Ordering::Relaxed);
            assert_eq!(asks(core::ptr::null()), Z_ERR_ENTITY_UNKNOWN, "no number");
            passes_from.store(1, Ordering::Relaxed);
            assert_eq!(scene.ran.load(Ordering::Relaxed), 0, "CONTROL");
            assert_eq!(asks(core::ptr::null()), Z_OK);
            assert_eq!(scene.ran.load(Ordering::Relaxed), 1);
            assert_eq!(asks(query), Z_EINVAL);
            assert_eq!(lets_go(), Z_OK, "it stood still");
            assert_eq!(lets_go(), Z_ERR_ENTITY_UNKNOWN);
            assert_eq!(asks(core::ptr::null()), Z_ERR_ENTITY_UNKNOWN);
            assert_eq!(scene.ran.load(Ordering::Relaxed), 1);
            scene.came.store(true, Ordering::Release);
        }
    }

    unsafe extern "C" fn unheard(_: *mut crate::get::z_loaned_reply_t, _: *mut c_void) {}

    /// Asking for a run of a struct lets go of none, whatever its own `awaits` says as the asking comes:
    /// it is run, and stands until it is let go of. Turned red by an asking read off the struct it is
    /// of, which one let go of meanwhile and taken for a later query would take away.
    #[test]
    fn asking_for_a_run_lets_go_of_no_struct() {
        // SAFETY: every pointer is to a live owned value of this frame, and the scene outlives both
        // sessions; every field of an owned value may be zero.
        unsafe {
            let world = World::new();
            let listener = world.listening();
            let session = z_session_loan(listener.place());
            let mut key: crate::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/stands".as_ptr()),
                Z_OK
            );
            let key = z_view_keyexpr_loan(&key);
            let mut publisher = core::mem::zeroed();
            let options = core::ptr::null();
            assert_eq!(
                z_declare_publisher(session, &mut publisher, key, options),
                Z_OK
            );
            let scene = Scene {
                publisher: z_publisher_loan(&publisher),
                ran: AtomicU32::new(0),
                came: AtomicBool::new(false),
            };
            let context = core::ptr::from_ref(&scene).cast_mut().cast::<c_void>();
            let mut asked = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut asked, Some(stands), None, context),
                Z_OK
            );
            let mut queryable = core::mem::zeroed();
            let declared = z_declare_queryable(
                session,
                &mut queryable,
                key,
                z_closure_query_move(&mut asked),
                core::ptr::null(),
            );
            assert_eq!(declared, Z_OK);
            let dialler = world.dialling();
            world.turns_to_rest();
            let mut reply = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut reply, Some(unheard), None, context),
                Z_OK
            );
            let mut get = core::mem::zeroed();
            z_get_options_default(&mut get);
            let got = z_get(
                z_session_loan(dialler.place()),
                key,
                c"".as_ptr(),
                z_closure_reply_move(&mut reply),
                &mut get,
            );
            assert_eq!(got, Z_OK);
            world.turns_until("the query to come", || scene.came.load(Ordering::Acquire));
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
            assert_eq!(
                crate::z_undeclare_queryable(crate::z_queryable_move(&mut queryable)),
                Z_OK
            );
            world.end([dialler, listener]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No query and a query no session answers are each refused, and nothing runs. Turned red by a
    /// refusal read as `Z_OK`, whose caller waits for a run that never comes.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn nothing_runs_after_the_answer_to_no_query() {
        unsafe extern "C" fn ran(context: *mut c_void) {
            // SAFETY: the flag below.
            unsafe { *context.cast::<bool>() = true };
        }
        let mut run = false;
        let mut after = zext_after_answer_t {
            run: Some(ran),
            context: core::ptr::addr_of_mut!(run).cast::<c_void>(),
            next: core::ptr::null_mut(),
            waits: 0,
            awaits: ZEXT_AFTER_ANSWER_OVER,
        };
        let after = core::ptr::addr_of_mut!(after);
        // SAFETY: null is the case the door handles itself.
        let null = unsafe { zext_interface_after_answer(core::ptr::null(), after) };
        assert_eq!(null, Z_ERR_NULL);
        crate::query::tests::with_a_query_no_session_answers(|query| {
            // SAFETY: a loan and a struct that live for the call.
            unsafe {
                assert_eq!(
                    zext_interface_after_answer(query, core::ptr::null_mut()),
                    Z_ERR_NULL
                );
                assert_eq!(
                    zext_interface_after_answer(query, after),
                    crate::result::Z_ERR_GENERIC
                );
                for (awaits, code) in [
                    (ZEXT_AFTER_ANSWER_OVER_SHORT + 1, Z_EINVAL),
                    (
                        ZEXT_AFTER_ANSWER_ROOM | ZEXT_AFTER_ANSWER_PUTS,
                        crate::result::Z_ERR_GENERIC,
                    ),
                ] {
                    (*after).awaits = awaits;
                    assert_eq!(zext_interface_after_answer(query, after), code);
                }
                (*after).run = None;
                assert_eq!(zext_interface_after_answer(query, after), Z_ERR_NULL);
            }
        });
        assert!(!run);
    }

    /// A put left to the structs that stand for links goes through a publisher and for no query, and its
    /// payload is spent where it is refused. Turned red by one refused with its payload kept, which its
    /// caller has moved, or by one taken for a wait.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_put_left_to_the_structs_is_refused_with_its_payload_spent() {
        let of = |query: *const crate::query::z_loaned_query_t,
                  number: u64,
                  report: *mut crate::publication::zext_send_report_t| {
            // SAFETY: an owned payload of this frame, moved into the call, and no publisher.
            unsafe {
                let mut payload: crate::abi::z_owned_bytes_t = core::mem::zeroed();
                let bytes = [7_u8; 300];
                let copied =
                    crate::bytes::z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
                assert_eq!(copied, Z_OK);
                assert!(crate::bytes::z_internal_bytes_check(&payload), "CONTROL");
                let mut put = zext_after_answer_link_t {
                    after: zext_after_answer_t {
                        run: None,
                        context: crate::bytes::z_bytes_move(&mut payload).cast(),
                        next: core::ptr::null_mut(),
                        waits: 0,
                        awaits: ZEXT_AFTER_ANSWER_LEFT,
                    },
                    publisher: core::ptr::null(),
                    link: number,
                    report_or_thread: report.cast(),
                    run_of: core::ptr::null_mut(),
                    filter: 0,
                    place: 0,
                    state: 0,
                    request: 0,
                    passes_from: 0,
                    gives_up: 0,
                };
                let code = zext_interface_after_answer(query, addr_of_mut!(put).cast());
                assert!(!crate::bytes::z_internal_bytes_check(&payload), "spent");
                code
            }
        };
        let refused = |query, number| of(query, number, core::ptr::null_mut());
        let mut report = crate::publication::zext_send_report_t {
            struct_size: 0,
            outcome: 0xA5,
            reserved: [0; core::mem::size_of::<usize>() - 1],
        };
        assert_eq!(of(core::ptr::null(), 1, &mut report), Z_EINVAL, "too short");
        assert_eq!(report.outcome, 0xA5, "nothing is written past its size");
        assert_eq!(refused(core::ptr::null(), 0), Z_ERR_NULL);
        assert_eq!(refused(core::ptr::null(), u32::MAX.into()), Z_ERR_NULL);
        let past = u64::from(u32::MAX) + 1;
        assert_eq!(refused(core::ptr::null(), past), Z_EINVAL);
        crate::query::tests::with_a_query_no_session_answers(|query| {
            assert_eq!(refused(query, 1), Z_EINVAL);
        });
    }

    /// Each answer of the engine has its own code. Turned red by a refusal read as `Z_OK`, whose
    /// caller waits for a run that never comes, or two refusals of one code.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_node_refused_says_why() {
        use wz_capi_port::AfterRefused;
        assert_eq!(kept_code(Ok(())), Z_OK);
        assert_eq!(
            kept_code(Err(AfterRefused::Over)),
            crate::result::Z_ERR_ENTITY_UNKNOWN
        );
        assert_eq!(kept_code(Err(AfterRefused::Waits)), Z_EINVAL);
        for busy in [AfterRefused::Full, AfterRefused::Runs] {
            assert_eq!(kept_code(Err(busy)), crate::result::ZEXT_ERR_BUSY);
        }
        assert_eq!(
            kept_code(Err(AfterRefused::NoLink)),
            crate::result::ZEXT_ERR_UNSUPPORTED
        );
    }

    /// A struct that stands for a link names its publisher and asks for an end it puts behind, or it is
    /// refused with no link named and nothing run, whether a query is named or the struct itself. One
    /// the library took once is read as the long struct though its bit of a link is cleared. Turned red
    /// by a struct taken with no publisher, by a refusal that leaves a link named, or by the bit alone
    /// read as an end.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_struct_that_stands_for_no_link_is_refused() {
        unsafe extern "C" fn ran(context: *mut c_void) {
            // SAFETY: the flag below.
            unsafe { *context.cast::<bool>() = true };
        }
        const NODE: u32 = ZEXT_AFTER_ANSWER_LINK | ZEXT_AFTER_ANSWER_PUTS;
        let mut run = false;
        // SAFETY: every field of the struct may be zero.
        let mut node: zext_after_answer_link_t = unsafe { core::mem::zeroed() };
        node.after.run = Some(ran);
        node.after.context = core::ptr::addr_of_mut!(run).cast();
        let node = core::ptr::addr_of_mut!(node);
        crate::query::tests::with_a_query_no_session_answers(|query| {
            for (query, awaits, code) in [
                (query, NODE, Z_ERR_NULL),
                (query, NODE | ZEXT_AFTER_ANSWER_OVER_SHORT, Z_ERR_NULL),
                (query, ZEXT_AFTER_ANSWER_LINK, Z_EINVAL),
                (query, NODE | ZEXT_AFTER_ANSWER_ROOM, Z_EINVAL),
                (query, ZEXT_AFTER_ANSWER_PUTS | wz_capi_port::HELD, Z_EINVAL),
                (core::ptr::null(), NODE, Z_EINVAL),
                (
                    core::ptr::null(),
                    ZEXT_AFTER_ANSWER_PUTS | wz_capi_port::HELD,
                    Z_ERR_NULL,
                ),
            ] {
                // SAFETY: a loan and a struct that live for the call.
                unsafe {
                    (*node).after.awaits = awaits;
                    (*node).link = 7;
                    let after = core::ptr::addr_of_mut!((*node).after);
                    assert_eq!(zext_interface_after_answer(query, after), code, "{awaits}");
                    let refused = awaits == NODE && !query.is_null();
                    if refused {
                        assert_eq!((*node).link, 0, "it names none");
                    }
                }
            }
        });
        assert!(!run);
    }

    /// A bit that names nothing is refused in a struct at the very end of its page, nothing read past
    /// it, the library's own bit (`wz_capi_port::HELD`) among them. Turned red by that bit read as one
    /// of the longer struct, whose next field is on a page no one may read.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_bit_that_names_nothing_is_refused_with_nothing_read_past_the_struct() {
        unsafe extern "C" fn never(_context: *mut c_void) {
            unreachable!("nothing is kept");
        }
        const SIZE: usize = core::mem::size_of::<zext_after_answer_t>();
        let align = core::mem::align_of::<zext_after_answer_t>();
        let held = wz_host_test_support::page_end::PageEnd::of(&[0; SIZE], align);
        let after = held.at().cast::<zext_after_answer_t>();
        // SAFETY: a whole struct of `held`'s bytes, all zero.
        unsafe { (*after).run = Some(never) };
        crate::query::tests::with_a_query_no_session_answers(|query| {
            for awaits in [
                ZEXT_AFTER_ANSWER_AGAIN << 1,
                wz_capi_port::HELD >> 1,
                wz_capi_port::HELD,
                wz_capi_port::HELD | ZEXT_AFTER_ANSWER_PUTS,
            ] {
                // SAFETY: a loan and a struct that live for the call.
                let code = unsafe {
                    (*after).awaits = awaits;
                    zext_interface_after_answer(query, after)
                };
                assert_eq!(code, Z_EINVAL, "{awaits:#x}");
            }
        });
    }

    /// A query lent and not kept names nobody, and the exchange with no query or no storage is refused, each
    /// with the storage as it was. Turned red by a name written into a query its callback still reads.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_query_that_is_not_kept_names_no_other() {
        let word = core::ptr::dangling_mut::<u32>().cast::<c_void>();
        // SAFETY: every field of an owned query and of the struct may be zero, and no name is let go of.
        let (mut names, mut after): (crate::query::z_owned_query_t, zext_after_answer_t) =
            unsafe { (core::mem::zeroed(), core::mem::zeroed()) };
        names.handle = word;
        let names = addr_of_mut!(names);
        after.awaits = ZEXT_AFTER_ANSWER_LINE;
        crate::query::tests::with_a_query_no_session_answers(|query| {
            for (query, context, code) in [
                (query, names.cast::<c_void>(), Z_EINVAL),
                (query, core::ptr::null_mut(), Z_ERR_NULL),
                (core::ptr::null(), names.cast(), Z_ERR_NULL),
            ] {
                after.context = context;
                // SAFETY: a loan, a struct and a query's storage that live for the call.
                let answered = unsafe { zext_interface_after_answer(query, &mut after) };
                assert_eq!(answered, code);
            }
        });
        // SAFETY: the storage above.
        assert_eq!(unsafe { (*names).handle }, word);
    }

    /// A null subscriber is refused before anything is read, and each answer of the engine has its
    /// own code. Turned red by a refusal read as `Z_OK`, or two refusals of one code.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_subscriber_told_first_answers_what_the_engine_did() {
        use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED};
        use wz_capi_port::RedeclareRefusal;
        // SAFETY: null is the case the door handles itself.
        assert_eq!(
            unsafe { zext_interface_tell_subscriber_first(core::ptr::null()) },
            Z_ERR_NULL
        );
        assert_eq!(told_code(Ok(())), Z_OK);
        assert_eq!(
            told_code(Err(RedeclareRefusal::Closed)),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            told_code(Err(RedeclareRefusal::Unsupported)),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(
            told_code(Err(RedeclareRefusal::Undeclared)),
            Z_ERR_ENTITY_UNKNOWN
        );
    }

    #[test]
    fn the_structs_have_the_layout_the_header_declares() {
        use core::mem::offset_of;
        let word = size_of::<usize>();
        assert_eq!(offset_of!(zext_interface_version_t, major), word);
        assert_eq!(offset_of!(zext_interface_version_t, reserved), word + 4);
        assert_eq!(size_of::<zext_interface_version_t>(), 2 * word);
        assert_eq!(
            offset_of!(zext_runtime_facts_t, message_catalog_entries),
            word
        );
        assert_eq!(
            offset_of!(zext_runtime_facts_t, e2e_supervised_streams),
            2 * word
        );
        assert_eq!(offset_of!(zext_runtime_facts_t, e2e_sender_slots), 3 * word);
        assert_eq!(
            offset_of!(zext_runtime_facts_t, instance_key_fields),
            4 * word
        );
        assert_eq!(
            offset_of!(zext_runtime_facts_t, instances_per_message),
            5 * word
        );
        assert_eq!(
            offset_of!(zext_runtime_facts_t, catalog_replay_depth_max),
            6 * word
        );
        assert_eq!(size_of::<zext_runtime_facts_t>(), 7 * word);
    }

    /// The runtime's facts are refused, with nothing written, for no struct and for one smaller
    /// than this version's.
    #[test]
    fn the_runtime_facts_are_refused_for_a_struct_this_version_does_not_fill() {
        let blank = zext_runtime_facts_t {
            struct_size: size_of::<zext_runtime_facts_t>() - 1,
            message_catalog_entries: 7,
            e2e_supervised_streams: 7,
            e2e_sender_slots: 7,
            instance_key_fields: 7,
            instances_per_message: 7,
            catalog_replay_depth_max: 7,
        };
        let mut facts = blank;
        // SAFETY: a local the door may write, and a null pointer.
        unsafe {
            assert_eq!(zext_interface_runtime_facts(&mut facts), Z_EINVAL);
            assert_eq!(
                zext_interface_runtime_facts(core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
        assert_eq!(facts, blank);
    }

    /// The facts are the rows the process lends its machines, every row of this version.
    #[test]
    fn the_runtime_facts_are_the_rows_the_process_lends() {
        let mut facts = zext_runtime_facts_t {
            struct_size: size_of::<zext_runtime_facts_t>(),
            message_catalog_entries: 0,
            e2e_supervised_streams: 0,
            e2e_sender_slots: 0,
            instance_key_fields: 0,
            instances_per_message: 0,
            catalog_replay_depth_max: 0,
        };
        // SAFETY: a local the door may write.
        assert_eq!(unsafe { zext_interface_runtime_facts(&mut facts) }, Z_OK);
        let rows = wz_session_core::process_limits::held_rows();
        assert_eq!(
            facts,
            zext_runtime_facts_t {
                struct_size: size_of::<zext_runtime_facts_t>(),
                message_catalog_entries: rows.message_catalog_entries,
                e2e_supervised_streams: rows.e2e_supervised_streams,
                e2e_sender_slots: rows.e2e_sender_slots(),
                instance_key_fields: rows.instance_key_fields(),
                instances_per_message: rows.instances_per_message(),
                catalog_replay_depth_max: rows.catalog_replay_depth_max,
            }
        );
    }

    #[test]
    fn the_function_named_by_the_major_version_answers_it() {
        assert_eq!(zext_interface_major_3(), ZEXT_INTERFACE_MAJOR);
        assert_eq!(
            ZEXT_INTERFACE_MAJOR, 3,
            "a new major version renames zext_interface_major_3 with its number"
        );
    }

    #[test]
    fn the_version_is_written_for_a_caller_that_states_its_size() {
        let mut version = zext_interface_version_t {
            struct_size: size_of::<zext_interface_version_t>(),
            major: 0,
            minor: 0,
            reserved: [7; core::mem::size_of::<usize>() - 4],
        };
        // SAFETY: a local the door may write.
        assert_eq!(unsafe { zext_interface_version(&mut version) }, Z_OK);
        assert_eq!(
            version,
            zext_interface_version_t {
                struct_size: size_of::<zext_interface_version_t>(),
                major: ZEXT_INTERFACE_MAJOR,
                minor: ZEXT_INTERFACE_MINOR,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            }
        );
    }

    #[test]
    fn a_struct_smaller_than_this_version_s_is_refused_and_left_as_it_was() {
        let stale = zext_interface_version_t {
            struct_size: size_of::<zext_interface_version_t>() - 1,
            major: 9,
            minor: 9,
            reserved: [9; core::mem::size_of::<usize>() - 4],
        };
        let mut version = stale;
        // SAFETY: a local the door may write, and a null pointer.
        unsafe {
            assert_eq!(zext_interface_version(&mut version), Z_EINVAL);
            assert_eq!(zext_interface_version(core::ptr::null_mut()), Z_ERR_NULL);
        }
        assert_eq!(version, stale);
    }

    #[test]
    fn a_later_caller_s_larger_struct_is_told_how_much_was_written() {
        #[repr(C)]
        struct Later {
            version: zext_interface_version_t,
            added: u32,
        }
        let mut later = Later {
            version: zext_interface_version_t {
                struct_size: size_of::<Later>(),
                major: 0,
                minor: 0,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            },
            added: 0xdead_beef,
        };
        // SAFETY: the caller's struct is writable for the size it states.
        assert_eq!(unsafe { zext_interface_version(&mut later.version) }, Z_OK);
        assert_eq!(
            later.version.struct_size,
            size_of::<zext_interface_version_t>()
        );
        assert_eq!(later.version.major, ZEXT_INTERFACE_MAJOR);
        assert_eq!(
            later.added, 0xdead_beef,
            "a field this version has not is untouched"
        );
    }

    #[cfg(feature = "query")]
    #[test]
    fn the_facts_of_no_session_are_refused_and_nothing_is_written() {
        let blank = zext_session_facts_t {
            struct_size: size_of::<zext_session_facts_t>(),
            querier_max_pending_queries: 7,
            replay_depth_max: 7,
            closed: true,
            replay_reply_shape: 7,
            replay_serve_holds_sends: true,
            replay_live_before_answer: 7,
            targeted_query: true,
            targeted_publication: true,
            entity_link_restriction: true,
            publisher_admission_retry: true,
            link_peer_carried: true,
            reserved: [7; core::mem::size_of::<usize>() - 1],
        };
        let mut facts = blank;
        // SAFETY: a local the doors may write, a null session and a gravestone's loan.
        unsafe {
            let mut gravestone: crate::session::z_owned_session_t = core::mem::zeroed();
            crate::session::z_internal_session_null(&mut gravestone);
            assert_eq!(
                zext_interface_session_facts(core::ptr::null(), &mut facts),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_interface_session_facts(
                    crate::session::z_session_loan(&gravestone),
                    &mut facts
                ),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_interface_session_facts(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            facts.struct_size = blank.struct_size - 1;
            assert_eq!(
                zext_interface_session_facts(core::ptr::null(), &mut facts),
                Z_EINVAL,
                "the size is judged before the session"
            );
        }
        assert_eq!(
            facts,
            zext_session_facts_t {
                struct_size: blank.struct_size - 1,
                ..blank
            }
        );
    }

    /// The facts a transfer endpoint's binding reads of a session are written in the one library and
    /// in the core alone alike: the core alone links no binding, and the doors' library binds over
    /// these facts, so a core that wrote them off would refuse every binding made there. Turned red
    /// by a core that writes `link_peer_carried` or `targeted_publication` only where it links the
    /// binding itself, run in the core alone's form (`--cfg wz_additional_apart`). The session is the simulated
    /// world's listening one: what is read is the session's, not a host link's.
    #[cfg(all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity",
        feature = "peer",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "time-base"
    ))]
    #[test]
    fn the_facts_a_transfer_binding_reads_are_written_whichever_library_binds() {
        use crate::session::z_session_loan;
        use crate::sim_world::World;

        // The engine names each link's node, so a fact written off is the core's omission.
        const { assert!(crate::link_peer::CARRIED) };
        let world = World::new();
        let mut listening = world.listening();
        // SAFETY: a session of the world's, open until the world closes it below, and a local
        // struct the door writes.
        unsafe {
            let mut facts: zext_session_facts_t = core::mem::zeroed();
            facts.struct_size = size_of::<zext_session_facts_t>();
            assert_eq!(
                zext_interface_session_facts(z_session_loan(listening.place()), &mut facts),
                Z_OK
            );
            let handle =
                session_handle(z_session_loan(listening.place())).expect("an open session");
            assert!(facts.link_peer_carried, "the link peer is carried");
            assert_eq!(
                facts.targeted_publication,
                handle.ext.policy.targeted_publication(),
                "targeted publication is the session's policy"
            );
        }
        assert_eq!(world.close(&mut listening), Z_OK);
    }

    /// The facts say which of the two statements a put may carry the session keeps: a set of links
    /// where its `entity-link-restriction` is on and the build has the doors that state one, whatever
    /// else turned on the engine's numbering of links and the policy with it, a retry where its
    /// `publisher-admission-retry` is on and the engine carries one out, each by its own policy.
    /// Turned red by a fact read of the other's policy, by one written on for a policy that is off,
    /// or by a retry said to be kept by a build that carries none and has the policy on.
    #[cfg(all(
        wz_session_facts,
        feature = "peer",
        feature = "config-policy",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "connectivity",
        feature = "time-base"
    ))]
    #[test]
    fn the_facts_say_which_statements_the_session_keeps() {
        use crate::config_policy::zext_config_set_policy;
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        use crate::session::z_session_loan;
        use crate::sim_world::World;
        use wz_session_core::policy::EntityLinkRestriction;
        use wz_session_core::policy_binding::PolicyValue;

        let sets = cfg!(feature = "switch-doors");
        let policy_of_sets = EntityLinkRestriction::DOMAIN.contains(EntityLinkRestriction::On);
        let retries = cfg!(feature = "publish-retry") && wz_capi_coop::CARRIES_ADMISSION_RETRY;
        let value = |on| if on { c"on" } else { c"off" };
        for (links, retry) in [(false, false), (true, false), (false, true), (true, true)] {
            let world = World::new();
            world.configure_next_open(move |config| {
                // SAFETY: the config of the world's next open, loaned mutably, and live strings.
                let stated = unsafe {
                    [
                        (c"entity-link-restriction", links),
                        (c"publisher-admission-retry", retry),
                    ]
                    .map(|(policy, on)| {
                        zext_config_set_policy(config, policy.as_ptr(), value(on).as_ptr())
                    })
                };
                // A build whose engine keeps no sets has no value of their policy to state.
                let of_links = if policy_of_sets {
                    Z_OK
                } else {
                    Z_ERR_CONFIG_INVALID_VALUE
                };
                assert_eq!(stated, [of_links, Z_OK], "links {links}, retry {retry}");
            });
            let mut session = world.listening();
            // SAFETY: a session of the world's, open until the world closes it below, and a local
            // struct the door writes.
            let facts = unsafe {
                let mut facts: zext_session_facts_t = core::mem::zeroed();
                facts.struct_size = size_of::<zext_session_facts_t>();
                assert_eq!(
                    zext_interface_session_facts(z_session_loan(session.place()), &mut facts),
                    Z_OK
                );
                facts
            };
            assert_eq!(
                (
                    facts.entity_link_restriction,
                    facts.publisher_admission_retry
                ),
                (links && sets, retry && retries),
                "links {links}, retry {retry}"
            );
            assert_eq!(world.close(&mut session), Z_OK);
        }
    }

    #[cfg(feature = "query")]
    #[test]
    fn a_quota_is_written_as_a_count_whose_zero_is_no_bound() {
        assert_eq!(count_of_quota(Quota::UNBOUNDED), 0);
        assert_eq!(count_of_quota(Quota::at_most(7)), 7);
        assert_eq!(count_of_quota(Quota::at_most(1)), 1);
    }

    #[test]
    fn a_payload_is_viewed_in_place() {
        let mut payload: crate::abi::z_owned_bytes_t = unsafe { core::mem::zeroed() };
        let text = b"frame";
        let mut data = core::ptr::null::<u8>();
        let mut len = usize::MAX;
        // SAFETY: locals the doors may write; the payload is dropped before it goes.
        unsafe {
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut payload, text.as_ptr(), text.len()),
                Z_OK
            );
            let loaned = crate::bytes::z_bytes_loan(&payload);
            assert_eq!(zext_interface_bytes_view(loaned, &mut data, &mut len), Z_OK);
            assert_eq!(core::slice::from_raw_parts(data, len), text);
            assert_eq!(
                data,
                bytes_ref(loaned).expect("a payload").as_slice().as_ptr(),
                "the view is the payload's own buffer"
            );
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut payload));
        }
    }

    /// A payload of more than one piece lies in no one view: refused as the contiguous view
    /// refuses it, with an empty view. Turned red by a view of the first piece alone.
    #[test]
    fn a_payload_of_pieces_is_refused_a_view() {
        let mut chain =
            crate::bytes::ChainWriter::of(crate::bytes::ByteBuf::copy_of(b"ab").expect("room"));
        chain
            .append(crate::bytes::ByteBuf::copy_of(b"cd").expect("room"))
            .expect("room");
        let mut payload = crate::abi::z_owned_bytes_t::null_value();
        let stale = 0u8;
        let mut data: *const u8 = &stale;
        let mut len = 9usize;
        // SAFETY: locals the doors may write; the payload is dropped before it goes.
        unsafe {
            assert_eq!(
                crate::bytes::store_owned_bytes(&mut payload, Ok(chain.finish())),
                Z_OK
            );
            let loaned = crate::bytes::z_bytes_loan(&payload);
            assert_eq!(
                zext_interface_bytes_view(loaned, &mut data, &mut len),
                crate::result::Z_EINVAL
            );
            assert!(data.is_null());
            assert_eq!(len, 0);
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut payload));
        }
    }

    #[test]
    fn no_payload_is_refused_with_an_empty_view() {
        let stale = 0u8;
        let mut data: *const u8 = &stale;
        let mut len = 9usize;
        // SAFETY: locals the door may write, and null pointers.
        unsafe {
            assert_eq!(
                zext_interface_bytes_view(core::ptr::null(), &mut data, &mut len),
                Z_ERR_NULL
            );
            assert!(data.is_null());
            assert_eq!(len, 0);
        }
    }

    /// With one of the two places null the other is written the empty view all the same, so a
    /// program that reads it finds no stale view. Turned red by a door that answers the null
    /// place before it writes the other.
    #[test]
    fn a_view_asked_without_one_place_empties_the_other() {
        let stale = 0u8;
        let mut data: *const u8 = &stale;
        let mut len = 9usize;
        // SAFETY: locals the door may write, and null pointers.
        unsafe {
            assert_eq!(
                zext_interface_bytes_view(core::ptr::null(), core::ptr::null_mut(), &mut len),
                Z_ERR_NULL
            );
            assert_eq!(len, 0);
            assert_eq!(
                zext_interface_bytes_view(core::ptr::null(), &mut data, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert!(data.is_null());
        }
    }

    /// Whether the engine's waits find the thread inside a callback; `None` in a build with none of
    /// them.
    fn marked() -> Option<bool> {
        #[cfg(wz_bodies_noted)]
        {
            use wz_capi_port::EngineCallbacks;
            Some(crate::callbacks::PicoCallbacks::runs_callback_here())
        }
        #[cfg(not(wz_bodies_noted))]
        None
    }

    /// The body runs once, inside the mark of its thread for the engine's waits where they are
    /// built, which ends with it. Turned red by a door that does not run the body, or one that marks
    /// nothing.
    #[test]
    fn the_body_runs_as_a_callback_and_the_mark_is_gone_after() {
        unsafe extern "C" fn probe(context: *mut c_void) {
            *context.cast::<bool>() = marked().is_none_or(|marked| marked);
        }
        let mut inside = false;
        let unmarked = || marked().is_none_or(|marked| !marked);
        assert!(unmarked(), "CONTROL: no mark before");
        // SAFETY: the probe writes the local it is handed, for the call.
        let code = unsafe {
            zext_interface_run_in_callback(
                Some(probe),
                core::ptr::addr_of_mut!(inside).cast::<c_void>(),
            )
        };
        assert_eq!(code, Z_OK);
        assert!(inside, "the body ran, inside the mark");
        assert!(unmarked(), "the mark ends with the body");
        // SAFETY: no body is named.
        assert_eq!(
            unsafe { zext_interface_run_in_callback(None, core::ptr::null_mut()) },
            Z_ERR_NULL
        );
    }

    /// A token for a door's own gets is made with none of the program's pools held, reaches its clones
    /// with a cancel as any token does, and is refused with no place to write it. Turned red by a token
    /// taken of the pools, which this crate's tests refuse to a test that holds none of them.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_token_of_a_door_is_none_of_the_programs() {
        use crate::cancellation::{
            z_cancellation_token_cancel, z_cancellation_token_clone, z_cancellation_token_drop,
            z_cancellation_token_is_cancelled, z_cancellation_token_loan,
            z_cancellation_token_loan_mut, z_cancellation_token_move, z_owned_cancellation_token_t,
        };
        // SAFETY: zeroed tokens are the null ones, which the doors write, each dropped once.
        unsafe {
            let mut token: z_owned_cancellation_token_t = core::mem::zeroed();
            let mut clone: z_owned_cancellation_token_t = core::mem::zeroed();
            assert_eq!(
                zext_interface_cancellation_token_new(core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(zext_interface_cancellation_token_new(&mut token), Z_OK);
            assert_eq!(
                z_cancellation_token_clone(&mut clone, z_cancellation_token_loan(&token)),
                Z_OK
            );
            assert!(!z_cancellation_token_is_cancelled(
                z_cancellation_token_loan(&clone)
            ));
            assert_eq!(
                z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut token)),
                Z_OK
            );
            assert!(z_cancellation_token_is_cancelled(
                z_cancellation_token_loan(&clone)
            ));
            z_cancellation_token_drop(z_cancellation_token_move(&mut token));
            z_cancellation_token_drop(z_cancellation_token_move(&mut clone));
        }
    }

    /// Each role runs its body once with its context and answers what it answered, whatever that is;
    /// no body and a role that is none of the three run nothing and are the program's refusals.
    /// Turned red by a role that changes the answer, by a body run for a role this version does not
    /// know, or by either refusal answered with the other's code.
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_call_runs_its_body_once_in_each_role_and_in_no_other() {
        use crate::call_cause::last;

        #[derive(Default)]
        struct Body {
            runs: u32,
            answers: ZResult,
        }
        unsafe extern "C" fn body(context: *mut c_void) -> ZResult {
            let body = &mut *context.cast::<Body>();
            body.runs += 1;
            body.answers
        }
        wz_session_core::write_failure::in_callback(|| {
            for role in [
                ZEXT_INTERFACE_CALL_PROGRAM,
                ZEXT_INTERFACE_CALL_STEP,
                ZEXT_INTERFACE_CALL_ASIDE,
            ] {
                for answers in [Z_OK, 7, Z_EINVAL] {
                    let mut asked = Body { runs: 0, answers };
                    // SAFETY: the body reads the local it is handed, for the call.
                    let code = unsafe {
                        zext_interface_call(role, Some(body), core::ptr::addr_of_mut!(asked).cast())
                    };
                    assert_eq!((code, asked.runs), (answers, 1), "role {role}");
                }
            }
            let before = last().serial;
            for role in [3, u8::MAX] {
                let mut asked = Body::default();
                // SAFETY: as above.
                let code = unsafe {
                    zext_interface_call(role, Some(body), core::ptr::addr_of_mut!(asked).cast())
                };
                assert_eq!((code, asked.runs), (Z_EINVAL, 0), "role {role}");
            }
            assert_eq!((last().result, last().serial), (Z_EINVAL, before + 2));
            for role in [ZEXT_INTERFACE_CALL_STEP, u8::MAX] {
                // SAFETY: no body is named.
                let code = unsafe { zext_interface_call(role, None, core::ptr::null_mut()) };
                assert_eq!(code, Z_ERR_NULL, "role {role}");
            }
            assert_eq!((last().result, last().serial), (Z_ERR_NULL, before + 4));
        });
    }

    /// A hold outlives the program's own reference and reads the program's time as wrapping
    /// milliseconds; a null loan, the gravestone and a null out are refused by name. Turned red by
    /// a hold that is not a reference of its own (the read after the program's drop), or a
    /// reading not derived from the program's nanoseconds.
    #[cfg(feature = "time-base")]
    #[test]
    fn a_hold_of_the_time_base_reads_its_time_in_wrapping_milliseconds() {
        use crate::time_base::{
            zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan, zext_time_base_move,
            zext_time_base_new_in, zext_time_base_storage_size, zext_time_base_t,
        };
        use core::sync::atomic::{AtomicU64, Ordering};
        use wz_host_test_support::program_storage::ProgramStorage;

        unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
            (*context.cast_const().cast::<AtomicU64>()).load(Ordering::SeqCst)
        }

        let now = AtomicU64::new((u64::from(u32::MAX) + 7) * 1_000_000 + 999_999);
        let calls = zext_time_base_t {
            struct_size: size_of::<zext_time_base_t>(),
            context: core::ptr::addr_of!(now).cast_mut().cast::<c_void>(),
            now_ns: Some(now_ns),
            drop: None,
        };
        // SAFETY: locals the doors may write, a time base whose context outlives every hold.
        unsafe {
            let storage = ProgramStorage::leaked(zext_time_base_storage_size);
            let mut program: zext_owned_time_base_t = core::mem::zeroed();
            assert_eq!(
                zext_time_base_new_in(&mut program, storage.at(), storage.bytes(), &calls),
                Z_OK
            );
            let mut held: zext_owned_time_base_t = core::mem::zeroed();
            assert_eq!(
                zext_interface_time_base_hold(zext_time_base_loan(&program), &mut held),
                Z_OK
            );
            zext_time_base_drop(zext_time_base_move(&mut program));
            let mut ms = 0u32;
            assert_eq!(
                zext_interface_time_base_now_ms32(zext_time_base_loan(&held), &mut ms),
                Z_OK
            );
            assert_eq!(ms, 6, "whole milliseconds, wrapped at 2^32");
            assert_eq!(
                zext_interface_time_base_now_ms32(zext_time_base_loan(&program), &mut ms),
                Z_ERR_NULL,
                "the gravestone"
            );
            assert_eq!(
                zext_interface_time_base_now_ms32(core::ptr::null(), &mut ms),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_interface_time_base_now_ms32(
                    zext_time_base_loan(&held),
                    core::ptr::null_mut()
                ),
                Z_ERR_NULL
            );
            let mut again: zext_owned_time_base_t = core::mem::zeroed();
            assert_eq!(
                zext_interface_time_base_hold(zext_time_base_loan(&program), &mut again),
                Z_ERR_NULL,
                "no hold of the gravestone"
            );
            assert_eq!(
                zext_interface_time_base_hold(zext_time_base_loan(&held), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            zext_time_base_drop(zext_time_base_move(&mut held));
        }
    }

    /// The 64-bit reading is the program's nanoseconds in whole milliseconds, past the point the
    /// 32-bit reading wraps; a null loan, the gravestone and a null out are refused with nothing
    /// written. Turned red by a reading that wraps or rounds up, or one written on a refusal.
    #[cfg(all(feature = "time-base", feature = "transfer-endpoint"))]
    #[test]
    fn the_time_base_reads_in_whole_milliseconds_of_64_bits() {
        use crate::time_base::{
            zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan, zext_time_base_move,
            zext_time_base_new_in, zext_time_base_storage_size, zext_time_base_t,
        };
        use core::sync::atomic::{AtomicU64, Ordering};
        use wz_host_test_support::program_storage::ProgramStorage;

        unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
            (*context.cast_const().cast::<AtomicU64>()).load(Ordering::SeqCst)
        }

        let now = AtomicU64::new((u64::from(u32::MAX) + 7) * 1_000_000 + 999_999);
        let calls = zext_time_base_t {
            struct_size: size_of::<zext_time_base_t>(),
            context: core::ptr::addr_of!(now).cast_mut().cast::<c_void>(),
            now_ns: Some(now_ns),
            drop: None,
        };
        // SAFETY: locals the doors may write, a time base whose context outlives it.
        unsafe {
            let storage = ProgramStorage::leaked(zext_time_base_storage_size);
            let mut program: zext_owned_time_base_t = core::mem::zeroed();
            assert_eq!(
                zext_time_base_new_in(&mut program, storage.at(), storage.bytes(), &calls),
                Z_OK
            );
            let mut ms = 0u64;
            assert_eq!(
                zext_interface_time_base_now_ms64(zext_time_base_loan(&program), &mut ms),
                Z_OK
            );
            assert_eq!(
                ms,
                u64::from(u32::MAX) + 7,
                "whole milliseconds, not wrapped"
            );
            let mut untouched = 9u64;
            assert_eq!(
                zext_interface_time_base_now_ms64(core::ptr::null(), &mut untouched),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_interface_time_base_now_ms64(
                    zext_time_base_loan(&program),
                    core::ptr::null_mut()
                ),
                Z_ERR_NULL
            );
            zext_time_base_drop(zext_time_base_move(&mut program));
            assert_eq!(
                zext_interface_time_base_now_ms64(zext_time_base_loan(&program), &mut untouched),
                Z_ERR_NULL,
                "the gravestone"
            );
            assert_eq!(untouched, 9, "nothing written on a refusal");
        }
    }
}
