// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The get (querier) half of the pico query plane: `z_closure_reply`,
//! `z_get` / `z_get_with_parameters_substr`, `z_get_options_t`, and the
//! loaned-reply accessors.
//!
//! The responder half is [`crate::query`]; this is its querier twin. A C `z_get`
//! fans ONE wz `Session::query` per connected face (pico's "a get goes to the
//! session's whole peer set") and threads every face's replies back into the one
//! C reply closure.
//!
//! ## Completion is the drop of the get's one callback
//!
//! pico signals a get's completion by running the reply closure's
//! `drop(context)` once, when no further reply can arrive
//! (`_z_query`/`_z_trigger_query_reply_final`, and `_z_drop_handler_execute`
//! directly when `remaining_finals == 0`, `src/net/primitives.c:560-562`). Here
//! the engine is handed the get's one callback, which it drops once, when the
//! get is over (`wz_capi_port::SessionApi::get`): once its last leg ended and its
//! issue returned, or within the call for a get that reached nobody or was
//! refused. The cooperative engine is handed the get's C closure's own parts
//! (`reply_callback`), whose drop is the C `drop(context)`, with how its end is
//! told where the program asked for it: the engine's row of the get is all of it.
//! On the tokio engine a told get lies in a place of its session's (`GetPlace`,
//! `crate::get_row::GetRecord`), which keeps how its end is told, and is handed a
//! callback over the place, whose drop gives the place back.
//!
//! The legs are the engine's to count, where they are its fact: the cooperative
//! engine keeps one row a get, which its legs and its asker's own leg hold; the
//! tokio engine asks each face a query of its own, each holding a count of the
//! one callback. A face that dies mid-flight drops its pending entry, and its leg
//! with it, so no path waits for a Final that will not come, and none has to wait
//! for a deadline to conclude the get is over.
//!
//! The door reads nothing of the get once it has handed the callback over: the
//! engine may have ended the get, and given its place back, before it returns.
//!
//! ## CONSOLIDATION — the gap is CLOSED, and one divergence remains (R311y321)
//!
//! **RETRACTED.** Everything this section said before R311y321 rested on
//! "`consolidation` is transmitted on the wire and has NO client-side effect
//! here", and that is no longer true. `wz-session-core::reply_sink` now carries
//! an `alloc`-gated `ConsolidatingSink<S: ReplySink>` decorator on the
//! R311gb-3c [`ReplySink`][wz_session_core::reply_sink::ReplySink] seam, and
//! `Session::query` installs it with the query's own mode. The old text is not
//! amended in place because it was load-bearing in the wrong direction: it told
//! the reader NOT to trust the mode.
//!
//! What is true now:
//!
//! - **LATEST works, and that closes the C API's DEFAULT path.**
//!   `z_get_options_default` is `Z_CONSOLIDATION_MODE_AUTO`
//!   (`vendor/zenoh-pico/src/api/api.c:1725` -> `:462` -> `:446`); this crate
//!   resolves AUTO -> LATEST exactly as pico's `primitives.c:567-573` does
//!   (`_time=` in the selector -> NONE, else LATEST); wz caches per keyexpr and
//!   flushes at the terminal final, as pico does (`query.c:143-172` stores,
//!   `:239-247` flushes). A stock `z_get` against two queryables answering ONE
//!   key now delivers **one** reply through this crate, as it does through pico.
//!
//! - **MONOTONIC now DIVERGES from pico, deliberately.** wz suppresses a stale
//!   reply — it forwards only when the arrival is at least as recent as the last
//!   one forwarded for that keyexpr. **pico forwards every reply under
//!   MONOTONIC**: its `drop` flag gates only the cache store, never the callback
//!   at `query.c:179` (`if (_consolidation != Z_CONSOLIDATION_MODE_LATEST)
//!   callback(...)`), which makes pico's MONOTONIC observably identical to NONE
//!   and its cache dead weight. wz follows ZENOH here
//!   (`zenoh/src/api/session.rs` @ `ConsolidationMode::Monotonic => {`: the arm
//!   returns no callback for a stale reply).
//!
//!   The pre-y321 text asserted "`MONOTONIC` is NOT part of this gap ... wz
//!   matches" — true when wz applied nothing, and now false BY CHOICE. A C
//!   caller that relinks a pico app against wz and uses
//!   `Z_CONSOLIDATION_MODE_MONOTONIC` will see stale replies suppressed where
//!   pico delivered them. The wire is unaffected (both emit the MONOTONIC byte;
//!   pico's encode predicate is `_consolidation != Z_CONSOLIDATION_MODE_DEFAULT`,
//!   `codec/message.c:402-412`).
//!
//!   **Why diverge rather than mirror.** Preserving pico's behaviour needs the
//!   wire ext and the local mode to be settable INDEPENDENTLY — pico puts
//!   MONOTONIC on the wire, so "pico-faithful" means wire=MONOTONIC with no
//!   local effect, which `with_consolidation` cannot express. That would mean a
//!   new public axis on `QueryOptions` existing solely for this quirk, to
//!   preserve what reads as an upstream bug (the `drop` pico computes and then
//!   ignores). wz's north star is a zenoh+pico SUPERSET, not a pico mirror: a
//!   MONOTONIC that cannot suppress anything is a mode in name only. Named here
//!   rather than silently absorbed.
//!
//! no-alloc LATEST is a NAMED NON-divergence rather than a gap: pico's cache is
//! unbounded HEAP (`~/zenoh-pico/src/collections/list.c:262`), so there is no
//! no-alloc design to port — pico's "MCU" profile has an allocator and wz's
//! no-alloc profile is a strictly stronger target the reference never had.
//!
//! The inventory's `query-consolidation` atom claimed `C=indep reply dedup`;
//! R311y296 corrected that reason to say what is actually built (the Q_C wire
//! ext) and what is not, rather than leave the SSOT asserting a behaviour no
//! code implements. The atom stays `active` — that is right on the A3 invariant,
//! since the ext IS a real cfg knob gating real code — because the A3 grammar
//! has no "active but half-built" tag (its `PARTIAL` tag requires `reserved`,
//! and a reserved atom must have zero cfg sites, which this one does not). The
//! honesty therefore lives in the reason's prose and here, not in a status flip.
//!
//! ## What is deliberately NOT exported, and why that is loud
//!
//! Same principle as the responder half: a symbol this round cannot honour is
//! withheld so the C program fails at LINK time rather than silently misbehaving.
//!
//! - The **owned-reply family** (`z_reply_clone` / `z_reply_take_from_loaned` /
//!   the `z_owned_reply_t` ownership set) — pico's channel handlers
//!   (`include/zenoh-pico/api/handlers.h`, e.g. `z_fifo_channel_reply_new`) are
//!   `static inline` and call it, so exporting it without the retained-reply
//!   seam would make every channel-based get compile, link, and then silently
//!   drop its replies. Same argument, same seam, as the owned-QUERY family.
//! - `z_reply_err_encoding` → `z_loaned_encoding_t` (the encoding family this
//!   round does not build).
//!
//! `z_reply_replier_id` looks like a third but is not: it is
//! `#ifdef Z_FEATURE_UNSTABLE_API` (`primitives.h:2720-2731`) and that flag
//! defaults to 0 (`vendor/zenoh-pico/cmake/feature_config.cmake` @
//! `set(Z_FEATURE_UNSTABLE_API 0`), so a default build has no
//! such symbol to match — the same reason `z_queryable_id` was not a gap in R3a.
//!
//! The **querier family** (`z_declare_querier` / `z_querier_get`) is withheld
//! and NAMED: it is not a bound get. pico's querier owns a DECLARED entity —
//! `_z_declare_querier` emits a `Declare(DeclareQuerier)` so matching queryables
//! learn of it ahead of any query, and `z_querier_get` reuses that declaration's
//! id. wz has no querier declaration to bind (no `DeclareQuerier` emit path), so
//! mapping it onto a repeated `z_get` would produce a querier that never
//! declares — observably different on the wire for anything watching matching
//! status. That is a real seam, not a cost, and it is a follow-up round.

use core::ffi::c_void;
use wz_capi_port::lodge::Strong;

use wz_capi_port::cancellation::{CancellationToken, TokenRef};
use wz_capi_port::Refusal;
// The cooperative engine is its own type, so its operations are the trait's methods in scope; the
// tokio engine is a trait object, whose methods need no import.
use wz_capi_port::SessionApi as _;
use wz_session_core::byte_run::ReplyRun;
use wz_session_core::policy::HeldPayloadPieces;

use crate::bytes::ByteBuf;
use wz_session_core::link_restriction::{EntityLinks, LinkRestriction};
use wz_session_core::locality::Locality;
use wz_session_core::peer_target::NodeFallback;
use wz_session_core::query_mode::{ConsolidationMode, QueryTarget};
use wz_session_core::query_parts::{QueryAsk, QueryParts};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sample::{EncodingRef, QosLevel};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;

use crate::abi::{z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::door_links::DoorLinks;
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::keyexpr::wire_key_of;
use crate::option_defaults::{write_defaults, Defaults};
use crate::option_fields::{field, field_at};
use crate::pubsub::{z_loaned_sample_t, SampleMarshal, SampleParts};
use crate::refusal::{refusal_code, Door};
use crate::reply_keyexpr::{parameters_has_anyke, z_reply_keyexpr_t};
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::{z_loaned_session_t, EngineHold};
use wz_capi_port::WireKey;

// The reply's closure, the owned error and the values a get states are in every build; a get's are
// these.
pub use crate::lent_reply::*;
pub use crate::query_values::*;

/// pico `Z_GET_TIMEOUT_DEFAULT` = 10000 ms
/// (`~/zenoh-pico/include/zenoh-pico/config.h.in:208`).
///
/// Load-bearing, and NOT interchangeable with "no timeout": pico's `z_get`
/// rewrites `timeout_ms == 0` to this value before issuing
/// (`src/api/api.c:1762-1764`), so in pico 0 means "default", never "infinite".
///
/// R311y326 — wz now agrees on this build. `QueryOptions::effective_timeout_ms`
/// resolves `timeout_ms == 0` to `DEFAULT_QUERY_TIMEOUT_MS`, and this crate
/// composes `query-timeout` (Cargo.toml), so C's `0` would resolve to the same
/// 10s whether or not `get_timeout_ms` rewrote it. This doc previously said
/// wz's `0` meant the OPPOSITE (never-expire, leaking the pending entry) — that
/// held only before y326 and only on a `query-timeout`-off build. The rewrite in
/// `get_timeout_ms` is now belt-and-suspenders on this build; see there for
/// the half that is still load-bearing (the `u64 -> u32` saturation).
pub const Z_GET_TIMEOUT_DEFAULT: u64 = 10_000;

/// A reply as its accessors read it, the one a callback is lent and the head of a kept one
/// ([`KeptReply`]): its sample, which holds the value of an Ok reply and the payload and encoding
/// of an error alike, as zenoh-pico's reply holds the sample or the error in one place
/// (`vendor/zenoh-pico/include/zenoh-pico/net/reply.h` @ `typedef struct _z_reply_data_t {`).
/// The `z_reply_ok` arm reuses [`SampleMarshal`] because it must hand back a
/// `z_loaned_sample_t`, so the sample accessors serve this plane unchanged.
///
/// A lent reply is valid for exactly the duration of one `call`, the same scope pico gives its
/// own loaned reply. Using the pointer afterwards, or from another thread, is undefined behaviour
/// in pico too. No tripwire is added for that, for the reason [`crate::query::QueryMarshal`]
/// records: after the frame dies, READING a validity flag is itself the use-after-free it was
/// meant to intercept.
#[repr(C)]
pub(crate) struct ReplyMarshal {
    /// The sample the reply carries: the Put/Del body, or the error's payload and encoding.
    sample: SampleMarshal,
    is_ok: bool,
    /// The node and entity the Response names in its responder extension, all zero for a
    /// Response that names none: what `z_reply_replier_id` answers. Not the sample's source,
    /// which a router or a queryable stating its own source info makes another node's.
    #[cfg(feature = "unstable-api")]
    replier: crate::entity::z_entity_global_id_t,
    /// The owned replies that hold a kept reply, each clone of it one more; none for the marshal a
    /// callback is lent, which no owned reply holds.
    holders: Holders,
}

/// A reply kept past its callback, behind a `z_owned_reply_t` or a `z_owned_reply_err_t`: its
/// marshal first, at the address their loans hand out, viewing the parts it holds.
#[repr(C)]
pub(crate) struct KeptReply {
    marshal: ReplyMarshal,
    parts: SampleParts,
}

/// How many owned replies hold one kept reply ([`ReplyMarshal::holders`]). A kept reply's parts
/// are written once, where it is kept, and only read after, so its clones share it: every owned
/// reply of it is the one object, given back at the last owner's drop, as zenoh-pico's reply
/// clone counts its payload rather than copying it. A library of one thread
/// (`single-thread`) counts with a plain word, as nothing else reads it: a marshal holds raw
/// pointers, so it is neither `Send` nor `Sync` and no count of it crosses a thread in Rust.
struct Holders(
    #[cfg(not(feature = "single-thread"))] core::sync::atomic::AtomicU32,
    #[cfg(feature = "single-thread")] core::cell::Cell<u32>,
);

impl Holders {
    /// `held` owners: none for a lent marshal, one for a kept one.
    const fn of(held: u32) -> Self {
        #[cfg(not(feature = "single-thread"))]
        return Self(core::sync::atomic::AtomicU32::new(held));
        #[cfg(feature = "single-thread")]
        return Self(core::cell::Cell::new(held));
    }

    /// One owner more of a kept reply: `false` for a lent marshal, which no owner holds, and
    /// `Z_ERR_OVERFLOW` past the most owners the count holds.
    fn hold_once_more(&self) -> Result<bool, ZResult> {
        #[cfg(not(feature = "single-thread"))]
        {
            use core::sync::atomic::Ordering;
            // A kept reply's count is at least the one of the owner whose loan this is, so a lent
            // marshal, of none, is the only one read at zero.
            if self.0.load(Ordering::Relaxed) == 0 {
                return Ok(false);
            }
            self.0
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                    held.checked_add(1)
                })
                .map(|_| true)
                .map_err(|_| crate::result::Z_ERR_OVERFLOW)
        }
        #[cfg(feature = "single-thread")]
        {
            let held = self.0.get();
            if held == 0 {
                return Ok(false);
            }
            let more = held.checked_add(1).ok_or(crate::result::Z_ERR_OVERFLOW)?;
            self.0.set(more);
            Ok(true)
        }
    }

    /// One owner lets go: whether it was the last. What each owner did with the reply happens
    /// before the last one's drop of it (release, then acquire before the reply is let go of).
    fn let_go_once(&self) -> bool {
        #[cfg(not(feature = "single-thread"))]
        {
            use core::sync::atomic::{fence, Ordering};
            if self.0.fetch_sub(1, Ordering::Release) != 1 {
                return false;
            }
            fence(Ordering::Acquire);
            true
        }
        #[cfg(feature = "single-thread")]
        {
            let held = self.0.get().saturating_sub(1);
            self.0.set(held);
            held == 0
        }
    }

    /// The owners now, for the tests.
    #[cfg(test)]
    fn held(&self) -> u32 {
        #[cfg(not(feature = "single-thread"))]
        return self.0.load(core::sync::atomic::Ordering::Acquire);
        #[cfg(feature = "single-thread")]
        return self.0.get();
    }
}

impl ReplyMarshal {
    /// The sample `view` carries, read with its byte strings in `parts`: a Put's value, a Del's
    /// with no payload, and an error's payload and encoding.
    fn sample_of<'a, 'v: 'a>(view: &ReplyRef<'v>, parts: &ReplyParts<'a>) -> SampleRef<'a> {
        let ReplyParts {
            payload,
            attachment,
            schema,
        } = *parts;
        // A chain of pieces is lent by the marshal's payload view (`Self::lent`).
        let payload = payload.flat().unwrap_or_default();
        let (payload, kind) = match view.kind {
            ReplyKind::Del => (&[][..], wz_session_core::sample::SampleKind::Del),
            // Only Put and Del reach `z_reply_ok`; an error's sample is read for its payload and
            // encoding alone, the C side gating on `z_reply_is_ok` first.
            ReplyKind::Put | ReplyKind::Err => (payload, wz_session_core::sample::SampleKind::Put),
        };
        let mut sample = SampleRef::new(
            view.keyexpr,
            payload,
            kind,
            wz_session_core::reliability::Reliability::default(),
        );
        // The reply's own metadata rides its sample: an attachment, a value encoding and a body
        // timestamp are all carried on a Put reply's inner body, and dropping them here made a
        // foreign queryable's attachment invisible to upstream's own `z_get_attachment.c`. An
        // error's encoding is the error's, which the record holds for an Err, as pico's
        // `z_reply_err_encoding` answers what the error carried (`vendor/zenoh-pico/src/api/api.c`
        // @ `z_reply_err_encoding`).
        sample.attachment = view.attachment.map(|_| attachment);
        sample.encoding = view
            .encoding
            .map(|(packed_id, held)| (packed_id, held.map(|_| schema)));
        sample.timestamp = view.timestamp.map(|stamp| (stamp.time, stamp.zid));
        // A reply carries a source identity: `has_source_info` is computed off the shared
        // push-body `_commons` before the `_is_put` split
        // (`vendor/zenoh-pico/src/protocol/codec/message.c:259-261`).
        sample.source_info = view.source_info;
        #[cfg(feature = "link-peer")]
        {
            sample.link_peer = view.link_peer;
        }
        sample
    }

    /// The marshal a get's callback is lent for `view`: a view of its `sample`
    /// ([`Self::sample_of`]), with nothing copied, as a subscriber's sample is lent
    /// ([`SampleMarshal::lent`]), its payload viewed as `payload`, a chain of pieces among them.
    /// What is kept past the call is copied when it is kept ([`KeptReply::write_at`]).
    ///
    /// # Safety
    /// The marshal is let go before `sample`, `payload` and the borrows they hold end.
    unsafe fn lent(view: &ReplyRef<'_>, sample: &SampleRef<'_>, payload: &ByteBuf) -> Self {
        // SAFETY: the caller's.
        let mut lent = unsafe { SampleMarshal::lent(sample, true) };
        if payload.flat().is_none() && !matches!(view.kind, ReplyKind::Del) {
            // SAFETY: the caller's: `payload` outlives the marshal.
            unsafe { lent.view_payload(payload) };
        }
        Self {
            sample: lent,
            is_ok: !matches!(view.kind, ReplyKind::Err),
            #[cfg(feature = "unstable-api")]
            replier: replier_of(view.responder),
            holders: Holders::of(0),
        }
    }

    /// The node at the far end of the link the reply came over, when its engine named one, on
    /// either arm: the reply's own, which a kept reply copied with its parts.
    #[cfg(feature = "link-peer")]
    pub(crate) fn link_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        self.sample.link_peer()
    }
}

impl KeptReply {
    /// Write at `at` the reply `src` views, kept: its sample's parts copied where they lie
    /// ([`SampleParts::write_kept`]) and its marshal written once, over them, with one owner. A
    /// refusal of room writes and holds nothing.
    ///
    /// # Safety
    /// `at` is the place of a kept reply, valid for writes of one and aligned for it, which holds
    /// nothing to drop.
    unsafe fn write_at(at: *mut Self, src: &ReplyMarshal) -> Result<(), crate::bytes::NoRoom> {
        let parts = core::ptr::addr_of_mut!((*at).parts);
        // SAFETY: the caller's: the parts' place in a kept reply's, holding nothing.
        unsafe { SampleParts::write_kept(parts, &src.sample)? };
        let marshal = core::ptr::addr_of_mut!((*at).marshal);
        // SAFETY: the caller's: each field of the marshal is written once through a pointer to
        // it, its sample over the parts written above, which are let go with it.
        unsafe {
            SampleMarshal::write_over(core::ptr::addr_of_mut!((*marshal).sample), &mut *parts);
            core::ptr::addr_of_mut!((*marshal).is_ok).write(src.is_ok);
            #[cfg(feature = "unstable-api")]
            core::ptr::addr_of_mut!((*marshal).replier).write(src.replier);
            core::ptr::addr_of_mut!((*marshal).holders).write(Holders::of(1));
        }
        Ok(())
    }
}

/// The replier a Response's responder extension names, as zenoh-pico reads it into the reply
/// (`vendor/zenoh-pico/src/session/rx.c` @
/// `_z_entity_global_id_t replier_id = {.zid = resp->_ext_responder._zid,`): the zid zero-padded
/// to its sixteen bytes, and all zero for a Response with no such extension, as pico's decoder
/// leaves it.
#[cfg(feature = "unstable-api")]
fn replier_of(responder: Option<(&[u8], u32)>) -> crate::entity::z_entity_global_id_t {
    match responder {
        Some((zid, eid)) => crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t::from_wire(zid),
            eid,
        },
        None => crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t::empty(),
            eid: 0,
        },
    }
}

// --- the OWNED reply family -------------------------------------------------

/// Let go of one owned reply's hold of its marshal, the owned reply's and the owned error's alike,
/// which hold the one marshal under two types.
///
/// # Safety
/// `handle` must be a live [`KeptReply`]'s handle, let go of once by each owner.
pub(crate) unsafe fn free_reply_marshal(handle: *mut c_void) {
    let_go_of_reply(handle);
}

/// [`free_reply_marshal`], answering whether the marshal's place was given back: the last owner's
/// drop gives it back, and an owner's drop before then leaves it where it lies.
///
/// # Safety
/// As [`free_reply_marshal`].
unsafe fn let_go_of_reply(handle: *mut c_void) -> bool {
    let kept = handle.cast::<KeptReply>();
    if !(*kept).marshal.holders.let_go_once() {
        return false;
    }
    crate::object_slot::release(kept);
    true
}

/// The owned reply of the reply behind `src`: one owner more of a reply kept already, the same
/// object, and of a reply lent to a callback a copy in a place of its own from the pool of
/// replies, bound at its final address. Every door that keeps a reply past its callback makes it,
/// the reply's and the error's alike, which lend the one marshal under two types. `Z_ERR_GENERIC`
/// for a `src` that is no reply, `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the pool is full or the copy's
/// bytes find no room.
///
/// # Safety
/// `src` must be null or a reply this crate lent to a callback or kept.
unsafe fn clone_reply_marshal(src: *const z_loaned_reply_t) -> Result<*mut c_void, ZResult> {
    let Some(marshal) = reply_marshal(src) else {
        return Err(crate::result::Z_ERR_GENERIC);
    };
    if marshal.holders.hold_once_more()? {
        return Ok(src.cast_mut().cast::<c_void>());
    }
    let Some(slot) = crate::object_slot::Slot::take(crate::object_slot::Kind::Reply) else {
        return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    };
    // SAFETY: the copy writes a whole kept reply at the slot's place when it answers `Ok`, and
    // nothing when it is refused, which gives the place back.
    let owned = unsafe { slot.try_fill_in_place(|at| KeptReply::write_at(at, marshal)) }
        .map_err(crate::bytes::NoRoom::code)?;
    Ok(owned.cast::<c_void>())
}

crate::abi::impl_boxed_element!(
    z_owned_reply_t,
    z_moved_reply_t,
    z_loaned_reply_t,
    248,
    free_reply_marshal,
    clone_reply_marshal,
    z_internal_reply_null,
    z_internal_reply_check,
    z_reply_loan,
    z_reply_loan_mut,
    z_reply_move,
    z_reply_take,
    z_reply_drop,
    z_reply_take_from_loaned
);

/// Read the marshal behind a loaned reply, or `None` if the pointer is null.
///
/// # Safety
/// `reply` must be null or a pointer this crate handed to a reply callback.
pub(crate) unsafe fn reply_marshal<'a>(reply: *const z_loaned_reply_t) -> Option<&'a ReplyMarshal> {
    if reply.is_null() {
        return None;
    }
    Some(&*(reply as *const ReplyMarshal))
}

/// The sample of the error behind a loaned reply error, which holds the error's payload and
/// encoding as an Ok reply's sample holds its value; `None` for a null pointer. `z_reply_err`
/// hands back the reply's marshal re-typed and an owned error's loan the marshal it holds, so this
/// reads it as [`reply_marshal`] does.
///
/// # Safety
/// `err` must be null or a pointer this crate handed back from `z_reply_err` or
/// `z_reply_err_loan`.
pub(crate) unsafe fn reply_err_sample(
    err: *const z_loaned_reply_err_t,
) -> Option<*const z_loaned_sample_t> {
    if err.is_null() {
        return None;
    }
    Some((*(err as *const ReplyMarshal)).sample.as_loaned())
}

/// A C get's reply closure as its door adopts it — the querier plane's instantiation of the
/// shared [`crate::ffi::CClosure`] mechanism. A get the door refuses before it is asked drops it,
/// which runs the C `drop(context)` once; a get asked hands its parts on as the get's one
/// callback ([`reply_callback`]), whose drop runs it instead. That drop IS the get's completion
/// signal (see the module doc).
pub(crate) type CReplyClosure = FfiClosure<z_closure_reply_callback_t>;

// Who calls a get's C closure, and on which thread: the querier plane's own argument, which
// `reply_callback` hands the session's get callback (`held_reply`). It is genuinely different from the sample / query
// planes' and must not be paraphrased from them — in particular the "drive-task-only" phrasing
// they use is FALSE here. Each leg of the get calls its one callback through a shared borrow,
// from whichever thread delivers.
//
// `call` — WHO invokes it is pico's contract, which this ABI keeps in each arm.
// Without `local-queryable`, only the drive thread: every face of a session is
// driven on ONE task, `on_reply` runs at a `drain_deferred_fires` site, and the
// one drain site reachable from the C APPLICATION thread is `Session::query`'s
// own tail, gated on `allows_local` — closed, because `GetMoved::ask` gives a
// get `Locality::Remote` in that arm and the queryables are Remote too
// (`faces::queryable_options`). With `local-queryable`, a get that reaches the
// session's own queryable is answered inside the calls that make it, on the
// threads that call: the reply arrives on the thread that called
// `z_query_reply`, while a peer's reply may arrive on the drive thread at once.
// pico does the same: a reply to a local query is delivered locally and
// synchronously (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_send_reply`,
// `query->_is_local`), its reply callback running outside the session lock. A
// program built with that switch is written for it. `SharedSession::dispatch`
// is the only caller of the UNGATED `sweep_expired_queries`.
//
// `drop` — CANNOT be attributed to the drive thread, and this is where the
// querier plane genuinely diverges from its siblings. It runs wherever the engine
// lets the get's one callback go, which is the drive thread for a real
// final / timeout sweep / face death, but the C thread for a get that issued no
// live query at all (zero faces, or every face's `query` erroring at issue).
// That is sound, and pico-faithful: pico likewise runs the drop handler on the
// CALLING thread when `remaining_finals == 0` (`src/net/primitives.c:560-562`).
// The serialization is the engine's: a live `call` borrows the callback, and the
// engine lets it go only once no borrow is left, on either thread.

/// The get's one callback, made of its adopted C closure: each reply a leg of the get was handed,
/// which the get's row admitted, goes to the C function through [`hand_reply`], and its drop at
/// the get's end runs the C `drop(context)` and then lets `then` go, the hold of whom the get
/// was asked under (its session; a querier's get holds none, the engine's row of it holding the
/// closure), so a close made from inside the closure's own callback finds the session's place
/// standing until the drop has run. The
/// callback is the get's own: a get with no token and no told end is handed to the engine as it
/// is, and lies in no place.
pub(crate) fn reply_callback(
    closure: CReplyClosure,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Reply {
    let (context, call, drop) = closure.into_c_parts();
    // SAFETY: `marshal_reply` calls the closure's own C function with its own context from the
    // threads the argument above names, and the engine runs the drop once, after the last call,
    // and lets `then` go after it.
    unsafe { held_reply(call.map(erase_reply_call), context, drop, then) }
}

/// Hand `view` to a C reply closure: the function the get's callback holds, erased, called with
/// `context`.
///
/// # Safety
/// `call` is a reply callback `erase_reply_call` erased, `context` its closure's context, and
/// the call may be made from here, now.
pub(crate) unsafe fn marshal_reply(
    call: wz_capi_port::CCall,
    context: *mut c_void,
    view: &ReplyRef<'_>,
) {
    // SAFETY: the caller's.
    unsafe { hand_reply(call, context, view) };
}

/// A C reply closure's parts as the cooperative engine's get holds them: this ABI's own get
/// callback.
///
/// # Safety
/// [`crate::callbacks::PicoReply::c`]'s.
#[inline(always)]
unsafe fn held_reply(
    call: Option<wz_capi_port::CCall>,
    context: *mut c_void,
    drop: Option<wz_capi_port::CDrop>,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Reply {
    // SAFETY: the caller's.
    unsafe { crate::callbacks::PicoReply::c(call, context, drop, then) }
}

/// The C function of a reply closure, its first argument erased as the port holds it.
fn erase_reply_call(
    call: unsafe extern "C" fn(*mut z_loaned_reply_t, *mut c_void),
) -> wz_capi_port::CCall {
    // SAFETY: the two differ in the pointee of the first argument alone, and pointers to sized
    // types are passed alike, so the function is called as it was written to be.
    unsafe {
        core::mem::transmute::<
            unsafe extern "C" fn(*mut z_loaned_reply_t, *mut c_void),
            wz_capi_port::CCall,
        >(call)
    }
}

/// Hand one reply to the C reply function `call` with `context`: the row judges each reply by
/// the reading of the session's dialect, zenoh-pico's for this ABI, so this judges none again.
///
/// Marshals the wz [`ReplyRef`] into a borrowed `z_loaned_reply_t` and invokes
/// `call`. The marshal is valid only for that call — pico's contract, which is
/// why the C side must copy anything it keeps.
///
/// # Safety
/// [`marshal_reply`]'s.
unsafe fn hand_reply(call: wz_capi_port::CCall, context: *mut c_void, view: &ReplyRef<'_>) {
    // A reply lent walked that the payload pools hold no copy of is not handed, as zenoh-pico
    // drops a reply its heap cannot hold.
    let pieces = crate::session::opening_policy().held_payload_pieces();
    lend_parts(view, pieces, &mut |parts| {
        // SAFETY: the caller's.
        unsafe { hand_whole(call, context, view, parts) }
    });
}

/// [`hand_reply`] of `view` read with its byte strings in `parts`.
///
/// # Safety
/// [`marshal_reply`]'s.
unsafe fn hand_whole(
    call: wz_capi_port::CCall,
    context: *mut c_void,
    view: &ReplyRef<'_>,
    parts: &ReplyParts<'_>,
) {
    let sample = ReplyMarshal::sample_of(view, parts);
    // SAFETY: the marshal is dropped at the end of this call, before `sample` and inside the
    // borrows of `view` and `parts`.
    let mut marshal = unsafe { ReplyMarshal::lent(view, &sample, parts.payload) };
    // pico hands its reply callback a mutable reply (`z_closure_reply_callback_t`), so the pointer
    // is the marshal's mutable one, erased to the port's argument.
    let reply = core::ptr::from_mut(&mut marshal)
        .cast::<c_void>()
        .cast_const();
    // SAFETY: the caller's; the marshal outlives the call, and the borrowed reply is valid only
    // for its length (pico's contract).
    unsafe { crate::ffi::InCallback::call(call, reply, context) };
}

/// A reply's byte strings as its marshal reads them: its payload, of one piece or a chain of the
/// pieces it lies in, and its attachment and its encoding's schema, each in one slice. A part the
/// reply lacks is of no byte.
struct ReplyParts<'a> {
    payload: &'a ByteBuf,
    attachment: &'a [u8],
    schema: &'a [u8],
}

/// Lend `then` the byte strings of `view` as its marshal reads them (`bytes::lend_runs`): a
/// payload its answerer lent across its memory (a cache of this session answering the session's
/// own get out of its chunks) as a chain of its pieces where `pieces` is `fragments`, laid whole
/// otherwise. `false`, and `then` not called, when the pools have no room for the block.
fn lend_parts(
    view: &ReplyRef<'_>,
    pieces: HeldPayloadPieces,
    then: &mut dyn FnMut(&ReplyParts<'_>),
) -> bool {
    let attachment = view.attachment.unwrap_or(ReplyRun::EMPTY);
    let schema = view
        .encoding
        .and_then(|(_, schema)| schema)
        .unwrap_or(ReplyRun::EMPTY);
    crate::bytes::lend_runs(
        &view.payload,
        [&attachment, &schema, &ReplyRun::EMPTY],
        pieces == HeldPayloadPieces::Whole,
        &mut |payload, [attachment, schema, _]| {
            then(&ReplyParts {
                payload,
                attachment,
                schema,
            })
        },
    )
}

// --- get options -----------------------------------------------------------

/// Get options (pico `z_get_options_t`, `api/types.h:479-497`).
///
/// `allowed_destination` is absent because `Z_FEATURE_LOCAL_QUERYABLE` is 0 in
/// the generated config; the `source_info` / `cancellation_token` pair is
/// PRESENT because `Z_FEATURE_UNSTABLE_API` is defined there. Same rule and same
/// build as [`crate::pubsub::z_put_options_t`]: read the arms off the GENERATED
/// `config.h` the drop-in's programs compile against, not off the cmake default.
///
/// R311y562 FIXED A LIVE ABI DEFECT HERE, and it was not a missing feature —
/// it was a WRONG OFFSET. The struct previously omitted the unstable pair on the
/// reasoning that the flag "defaults **0**" in pico's CMake configuration, which is the
/// R311y466 trap this crate's own put-options doc warns about:
/// `scripts/build-zenoh-pico-cli.sh:454,512` configures the reference pico with
/// `-DZ_FEATURE_UNSTABLE_API=ON`, and
/// `target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h` carries a
/// bare `#define Z_FEATURE_UNSTABLE_API`.
///
/// The pair sits BEFORE `accept_replies` in upstream's declaration, so omitting
/// it did not merely hide two fields — it MOVED the field after them. Measured
/// on the reference header, `accept_replies` is at offset **72**; this struct
/// placed it at **56**, which in the caller's memory is the `source_info`
/// POINTER. Every drop-in program that called `z_get_options_default` and passed
/// the result read its reply-keyexpr policy out of the low half of a null
/// pointer — i.e. `0`, which is not the `Z_REPLY_KEYEXPR_MATCHING_QUERY` the
/// default sets. No test in the tree could see it: the corpus witnesses
/// BEHAVIOUR, and no upstream example varies `accept_replies`.
#[repr(C)]
pub struct z_get_options_t {
    /// `z_moved_bytes_t*` — the query's value payload. Honoured.
    pub payload: *mut z_moved_bytes_t,
    /// `z_moved_encoding_t*` — the query's value encoding. Honoured (R311y562);
    /// it was carried opaque with the stated reason "no exported `z_encoding_*`
    /// to build one with", which stopped being true when the encoding family
    /// shipped.
    pub encoding: *mut crate::encoding::z_moved_encoding_t,
    pub consolidation: z_query_consolidation_t,
    pub congestion_control: crate::qos::z_congestion_control_t,
    pub priority: crate::qos::z_priority_t,
    pub is_express: bool,
    /// Only with `locality-options-query`, between `is_express` and `target` as pico
    /// declares it; `target` moves from 32 to 36 and nothing after it moves.
    #[cfg(feature = "locality-options-query")]
    pub allowed_destination: crate::locality::z_locality_t,
    pub target: z_query_target_t,
    pub timeout_ms: u64,
    /// `z_moved_bytes_t*` — an optional attachment on the query. Honoured.
    pub attachment: *mut z_moved_bytes_t,
    /// `z_source_info_t*` — the `(zid, eid, sn)` stamped on the outbound Query
    /// body (ext 0x01). Honoured (R311y562). This and `cancellation_token` exist
    /// only with `unstable-api`, as only with `Z_FEATURE_UNSTABLE_API` upstream.
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut crate::pubsub::z_source_info_t,
    /// `z_moved_cancellation_token_t*` — HONOURED as of R311y575, and typed
    /// rather than `c_void` because the type is the contract: this is a MOVED
    /// handle upstream consumes unconditionally
    /// (`z_cancellation_token_drop(opt.cancellation_token)`,
    /// `vendor/zenoh-pico/src/api/api.c:1783`), so reading it as an opaque
    /// pointer leaked one token per get and left the caller's owned struct
    /// non-null, making ownership ambiguous rather than merely leaked.
    ///
    /// Cancelling the token unregisters this get's pending replies on every
    /// face; an ALREADY-cancelled token fails the call with `Z_ERR_CANCELLED`
    /// and sends no Query, both mirroring upstream (see
    /// `crate::get::fan_get`).
    #[cfg(feature = "unstable-api")]
    pub cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t,
    pub accept_replies: z_reply_keyexpr_t,
}

/// The upstream layout this struct must match, in each arm of
/// `Z_FEATURE_UNSTABLE_API`: measured against the reference build's header
/// (`-DZENOH_LINUX -DZ_FEATURE_UNSTABLE_API`), 80 B with `accept_replies` at 72;
/// against upstream's default header, 64 B with `accept_replies` at 56.
///
/// R311y562 — the SIZE alone would not have caught the defect this replaces.
/// A struct can be the wrong size for a harmless reason (a missing tail field
/// nobody reads) or a harmful one (a field displaced under a caller's writes),
/// and only an OFFSET assertion tells those apart. So the field that moved is
/// pinned by offset, not merely counted.
///
/// Every number here is the 64-bit host's (the crate root says how a 32-bit build is held): the
/// struct mixes pointers with a `uint64_t` whose alignment a 32-bit ABI decides (4 on 32-bit x86
/// Linux, 8 on Windows), so its 32-bit offsets are not these halved, and the `repr(C)` mirror of
/// the header's fields takes them from the target.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::align_of::<z_get_options_t>() == 8);
    // Every field AFTER the feature-conditional region, by offset. These are
    // the assertions that would have caught the defect: the struct was 64 B
    // instead of 80 B, which reads as "two tail fields missing" — harmless —
    // when in fact the missing pair sits BEFORE `accept_replies` and displaced
    // it by 16 B. A size check cannot tell those two stories apart.
    assert!(core::mem::offset_of!(z_get_options_t, attachment) == 48);
    // The local queryable's field takes the padding after `is_express`.
    assert!(
        core::mem::offset_of!(z_get_options_t, target)
            == if cfg!(feature = "locality-options-query") {
                36
            } else {
                32
            }
    );
};

#[cfg(all(feature = "unstable-api", target_pointer_width = "64"))]
const _: () = {
    assert!(core::mem::size_of::<z_get_options_t>() == 80);
    assert!(core::mem::offset_of!(z_get_options_t, source_info) == 56);
    assert!(core::mem::offset_of!(z_get_options_t, cancellation_token) == 64);
    assert!(core::mem::offset_of!(z_get_options_t, accept_replies) == 72);
};

#[cfg(all(not(feature = "unstable-api"), target_pointer_width = "64"))]
const _: () = {
    assert!(core::mem::size_of::<z_get_options_t>() == 64);
    assert!(core::mem::offset_of!(z_get_options_t, accept_replies) == 56);
};

/// How to re-measure the numbers above, so the next round checks rather than
/// inherits them (this file has now been wrong once by inheriting):
///
/// ```text
/// $ cat > /tmp/off.c <<'EOF'
/// #include <stdio.h>
/// #include <stddef.h>
/// #include "zenoh-pico.h"
/// int main(void){ printf("%zu %zu\n", sizeof(z_get_options_t),
///                        offsetof(z_get_options_t, accept_replies)); }
/// EOF
/// $ gcc -DZENOH_LINUX -DZ_FEATURE_UNSTABLE_API \
///       -Itarget/debug/build/zenoh-pico-sys-*/out/include /tmp/off.c -o /tmp/off && /tmp/off
/// 80 72
/// ```
///
/// `-DZ_FEATURE_UNSTABLE_API` reproduces the REFERENCE build's config: that flag
/// is the only one on which
/// `target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h` (built by
/// `scripts/build-zenoh-pico-cli.sh` with `-DZ_FEATURE_UNSTABLE_API=ON`) and the
/// `zenoh-pico-sys` crate's generated config differ — both carry
/// `Z_FEATURE_LOCAL_SUBSCRIBER 0` and `Z_FEATURE_LOCAL_QUERYABLE 0`.
#[cfg(doc)]
pub struct GetOptionsLayoutProvenance;

/// A get's shape at pico's defaults ([`GetShape::defaults`]), each field where `$options` holds it,
/// and with `local-queryable` the destination pico's default reaches every queryable by
/// (`Z_LOCALITY_ANY`): the fields a default lays in every options struct that states a get's
/// shape, so its default reads back through its row as the shape a NULL pointer means.
macro_rules! shape_defaults {
    ($options:ty) => {
        [
            $crate::option_defaults::preset!(
                $options,
                target: $crate::get::z_query_target_t = $crate::get::GetShape::defaults().target
            ),
            $crate::option_defaults::preset!(
                $options,
                consolidation.mode: $crate::get::z_consolidation_mode_t =
                    $crate::get::GetShape::defaults().consolidation
            ),
            $crate::option_defaults::preset!(
                $options,
                timeout_ms: u64 = $crate::get::GetShape::defaults().timeout_ms
            ),
            $crate::option_defaults::preset!(
                $options,
                accept_replies: $crate::reply_keyexpr::z_reply_keyexpr_t =
                    $crate::get::GetShape::defaults().accept_replies
            ),
            $crate::option_defaults::preset!(
                $options,
                congestion_control: $crate::qos::z_congestion_control_t =
                    $crate::get::GetShape::defaults().qos.congestion_control
            ),
            $crate::option_defaults::preset!(
                $options,
                priority: $crate::qos::z_priority_t = $crate::get::GetShape::defaults().qos.priority
            ),
            $crate::option_defaults::preset!(
                $options,
                is_express: bool = $crate::get::GetShape::defaults().qos.is_express
            ),
            #[cfg(feature = "locality-options-query")]
            $crate::option_defaults::preset!(
                $options,
                allowed_destination: $crate::locality::z_locality_t =
                    $crate::locality::Z_LOCALITY_ANY
            ),
        ]
    };
}

pub(crate) use shape_defaults;

/// The defaults [`z_get_options_default`] writes: a get's shape at pico's defaults, the moved
/// fields null.
static GET_DEFAULTS: Defaults = Defaults::of::<z_get_options_t>(crate::option_defaults::image!(
    &shape_defaults!(z_get_options_t)
));

/// Fill default get options (pico `z_get_options_default`,
/// `src/api/api.c:1723-1741`).
///
/// Note `accept_replies` defaults to `Z_REPLY_KEYEXPR_MATCHING_QUERY`, not ANY:
/// `z_reply_keyexpr_default()` is `Z_REPLY_KEYEXPR_DEFAULT` which is defined as
/// `Z_REPLY_KEYEXPR_MATCHING_QUERY` (`api/constants.h:291`). And `timeout_ms`
/// defaults to **0**, which `z_get` then rewrites to
/// [`Z_GET_TIMEOUT_DEFAULT`] — 0 here means "default", never "infinite".
#[no_mangle]
pub unsafe extern "C" fn z_get_options_default(options: *mut z_get_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &GET_DEFAULTS) };
}

/// The effective timeout for a get, applying pico's `0 → default` rewrite
/// (`src/api/api.c:1762-1764`).
///
/// R311y326 — the 0->default rewrite here is now redundant with
/// `QueryOptions::effective_timeout_ms`, which resolves `0` to
/// `DEFAULT_QUERY_TIMEOUT_MS` on a `query-timeout` build (this crate composes
/// it). It is kept deliberately: this doc used to warn that wz's `timeout_ms = 0`
/// meant the OPPOSITE ("never expires"), which was true pre-y326 and remains true
/// on a hypothetical `query-timeout`-off build, so rewriting here keeps the C API
/// correct regardless of wz's feature set. The genuinely load-bearing half below
/// is the `u64 -> u32` saturation, which the wz accessor does not do.
///
/// wz's `QueryOptions::timeout_ms` is a `u32`; pico's is a `u64`. A value past
/// `u32::MAX` (~49 days) saturates rather than wrapping — wrapping could turn a
/// huge timeout into a tiny one and expire a get almost immediately, which is
/// the one failure mode worth spending a `min` on.
fn get_timeout_ms(timeout_ms: u64) -> u32 {
    let effective = if timeout_ms == 0 {
        Z_GET_TIMEOUT_DEFAULT
    } else {
        timeout_ms
    };
    effective.min(u32::MAX as u64) as u32
}

/// pico's `Z_SELECTOR_TIME` = `"_time="` (`api/constants.h:17`) — the selector
/// key whose presence makes an AUTO consolidation resolve to NONE.
const SELECTOR_TIME: &[u8] = b"_time=";

/// Whether the selector parameters carry a `_time=` range, pico's
/// `_z_strstr(parameters, parameters + parameters_len, Z_SELECTOR_TIME) != NULL`
/// (`src/net/primitives.c:568`).
///
/// A plain substring search, deliberately: unlike `_anyke` (whose responder-side
/// parse enforces `;` boundaries), pico's AUTO resolution really is an
/// unanchored `_z_strstr`, so anchoring it here would DIVERGE — a selector such
/// as `xx_time=1` resolves to NONE in pico and must resolve to NONE here.
fn parameters_has_time_selector(parameters: &[u8]) -> bool {
    parameters
        .windows(SELECTOR_TIME.len())
        .any(|window| window == SELECTOR_TIME)
}

/// The mode a get's replies are consolidated with, on the wire and at its row.
///
/// pico resolves AUTO on the CLIENT before encoding
/// (`src/net/primitives.c:567-573`): `_time=` in the selector → NONE (a
/// time-ranged query wants every matching sample), else LATEST. So AUTO never
/// reaches the wire, which is why wz's `ConsolidationMode` has no `Auto`
/// variant to map onto. MONOTONIC is the one mode that deliberately diverges from
/// pico: see the module doc.
///
/// The rule is `ConsolidationMode::resolve_auto_on`, the one the Rust API
/// resolves by; what is pico's here is only the READING of the time range
/// (`parameters_has_time_selector`, an unanchored `_z_strstr`).
///
/// A value out of pico's enum (a caller writing a raw int) is read as AUTO, a NAMED DIVERGENCE:
/// pico's encode predicate is `_consolidation != Z_CONSOLIDATION_MODE_DEFAULT`
/// (`codec/message.c:401`) and DEFAULT is AUTO = -1 (`constants.h:184,188`), so pico writes the
/// raw byte, which wz's closed enum has no arm for.
fn consolidation_from_pico(
    consolidation: z_consolidation_mode_t,
    parameters: &[u8],
) -> ConsolidationMode {
    let named = match consolidation {
        Z_CONSOLIDATION_MODE_NONE => Some(ConsolidationMode::None),
        Z_CONSOLIDATION_MODE_MONOTONIC => Some(ConsolidationMode::Monotonic),
        Z_CONSOLIDATION_MODE_LATEST => Some(ConsolidationMode::Latest),
        _ => None,
    };
    ConsolidationMode::resolve_auto_on(named, parameters_has_time_selector(parameters))
}

/// Whether a get sends pico's implicit `_anyke` after its parameters
/// (`src/net/primitives.c:575-578` + `codec/message.c:413-425`).
///
/// `accept_replies == Z_REPLY_KEYEXPR_ANY` is not a wire field: pico transmits
/// it by APPENDING `_anyke` to the parameter list (with a `;` separator when the
/// list is non-empty), and the responder recovers it by parsing the list — which
/// is exactly what R3a's [`crate::query::parameters_has_anyke`] does on the
/// receive side. The flag is written after the caller's parameters where the get
/// is written (`QueryParts::anyke`), so the bytes are
/// pico's and the caller's parameters are not copied to append it.
///
/// The `!_anyke_in_parameters` guard is pico's own ("extra _anyke parameter only
/// if it's not already in the parameters list"), so a caller that wrote `_anyke`
/// by hand AND asked for ANY does not get it twice.
///
/// `written` is whether the parameters carry the bare flag already ([`parameters_has_anyke`]).
fn appends_anyke(written: bool, accept_replies: z_reply_keyexpr_t) -> bool {
    accept_replies == crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY && !written
}

// --- z_get -----------------------------------------------------------------

/// What a get's options move into the call, taken off `z_get_options_t` and
/// `z_querier_get_options_t` alike: the value's payload and encoding, the attachment, the source
/// info and the cancellation token. They are taken FIRST, before the null-callback return, which
/// is a path they must also be let go of on: pico takes the closure by value up front and drops
/// the moved bytes, the encoding and the token at every exit (`src/api/api.c:1753-1786`), so taking
/// any of them later would leak it and leave the caller's owned struct non-null. A payload or an
/// attachment the program moved out of a callback's sample is copied here, and with no room for
/// the copy the get is refused once its closure is adopted ([`Self::adopt`]).
///
/// The one value the get carries for the length of the call: taken where the door's frame keeps
/// it, read there by the adoption and lent from there as the get's query ([`Self::ask`]), so what
/// the options moved in is moved once.
pub(crate) struct GetMoved {
    payload: Result<Option<crate::bytes::Flat>, crate::bytes::NoRoom>,
    attachment: Result<Option<crate::bytes::Flat>, crate::bytes::NoRoom>,
    encoding: Option<crate::encoding::OwnedEncoding>,
    source_info: Option<wz_session_core::sample::SourceInfo>,
    /// The token the program handed the get, which the door takes before it asks.
    pub(crate) token: Option<Strong<CancellationToken>>,
}

impl GetMoved {
    /// What a NULL options pointer moves in: nothing.
    pub(crate) fn none() -> Self {
        Self {
            payload: Ok(None),
            attachment: Ok(None),
            encoding: None,
            source_info: None,
            token: None,
        }
    }

    /// What the options at `options` move in, taken where `facts` says each lies: nothing for
    /// NULL options, and nothing of a field the struct has none of. One body for every get door's
    /// options, out of line so that no door holds a copy of it.
    ///
    /// # Safety
    /// `options` is null or points at a live struct of the type `facts` was written for, its
    /// moved fields null or moved values this crate produced.
    #[inline(never)]
    pub(crate) unsafe fn of(options: *mut c_void, facts: &GetFacts) -> Self {
        if options.is_null() {
            return Self::none();
        }
        let at = options.cast_const();
        let pointer = |offset: Option<usize>| -> *mut c_void {
            offset.map_or(core::ptr::null_mut(), |offset| {
                // SAFETY: the caller's: each offset is a pointer field of the struct at `at`.
                unsafe { field(at, offset) }
            })
        };
        // SAFETY: each pointer is null or a moved value of its kind, as the caller says.
        unsafe {
            Self {
                payload: crate::pubsub::take_moved_bytes(pointer(facts.payload).cast()),
                attachment: crate::pubsub::take_moved_bytes(pointer(facts.attachment).cast()),
                encoding: crate::encoding::take_moved_encoding(pointer(facts.encoding)),
                source_info: crate::pubsub::source_info_hint_of(
                    pointer(facts.source_info).cast_const().cast(),
                ),
                #[cfg(feature = "unstable-api")]
                token: crate::cancellation::take_moved_cancellation_token(
                    pointer(facts.token).cast(),
                ),
                #[cfg(not(feature = "unstable-api"))]
                token: None,
            }
        }
    }

    /// The get's closure, adopted and nulled at its source as pico does. A null `callback` is
    /// `Z_ERR_NULL`. A payload or an attachment that had no room to be copied refuses the get with
    /// its code once the closure is adopted, so the closure's drop reports the get over. What was
    /// taken stays where it lies, let go of with it on a refusal and lent as the query otherwise.
    /// Read by the one get body alone ([`get_family`]), which holds it.
    ///
    /// # Safety
    /// `callback` must be null or a valid moved reply closure.
    #[inline]
    pub(crate) unsafe fn adopt(
        &self,
        callback: *mut z_moved_closure_reply_t,
    ) -> Result<CReplyClosure, ZResult> {
        if callback.is_null() {
            return Err(Z_ERR_NULL);
        }
        let closure = adopt_reply_closure(callback);
        if let (Err(no_room), _) | (_, Err(no_room)) = (&self.payload, &self.attachment) {
            return Err(no_room.code());
        }
        Ok(closure)
    }

    /// The query a get shaped `shape` asks with `parameters`, every slot read where the caller
    /// and the options hold it: the parameters are the caller's, followed by pico's implicit
    /// `_anyke` where the get accepts any key and the caller did not write it
    /// ([`appends_anyke`]); the value, its encoding, the source info and the attachment are lent
    /// from what the options moved in, so a get copies none of them. A get with no encoding of
    /// its own sends its value with `fallback`, a querier's. Asked once its closure was adopted,
    /// which refused a payload or an attachment that had no room.
    ///
    /// `allowed_destination` is the shape's ([`PicoQueryQos::destination`]):
    /// the caller's own value with `locality-options-query`, and without the field
    /// (`Z_FEATURE_LOCAL_QUERYABLE` defaults to 0) `Locality::Remote` where the build has
    /// no `local-queryable`, as a default pico build has no local queryable for a get to
    /// reach, and `Locality::Any` where it has, the session's policy deciding. A get that
    /// reaches the session's own queryables does so inside the call, on the calling
    /// thread, as pico's `_z_session_deliver_query_locally` does. See the
    /// argument above [`reply_callback`] for what each arm means for the
    /// reply callback.
    pub(crate) fn ask<'a>(
        &'a self,
        parameters: &'a [u8],
        shape: GetShape,
        fallback: Option<&'a crate::encoding::OwnedEncoding>,
    ) -> QueryAsk<'a> {
        let GetShape {
            target,
            consolidation,
            timeout_ms,
            accept_replies,
            qos,
        } = shape;
        let encoding = match self.encoding.as_ref().or(fallback) {
            Some(encoding) => encoding.view(),
            None => EncodingRef {
                packed_id: 0,
                schema: None,
            },
        };
        let lent = |slot: &'a Result<Option<crate::bytes::Flat>, crate::bytes::NoRoom>| match slot {
            Ok(Some(bytes)) => &**bytes,
            _ => &[],
        };
        let mut parts = QueryParts::PLAIN;
        parts.parameters = parameters;
        // pico's `pen_qry->_anyke` is the OR of the option and the selector the
        // caller wrote by hand: `_anyke_in_parameters || _anyke_option`
        // (`~/zenoh-pico/src/net/primitives.c:575-582`). The get's row judges each reply
        // by the acceptance it reads off the query in the session's dialect, zenoh-pico's
        // for this ABI, so the door judges none.
        parts.anyke = appends_anyke(parameters_has_anyke(parameters), accept_replies);
        parts.consolidation = Some(consolidation_from_pico(consolidation, parameters));
        // `Z_QUERY_TARGET_BEST_MATCHING` is the default `QueryTarget` leaves unset, and an
        // unknown value takes the same path. A target set here is the get's own, kept with
        // it as pico keeps `pq->_target`; its Request carries none where the session's
        // form omits it (`request-target`, `QueryForm::carries_target`), as pico's carries none.
        parts.target = match target {
            Z_QUERY_TARGET_ALL => Some(QueryTarget::All),
            Z_QUERY_TARGET_ALL_COMPLETE => Some(QueryTarget::AllComplete),
            _ => None,
        };
        parts.timeout_ms = get_timeout_ms(timeout_ms);
        // They map onto pico's `_z_n_qos_t` on the Request (`vendor/zenoh-pico/src/api/api.c` @
        // `_z_n_qos_t qos = _z_n_qos_make(opt.is_express, opt.congestion_control == Z_CONGESTION_CONTROL_BLOCK, opt.priority);`).
        parts.qos = QosLevel::from_parts(
            crate::qos::priority_from_pico(qos.priority),
            crate::qos::congestion_from_pico(qos.congestion_control),
            qos.is_express,
        );
        // No bytes under the zero encoding are no value
        // ([`wz_session_core::query_parts::QueryParts::value`]).
        parts.value = Some((encoding, lent(&self.payload)));
        parts.source_info = self.source_info.as_ref();
        parts.attachment = lent(&self.attachment);
        QueryAsk {
            allowed_destination: qos.destination,
            // zenoh-pico ends a get at its deadline with no reply: the pending query is dropped and
            // its dropper is the one call (`vendor/zenoh-pico/src/session/query.c` @
            // `_Z_INFO("Dropping query because of timeout");`), so the C callback sees no error.
            deadline_told: wz_session_core::reply_sink::DeadlineTold::Silent,
            parts: parts.composed(),
            ..QueryAsk::PLAIN
        }
    }
}

/// How a get asks, as `z_get_options_t` and `z_querier_options_t` both state it: its target, its
/// consolidation, its timeout, the reply keys it accepts and its request QoS. A querier keeps it
/// for every get it issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GetShape {
    pub(crate) target: z_query_target_t,
    pub(crate) consolidation: z_consolidation_mode_t,
    pub(crate) timeout_ms: u64,
    pub(crate) accept_replies: z_reply_keyexpr_t,
    pub(crate) qos: PicoQueryQos,
}

impl GetShape {
    /// What a NULL options pointer of either door means: the values `z_get_options_default` and
    /// `z_querier_options_default` write, as pico reads a NULL pointer as its defaults
    /// (`api.c:1756-1761`).
    pub(crate) const fn defaults() -> Self {
        Self {
            target: Z_QUERY_TARGET_BEST_MATCHING,
            consolidation: Z_CONSOLIDATION_MODE_AUTO,
            timeout_ms: 0,
            accept_replies: crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY,
            qos: PicoQueryQos::defaults(),
        }
    }

    /// The shape the options at `options` state, read where `facts` says each field lies, or
    /// [`Self::defaults`] for NULL. One reader for `z_get_options_t` and `z_querier_options_t`,
    /// so a get of the session and one of a querier cannot read a field apart.
    ///
    /// # Safety
    /// `options` must be null or point at a live struct of the type `facts` was written for.
    #[inline(never)]
    pub(crate) unsafe fn of(options: *const c_void, facts: &ShapeFacts) -> Self {
        if options.is_null() {
            return Self::defaults();
        }
        // SAFETY: the caller's: `options` is a live struct of the type `facts` names.
        unsafe {
            Self {
                target: field(options, facts.target),
                consolidation: field(options, facts.consolidation),
                timeout_ms: field(options, facts.timeout_ms),
                accept_replies: field(options, facts.accept_replies),
                qos: PicoQueryQos {
                    congestion_control: field(options, facts.congestion_control),
                    priority: field(options, facts.priority),
                    is_express: field(options, facts.is_express),
                    #[cfg(feature = "locality-options-query")]
                    destination: crate::locality::locality_from_pico(field(
                        options,
                        facts.destination,
                    )),
                    // Without the field a get takes the locality of every entity of the build:
                    // remote only without the delivery, as pico's without
                    // `Z_FEATURE_LOCAL_QUERYABLE`, and every one with it, the session's policy
                    // deciding.
                    #[cfg(not(feature = "locality-options-query"))]
                    destination: crate::locality::default_locality!("local-queryable"),
                },
            }
        }
    }
}

/// Where an options struct that states a get's shape holds each field of it
/// ([`crate::option_fields::field_at`]): `z_get_options_t` for a get of the session
/// ([`GET_SHAPE`]), `z_querier_options_t` for every get of a querier
/// (`crate::querier::QUERIER_SHAPE`), both read by [`GetShape::of`].
pub(crate) struct ShapeFacts {
    pub(crate) target: usize,
    /// The consolidation's mode.
    pub(crate) consolidation: usize,
    pub(crate) timeout_ms: usize,
    pub(crate) accept_replies: usize,
    pub(crate) congestion_control: usize,
    pub(crate) priority: usize,
    pub(crate) is_express: usize,
    /// Only with `locality-options-query`: without it the structs have no such field.
    #[cfg(feature = "locality-options-query")]
    pub(crate) destination: usize,
}

/// Where `z_get_options_t` holds a get's shape.
pub(crate) static GET_SHAPE: ShapeFacts = ShapeFacts {
    target: field_at!(z_get_options_t, target: z_query_target_t),
    consolidation: field_at!(z_get_options_t, consolidation.mode: z_consolidation_mode_t),
    timeout_ms: field_at!(z_get_options_t, timeout_ms: u64),
    accept_replies: field_at!(z_get_options_t, accept_replies: z_reply_keyexpr_t),
    congestion_control: field_at!(z_get_options_t, congestion_control: crate::qos::z_congestion_control_t),
    priority: field_at!(z_get_options_t, priority: crate::qos::z_priority_t),
    is_express: field_at!(z_get_options_t, is_express: bool),
    #[cfg(feature = "locality-options-query")]
    destination: field_at!(z_get_options_t, allowed_destination: crate::locality::z_locality_t),
};

/// Where an options struct of a get door holds what the get moves in
/// ([`crate::option_fields::field_at`]), each field's offset or `None` where the struct has
/// none: `z_get_options_t` ([`GET_MOVED`]), `z_querier_get_options_t`
/// (`crate::querier::QUERIER_GET_MOVED`) and `z_liveliness_get_options_t`
/// (`crate::liveliness::LIVELINESS_GET_MOVED`), all taken by [`GetMoved::of`].
pub(crate) struct GetFacts {
    /// A `*mut z_moved_bytes_t`.
    pub(crate) payload: Option<usize>,
    /// A moved encoding's pointer.
    pub(crate) encoding: Option<usize>,
    /// A `*mut z_moved_bytes_t`.
    pub(crate) attachment: Option<usize>,
    /// A `*mut z_source_info_t`, only with `unstable-api`.
    pub(crate) source_info: Option<usize>,
    /// A `*mut z_moved_cancellation_token_t`: pico declares the field only with its unstable API.
    #[cfg(feature = "unstable-api")]
    pub(crate) token: Option<usize>,
}

/// What `z_get_options_t` moves into a get.
pub(crate) static GET_MOVED: GetFacts = GetFacts {
    payload: Some(field_at!(z_get_options_t, payload: *mut z_moved_bytes_t)),
    encoding: Some(field_at!(z_get_options_t, encoding: *mut crate::encoding::z_moved_encoding_t)),
    attachment: Some(field_at!(z_get_options_t, attachment: *mut z_moved_bytes_t)),
    #[cfg(feature = "unstable-api")]
    source_info: Some(field_at!(z_get_options_t, source_info: *mut crate::pubsub::z_source_info_t)),
    #[cfg(not(feature = "unstable-api"))]
    source_info: None,
    #[cfg(feature = "unstable-api")]
    token: Some(field_at!(
        z_get_options_t,
        cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t
    )),
};

/// The selector parameters `parameters` points at, `len` bytes; none for a null pointer.
///
/// # Safety
/// `parameters` must be null or readable for `len` bytes, for as long as the slice is used.
pub(crate) unsafe fn parameters_in<'a>(
    parameters: *const core::ffi::c_char,
    len: usize,
) -> &'a [u8] {
    if parameters.is_null() || len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(parameters.cast::<u8>(), len)
    }
}

/// Where a get is asked from: a session, with the get's options, a querier, with the get's
/// options, or the session a liveliness snapshot is asked on. The one difference between the get doors, which [`get_family`] reads.
pub(crate) enum GetFrom {
    Session {
        on: OnSession,
        options: *mut z_get_options_t,
    },
    Querier {
        querier: *const crate::querier::z_loaned_querier_t,
        options: *mut crate::querier::z_querier_get_options_t,
    },
    /// A liveliness snapshot of the tokens alive under the key, asked on the links of `on`
    /// (`zext_liveliness_get`), every link for the upstream door.
    #[cfg(feature = "liveliness-get")]
    Liveliness {
        on: OnSession,
        options: *mut crate::liveliness::z_liveliness_get_options_t,
    },
}

/// The session a get is asked on, the get's key, the node it is addressed to (`zext_get`'s
/// destination) or the code that refusal answers, how that node is asked where no link reaches
/// it, and the set of links the get is limited to (`zext_get`'s, `zext_liveliness_get`'s).
pub(crate) struct OnSession {
    pub(crate) zs: *const z_loaned_session_t,
    pub(crate) keyexpr: *const z_loaned_keyexpr_t,
    pub(crate) addressed: Result<Option<SessionZid>, ZResult>,
    pub(crate) fallback: NodeFallback,
    pub(crate) links: DoorLinks,
}

impl OnSession {
    /// What every `z_*` door asks: every node, on every link.
    pub(crate) const fn of(
        zs: *const z_loaned_session_t,
        keyexpr: *const z_loaned_keyexpr_t,
    ) -> Self {
        Self {
            zs,
            keyexpr,
            addressed: Ok(None),
            fallback: NodeFallback::Nothing,
            links: DoorLinks::NONE,
        }
    }
}

/// What a get asks of the faces it reaches: a query, by its shape and the encoding a value with
/// none of its own is sent with (a querier's), or the liveliness tokens alive under its key, by
/// how long the snapshot stands. The engine's one get takes either ([`wz_capi_port::GetOf`]).
pub(crate) enum Asks<'a> {
    Query {
        shape: GetShape,
        fallback: Option<&'a crate::encoding::OwnedEncoding>,
    },
    #[cfg(feature = "liveliness-get")]
    Tokens { timeout_ms: u32 },
}

/// What a get asks under, read where it is asked from: the session's engine, the key and its wire
/// form, what it asks and whom it is asked for.
pub(crate) struct GetSource<'a> {
    pub(crate) engine: &'a EngineHold,
    pub(crate) keyexpr: &'a str,
    pub(crate) wire: WireKey,
    pub(crate) asks: &'a Asks<'a>,
    pub(crate) asked_for: GetFor,
}

/// Whom a get is asked for beside its key: the node it is addressed to (`zext_get`), the
/// write filter of the querier asking, by which the engine decides the links the get goes out on
/// as the session's `write-filter-scope` says
/// ([`wz_capi_port::SessionApi::get_through_filter`]), and the set of links the get or its
/// querier was limited to (`zext_get`, `zext_declare_querier`). None of them,
/// for a get of the session.
pub(crate) struct GetFor {
    /// Whom the get is asked for, which ends it as it goes: a querier, as zenoh-pico's querier
    /// undeclaration ends its pending queries (`wz_capi_port::SessionApi::cancel_gets_of`). None for a get of
    /// the session.
    pub(crate) owner: Option<wz_capi_port::GetsOwner>,
    pub(crate) target_peer: Option<SessionZid>,
    pub(crate) node_fallback: NodeFallback,
    pub(crate) filter: Option<wz_capi_port::FilterId>,
    /// The set, with the rule a querier states it is read by.
    pub(crate) links: EntityLinks,
}

impl GetFor {
    /// A get of the session: no node, no filter, no set of links, no owner.
    pub(crate) const SESSION: Self = Self {
        owner: None,
        target_peer: None,
        node_fallback: NodeFallback::Nothing,
        filter: None,
        links: EntityLinks::ANY,
    };
}

/// The one body of every get door (`z_get`, `z_get_with_parameters_substr`, `zext_get`,
/// `z_querier_get`, `z_querier_get_with_parameters_substr`, `z_liveliness_get`,
/// `zext_liveliness_get`): the moved parts of the options taken, the closure adopted, what the get
/// asks under read from where it is asked ([`GetFrom`]), the closure made the get's callback with
/// a hold of whom it is asked under, and the engine's one get asked ([`Getting::ask`]). `ext` is what a wz door adds to its twin
/// (`crate::get_end`): the get's end told where it says, and the door's own refusal answered once
/// the closure is adopted; every upstream door hands [`crate::get_end::GetExt::NONE`].
///
/// The moved closure and the moved parts of the options are consumed on EVERY path
/// ([`GetMoved`]); from the adoption on the closure owns the C `drop(context)`, so every early
/// return frees it and, because the drop IS the completion signal, reports the get over. There is
/// no pico behaviour to mirror for a null callback (pico dereferences it and crashes); the standard
/// is this function's own consume-on-every-path contract.
///
/// # Safety
/// The pointers `from` carries are null or valid values of their types; `parameters` is null or
/// readable for `parameters_len` bytes; `callback` is null or a valid moved reply closure; the
/// door's half of a told get, when `ext` names one, stands for the call.
#[inline(never)]
pub(crate) unsafe fn get_family(
    from: GetFrom,
    parameters: *const core::ffi::c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
    ext: crate::get_end::GetExt,
) -> ZResult {
    let (options, facts): (*mut c_void, _) = match &from {
        GetFrom::Session { options, .. } => (options.cast(), &GET_MOVED),
        GetFrom::Querier { options, .. } => (options.cast(), &crate::querier::QUERIER_GET_MOVED),
        #[cfg(feature = "liveliness-get")]
        GetFrom::Liveliness { options, .. } => {
            (options.cast(), &crate::liveliness::LIVELINESS_GET_MOVED)
        }
    };
    let mut get = Getting {
        moved: GetMoved::of(options, facts),
        parameters: parameters_in(parameters, parameters_len),
        ext,
    };
    let closure = match get.moved.adopt(callback) {
        Ok(adopted) => adopted,
        Err(code) => return code,
    };
    #[cfg(any(
        feature = "get-options",
        feature = "get-to-peer",
        feature = "switch-doors"
    ))]
    if ext.refused() != Z_OK {
        return ext.refused();
    }
    // A refusal drops the closure adopted above, or the callback made of it, so the get is
    // reported over with nothing sent.
    let asked = match &from {
        GetFrom::Session { on, options } => {
            let asks = Asks::Query {
                shape: GetShape::of(options.cast(), &GET_SHAPE),
                fallback: None,
            };
            session_get(on, &asks, closure, &mut get)
        }
        GetFrom::Querier { querier, .. } => {
            crate::querier::get_through(*querier, closure, &mut get)
        }
        #[cfg(feature = "liveliness-get")]
        GetFrom::Liveliness { on, options } => {
            crate::liveliness::get_tokens(on, *options, closure, &mut get)
        }
    };
    match asked {
        Ok(code) | Err(code) => code,
    }
}

/// A get whose closure is adopted: what its options moved in, its parameters and what a wz door
/// adds, for the length of the call.
pub(crate) struct Getting<'a> {
    moved: GetMoved,
    parameters: &'a [u8],
    ext: crate::get_end::GetExt,
}

impl Getting<'_> {
    /// Ask the engine's one get under what `source` says, of a query or of a liveliness snapshot,
    /// across the fan ([`fan_get_told`]), its replies handed to `callback`. What the get asks under
    /// is read where its maker wrote it.
    // Out of line: one body under the session's gets, a querier's and a snapshot's.
    #[inline(never)]
    pub(crate) fn ask(
        &mut self,
        source: &GetSource<'_>,
        callback: crate::session::Reply,
    ) -> ZResult {
        let engine = source.engine;
        let asked_for = &source.asked_for;
        // A get of any kind on a prepared session has no one to ask, and would end at once as one
        // nobody answered: refused as a put on it is. One on a closed session, or one whose close
        // has begun, is refused as every call on it is, its closure dropped as the call returns.
        let refused = crate::pubsub::life_refusal(engine);
        if refused != Z_OK {
            return refused;
        }
        let token = self.moved.token.take().map(TokenRef::shared);
        let mut request;
        // The set a snapshot is asked on: a query carries its own.
        let (kind, of, snapshot_links) = match source.asks {
            Asks::Query { shape, fallback } => {
                // A get on a session the application drives while no link of it is up asks nobody,
                // and is counted (`wz_capi_coop::Session::write_unlinked`): answered `Z_OK` with its
                // closure dropped as the call returns, as zenoh-pico's get with no peer to ask ends
                // at once (`vendor/zenoh-pico/src/net/primitives.c` @
                // `return _z_session_is_closed(zn) ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK;`).
                if engine.write_unlinked() {
                    return Z_OK;
                }
                request = self.moved.ask(self.parameters, *shape, *fallback);
                // Set where the query lies, as the target is below; an engine that cannot honour a
                // set asks no link and the get answers `ZEXT_ERR_UNSUPPORTED`
                // (`refusal::refusal_code`).
                request.links = asked_for.links.set();
                #[cfg(feature = "entity-link-rules")]
                {
                    request.link_rule = asked_for.links.rule();
                }
                // SAFETY: the door's report stands for the call (`zext_get`'s frame), and the query
                // lends it for the call alone.
                #[cfg(feature = "link-report")]
                if let Some(report) = unsafe { self.ext.report() } {
                    request.link_report = Some(report);
                }
                // A target reaches here only from `zext_get`'s destination, admitted by the
                // session's snapshot, so only a build whose domain allows the `targeted-query` policy
                // on can be handed one. Read as a `const` item, the domain is decided when the crate
                // is compiled, so a build that allows only off has no addressed path: off costs
                // nothing. (A plain call of a `const fn` is not folded; measured +1,824 bytes of the
                // get's body that way in the default pico build.) An engine that cannot address a get
                // to one node asks no link and the get answers `ZEXT_ERR_UNSUPPORTED`, completed with
                // no reply.
                const TARGETED: bool = crate::get_to_peer::TARGETED_IN_DOMAIN;
                if TARGETED {
                    request.target_peer = asked_for.target_peer;
                    request.node_fallback = asked_for.node_fallback;
                }
                (
                    crate::object_slot::Kind::Get,
                    wz_capi_port::GetOf::Query(&request),
                    LinkRestriction::Any,
                )
            }
            // A snapshot is asked as a declaration-plane Interest, not as a query: it carries none of
            // a query's values, and is asked of every link.
            #[cfg(feature = "liveliness-get")]
            Asks::Tokens { timeout_ms } => (
                crate::object_slot::Kind::LivelinessGet,
                wz_capi_port::GetOf::Tokens {
                    timeout_ms: *timeout_ms,
                    // zenoh-pico's liveliness get keeps no deadline at all
                    // (`vendor/zenoh-pico/src/net/liveliness.c` @ `_ZP_UNUSED(timeout_ms);`) and
                    // never hands an error reply: the deadline wz keeps ends it with the drop alone.
                    told: wz_session_core::reply_sink::DeadlineTold::Silent,
                },
                asked_for.links.set(),
            ),
        };
        fan_get_told(
            engine,
            kind,
            callback,
            source.keyexpr,
            token,
            self.ext,
            &mut |asked, token, leg| {
                let ask = wz_capi_port::GetAsk {
                    keyexpr: asked,
                    wire: &source.wire,
                    of,
                };
                let leg = match asked_for.owner {
                    Some(owner) => leg.asked_for(owner),
                    None => leg,
                };
                match asked_for.filter {
                    Some(filter) => engine.get_through_filter(filter, ask, token, leg),
                    // Read as a constant first, so a build whose doors state no set keeps no branch.
                    None if cfg!(feature = "switch-doors") && snapshot_links.is_restricted() => {
                        engine.get_on_link_set(ask, snapshot_links, token, leg)
                    }
                    None => engine.get(ask, token, leg),
                }
            },
        )
    }
}

/// Ask a get on the session `on` names, what it asks `asks`. A refused target, then a refused set of
/// links, is answered before the session is read, as the zenoh-c ABI's statement doors answer
/// theirs; a closed session issues no get; the session's close waits for the get's closure to
/// finish and be dropped, and the place of its handle stands until then; a non-canonical or
/// pico-unsafe key is refused up front, as the declare paths refuse it: the fan is best-effort per
/// face, so a per-face reject would be swallowed and the call would report `Z_OK`. A query names
/// the caller's key in its own wire form, as pico's `_z_query` does
/// (`_z_declared_keyexpr_alias_to_wire(keyexpr, ...)`); a liveliness snapshot names it literally.
/// One body for every get a session asks, a query or a snapshot.
///
/// # Safety
/// The session and the key of `on` are null or live loans.
pub(crate) unsafe fn session_get(
    on: &OnSession,
    asks: &Asks<'_>,
    closure: CReplyClosure,
    get: &mut Getting<'_>,
) -> Result<ZResult, ZResult> {
    let target_peer = on.addressed?;
    let links = on.links.admitted_links()?;
    let handle = crate::session::open_session_handle(on.zs)?;
    #[cfg(feature = "congestion-control-check")]
    match asks {
        Asks::Query { shape, .. } => {
            crate::qos::congestion_admitted(Some(shape.qos.congestion_control), &handle.ext.policy)?
        }
        #[cfg(feature = "liveliness-get")]
        Asks::Tokens { .. } => {}
    }
    let held = crate::keyexpr::outbound_keyexpr(on.keyexpr, handle.ext.key_gate())?;
    // A key made of a text not in canon form is asked in its canon form, and refused where it has
    // none, before the get holds anything (`crate::keyexpr::with_sent_key`).
    // SAFETY: the caller's: the key of `on` is a live loan, whose text `held` was read above;
    // and `zs` was read open above, and its handle is not let go of within this door's call.
    unsafe {
        crate::keyexpr::with_sent_key(on.keyexpr, held, |ke, rewritten| {
            // Held last, once nothing is left to refuse the get, so no refusal has a hold to let
            // go of.
            let then = crate::session::session_let_go(on.zs);
            let engine = crate::session::engine_held(handle);
            let wire = match asks {
                Asks::Query { .. } if !rewritten => {
                    wire_key_of(on.keyexpr, crate::session::EngineHold::as_ref(engine))
                }
                _ => WireKey::literal(),
            };
            let source = GetSource {
                engine,
                keyexpr: ke,
                wire,
                asks,
                asked_for: GetFor {
                    target_peer,
                    node_fallback: on.fallback,
                    links,
                    ..GetFor::SESSION
                },
            };
            get.ask(&source, reply_callback(closure, Some(then)))
        })
    }
}

/// Adopt a moved reply closure and null the source, exactly as pico does
/// (`_z_closure_reply_t closure = callback->_this._val;
/// z_internal_closure_reply_null(&callback->_this);`).
///
/// From here the returned closure owns the C `drop(context)`, and because that
/// drop IS the get's completion signal, releasing it on an error path correctly
/// reports "this get is over". It is counted in no owner: the get's callback made of it
/// ([`reply_callback`]) holds whom the get is asked under instead.
/// Shared with `z_querier_get` and `z_liveliness_get`, which have the same
/// contract.
///
/// # Safety
/// `callback` must be a non-null, valid moved reply closure.
pub(crate) unsafe fn adopt_reply_closure(callback: *mut z_moved_closure_reply_t) -> CReplyClosure {
    let owned = &mut (*callback)._this;
    let adopted = CReplyClosure::uncounted(owned.context, owned.call, owned.drop);
    *owned = z_owned_closure_reply_t::null_value();
    adopted
}

/// R311y551 — the three request-QoS option fields, bundled so the shared
/// [`GetShape`] does not grow three more positional `c_int`s that a caller
/// could transpose silently. `z_get_options_t` and `z_querier_options_t` both
/// declare exactly these three, in this order, with the same pico enum types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PicoQueryQos {
    /// pico `z_congestion_control_t` — BLOCK is **1** here (inverted vs
    /// zenoh-c).
    pub(crate) congestion_control: crate::qos::z_congestion_control_t,
    /// pico `z_priority_t` — 1..=7, default `Z_PRIORITY_DATA` (5).
    pub(crate) priority: crate::qos::z_priority_t,
    /// Bypass batching for lower latency.
    pub(crate) is_express: bool,
    /// Where the query may go: the options' `allowed_destination` with
    /// `locality-options-query`, and without it the locality of every entity of the build
    /// (`default_locality`). Not a QoS field, but declared by
    /// the same two structs and inherited by a querier's gets the same way.
    pub(crate) destination: Locality,
}

impl PicoQueryQos {
    /// The options-default triple, used when the caller passes a NULL options
    /// pointer. Mirrors `z_get_options_default`
    /// (`vendor/zenoh-pico/src/api/api.c`): BLOCK / DATA / not-express, the
    /// congestion read from the request default
    /// (`CongestionControl::DEFAULT_REQUEST`). It packs
    /// to `QosLevel::DEFAULT`'s neighbourhood but NOT to it — pico's request
    /// default is BLOCK where the wire DEFAULT byte is DROP — so a default
    /// `z_get` does put a QoS ext on the wire, which is what pico itself does.
    pub(crate) const fn defaults() -> Self {
        Self {
            congestion_control: crate::qos::congestion_to_pico(
                wz_session_core::qos::CongestionControl::DEFAULT_REQUEST,
            ),
            priority: crate::qos::Z_PRIORITY_DEFAULT,
            is_express: false,
            destination: crate::locality::default_locality!("local-queryable"),
        }
    }
}

/// The engine's issue of one get, as [`fan_get_told`] hands it the key, the token that cancels it
/// and the get's one callback.
pub(crate) type IssueGet<'a> =
    dyn FnMut(&str, Option<TokenRef>, crate::session::Reply) -> Result<usize, Refusal> + 'a;

// Its tests ask a session of the cooperative engine that listens.
#[cfg(all(test, feature = "peer", feature = "link-tcp"))]
pub(crate) fn fan_get(
    engine: &EngineHold,
    kind: crate::object_slot::Kind,
    callback: crate::session::Reply,
    keyexpr: &str,
    token: Option<TokenRef>,
    issue: &mut IssueGet<'_>,
) -> ZResult {
    fan_get_told(
        engine,
        kind,
        callback,
        keyexpr,
        token,
        crate::get_end::GetExt::NONE,
        issue,
    )
}

/// Ask one C get of the engine across every connected face and, where its destination admits
/// session-local traffic, of the session's own queryables, returning `Z_OK`. The legs are the
/// engine's one get ([`wz_capi_port::SessionApi::get`]): the tokio engine's registry fan,
/// shared with the zenoh-c ABI, or the cooperative engine's links, groups and own queryables.
///
/// A get is handed to the engine with its token, which the engine registers the get's fan on
/// before any leg is asked, keeping the fan in its own record of the get, so the door keeps no
/// registration; a token already cancelling refuses the get (`Refusal::Cancelled`,
/// `Z_ERR_CANCELLED`, as pico's `_z_query` answers the handler's refusal,
/// `vendor/zenoh-pico/src/session/cancellation.c` @ `? Z_ERR_CANCELLED`). A get with no told end
/// is handed as its one callback, made of its C closure ([`reply_callback`]), and lies in no
/// place: the engine's row of it is all it holds, and the engine's table of pending gets is what
/// refuses one past its bound. A told get on the cooperative engine is so too: its callback holds
/// how its end is told (`crate::callbacks::PicoReply::told`), so the engine's row is all of it
/// and `kind` names no place. On the tokio engine a told get lies in a place of its session's
/// (`GetPlace`, of `kind`): its callback and how its end is told. A session with no place left
/// refuses it, as pico refuses a pending query its heap cannot hold
/// (`_Z_ERR_SYSTEM_OUT_OF_MEMORY`), the callback dropped, so the get is reported over with
/// nothing sent; the engine is handed a callback over the place (`get_callback`), whose drop at
/// the get's end gives the place back. The door reads nothing of the get after it handed the
/// callback over: the engine may have ended the get before it returned.
///
/// The get's end is told through the door's half `ext` names, when it names one: an engine that
/// keeps no end of a get refuses it with `ZEXT_ERR_UNSUPPORTED` before anything of it is made,
/// and the get's callback, or its place, keeps how the end reaches the program, told as the engine
/// lets the callback go, the door telling nothing of it after.
///
/// An engine issues its legs with none of its locks held across a leg: a leg can
/// stage work whose drain fires a C callback, and a pico callback is explicitly
/// allowed to re-enter the session (`z_put` from inside one is supported).
///
/// Zero legs is `Z_OK` with no query issued: the engine drops the callback within the call, so
/// the C `drop(context)` runs on the C thread and the get completes immediately with no reply.
/// That is pico's own behaviour for an empty peer set — `_z_query` runs
/// `_z_drop_handler_execute(dropper, arg)` on the caller thread when `remaining_finals == 0`
/// (`src/net/primitives.c:560-562`).
///
/// `issue` is the engine's call, handed `keyexpr`, the key the get asks under, which the engine
/// keeps in the get's rows, the get's token, and the get's callback: the engine's one get, of a
/// query or of a liveliness snapshot. Both are asked in the one way, so the place, the
/// cancellation, the callback's ownership and the order they are dropped in are stated once.
/// It is compiled once: `issue` is a trait object, the edge where the two kinds part, so a
/// build with both links one body of the fan and not a copy for each.
pub(crate) fn fan_get_told(
    engine: &EngineHold,
    kind: crate::object_slot::Kind,
    callback: crate::session::Reply,
    keyexpr: &str,
    token: Option<TokenRef>,
    ext: crate::get_end::GetExt,
    issue: &mut IssueGet<'_>,
) -> ZResult {
    // SAFETY: the door's half stands for the door's call, which this one is within.
    #[cfg(feature = "get-options")]
    let door = unsafe { ext.door() };
    #[cfg(feature = "get-options")]
    if door.is_some() && !engine.tells_get_ends() {
        return crate::result::ZEXT_ERR_UNSUPPORTED;
    }
    #[cfg(not(feature = "get-options"))]
    let _ = ext;
    // The token is the get's, handed to the engine, which registers the get's fan on it before
    // any leg is asked and keeps it with its own record of the get, after its callback.
    let issued = {
        // The get's row is all of it, a told one's end in its callback: no place of `kind`.
        let _ = (engine, kind);
        #[cfg(feature = "get-options")]
        let callback = match door {
            Some(door) => callback.told(door),
            None => callback,
        };
        issue(keyexpr, token, callback)
    };
    // R2959 — a declared key goes out as its alias where the leg can name one, and the row's
    // reply gate still matches the literal. The engine drops the callback once the get is over,
    // within the call for one that reached nobody or was refused: nothing of the get is read
    // after.
    match issued {
        // Zero legs included: a get that reached nobody is over, as pico's is.
        Ok(_) => Z_OK,
        Err(refused) => refusal_code(refused, Door::Get),
    }
}

/// The body of `z_get`: the get written once, on this frame, as its engine reads it
/// (`wz_capi_port::GetOrder`), from the options as zenoh-pico's door reads them
/// (`vendor/zenoh-pico/src/api/api.c` @ `z_get_options_default(&opt);`), and handed to the
/// engine's one issue of a get (`wz_capi_coop::Session::issue_get`), which asks the key in the
/// form read here.
///
/// What the options move in is taken first, before any refusal, and let go of on every path with
/// this frame, as zenoh-pico drops the moved bytes, the encoding and the token at every exit; the
/// closure is adopted next, so every refusal after it reports the get over by its drop. The
/// session is read open, the request's congestion admitted, the key judged by the session's gate
/// and its form read (`crate::keyexpr::declared_form`) before the session's life is: a key with no
/// form is refused whatever the session is. A session driven by the program with no link up asks
/// nobody, and the get ends at once as zenoh-pico's with no peer does.
///
/// # Safety
/// `zs` and `keyexpr` are null or live loans; `parameters` is the caller's; `callback` is null
/// or a valid moved reply closure; `options` is null or a live `z_get_options_t` whose moved
/// fields are null or moved values this crate produced.
#[inline(never)]
unsafe fn order_get(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    parameters: &[u8],
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
) -> Result<ZResult, ZResult> {
    let mut defaults = core::mem::MaybeUninit::<z_get_options_t>::uninit();
    // SAFETY: the caller's; the defaults are written whole before they are read.
    let opt: &z_get_options_t = unsafe {
        if options.is_null() {
            z_get_options_default(defaults.as_mut_ptr());
            defaults.assume_init_ref()
        } else {
            &*options
        }
    };
    // SAFETY: each moved field is null or a moved value of its kind, as the caller says.
    let (payload, attachment, encoding) = unsafe {
        (
            crate::pubsub::take_moved_bytes(opt.payload),
            crate::pubsub::take_moved_bytes(opt.attachment),
            crate::encoding::take_moved_encoding(opt.encoding.cast()),
        )
    };
    // SAFETY: as above.
    #[cfg(feature = "unstable-api")]
    let (source_info, token) = unsafe {
        (
            crate::pubsub::source_info_hint_of(opt.source_info.cast_const()),
            crate::cancellation::take_moved_cancellation_token(opt.cancellation_token),
        )
    };
    #[cfg(not(feature = "unstable-api"))]
    let (source_info, token) = (
        None::<wz_session_core::sample::SourceInfo>,
        None::<Strong<CancellationToken>>,
    );
    if callback.is_null() {
        return Err(Z_ERR_NULL);
    }
    // SAFETY: the caller's: a valid moved reply closure.
    let closure = unsafe { adopt_reply_closure(callback) };
    // A payload or an attachment the program moved out of a callback's sample had no room to be
    // copied: the get is refused with its code, once its closure is adopted.
    fn lent(
        slot: &Result<Option<crate::bytes::Flat>, crate::bytes::NoRoom>,
    ) -> Result<&[u8], ZResult> {
        match slot {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => Ok(&[]),
            Err(no_room) => Err(no_room.code()),
        }
    }
    let (payload, attachment) = (lent(&payload)?, lent(&attachment)?);
    // SAFETY: the caller's: a live loan or null.
    let handle = unsafe { crate::session::open_session_handle(zs) }?;
    #[cfg(feature = "congestion-control-check")]
    crate::qos::congestion_admitted(Some(opt.congestion_control), &handle.ext.policy)?;
    // SAFETY: the caller's: a live loan or null, whose text the gate reads first.
    let key = unsafe { crate::keyexpr::outbound_keyexpr(keyexpr, handle.ext.key_gate()) }?;
    // SAFETY: as above; `key` is its text.
    let canon = unsafe { crate::keyexpr::declared_form(keyexpr, key) }?;
    let engine = crate::session::engine_held(handle);
    // A get on a prepared session has no one to ask, and one on a closed session, or one whose
    // close has begun, is refused as every call on it is.
    let refused = crate::pubsub::life_refusal(engine);
    if refused != Z_OK {
        return Err(refused);
    }
    if engine.write_unlinked() {
        return Ok(Z_OK);
    }
    // Held last, once nothing is left to refuse the get but its engine, which lets it go with the
    // callback.
    // SAFETY: `zs` was read open above, and its handle is not let go of within this call.
    let then = unsafe { crate::session::session_let_go(zs) };
    let callback = reply_callback(closure, Some(then));
    let mut parts = QueryParts::PLAIN;
    parts.parameters = parameters;
    parts.anyke = appends_anyke(parameters_has_anyke(parameters), opt.accept_replies);
    parts.consolidation = Some(consolidation_from_pico(opt.consolidation.mode, parameters));
    parts.target = match opt.target {
        Z_QUERY_TARGET_ALL => Some(QueryTarget::All),
        Z_QUERY_TARGET_ALL_COMPLETE => Some(QueryTarget::AllComplete),
        _ => None,
    };
    parts.timeout_ms = get_timeout_ms(opt.timeout_ms);
    parts.qos = QosLevel::from_parts(
        crate::qos::priority_from_pico(opt.priority),
        crate::qos::congestion_from_pico(opt.congestion_control),
        opt.is_express,
    );
    let encoding = match encoding.as_ref() {
        Some(encoding) => encoding.view(),
        None => EncodingRef {
            packed_id: 0,
            schema: None,
        },
    };
    parts.value = Some((encoding, payload));
    parts.source_info = source_info.as_ref();
    parts.attachment = attachment;
    let order = wz_capi_port::GetOrder {
        keyexpr: key,
        canon,
        wire: match canon {
            // SAFETY: the caller's: a live loan.
            None => unsafe { wire_key_of(keyexpr, EngineHold::as_ref(engine)) },
            Some(_) => WireKey::literal(),
        },
        query: QueryAsk {
            parts: parts.composed(),
            #[cfg(feature = "locality-options-query")]
            allowed_destination: crate::locality::locality_from_pico(opt.allowed_destination),
            #[cfg(not(feature = "locality-options-query"))]
            allowed_destination: crate::locality::default_locality!("local-queryable"),
            deadline_told: wz_session_core::reply_sink::DeadlineTold::Silent,
            ..QueryAsk::PLAIN
        },
    };
    match engine.issue_get(&order, token.map(TokenRef::shared), callback) {
        Ok(_) => Ok(Z_OK),
        Err(refused) => Err(refusal_code(refused, Door::Get)),
    }
}

/// Send a distributed query (pico `z_get`). Consumes the moved closure and the
/// moved `options->payload` / `options->attachment`.
///
/// `parameters` is a NUL-terminated C string; pico's own `z_get` is exactly this
/// `strlen` delegation to [`z_get_with_parameters_substr`]
/// (`src/api/api.c:1743-1746`).
///
/// Of `options`: `payload`, `attachment`, `target`, `timeout_ms` and
/// `accept_replies` are honoured — the last on BOTH halves (the `_anyke`
/// selector append and the get's row, which judges each reply's key).
///
/// `consolidation` is TRANSMITTED but not applied: see `THE CONSOLIDATION
/// DIVERGENCE` in the module doc. `encoding` is unreachable (opaque, no exported
/// constructor).
///
/// R311y551 — `congestion_control` / `priority` / `is_express` are HONOURED.
/// This paragraph used to record them as "carried for layout and dropped — a
/// NAMED DIVERGENCE ... wz's `QueryOptions` has no QoS arm to route them to",
/// which was an accurate description of a missing seam rather than of a design
/// choice. The seam now exists (`QueryOptions::qos` ->
/// `QueryMetadata::qos` -> `RequestQueryBuilder::request_qos`), so the three
/// pack into the `_z_n_qos_t` byte on the Request exactly as pico's `z_get`
/// does (`api.c:1773`).
#[no_mangle]
pub unsafe extern "C" fn z_get(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    parameters: *const core::ffi::c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
) -> ZResult {
    guarded(|| {
        let len = crate::abi::c_str_len(parameters);
        match order_get(
            zs,
            keyexpr,
            parameters_in(parameters, len),
            callback,
            options,
        ) {
            Ok(code) | Err(code) => code,
        }
    })
}

/// Send a distributed query with explicitly-sized parameters (pico
/// `z_get_with_parameters_substr`) — the variant for a selector that is a
/// SUBSTRING of a larger buffer and so not NUL-terminated at its end.
#[no_mangle]
pub unsafe extern "C" fn z_get_with_parameters_substr(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    parameters: *const core::ffi::c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
) -> ZResult {
    guarded(|| {
        get_family(
            GetFrom::Session {
                on: OnSession::of(zs, keyexpr),
                options,
            },
            parameters,
            parameters_len,
            callback,
            crate::get_end::GetExt::NONE,
        )
    })
}

// --- loaned-reply accessors ------------------------------------------------

/// Whether the reply is a data reply rather than an error (pico
/// `z_reply_is_ok`). A null / spent reply reports `false`, the conservative
/// answer (pico would dereference and crash).
#[no_mangle]
pub unsafe extern "C" fn z_reply_is_ok(reply: *const z_loaned_reply_t) -> bool {
    guard_val(|| reply_marshal(reply).is_some_and(|marshal| marshal.is_ok))
}

/// Borrow a data reply's sample (pico `z_reply_ok`). The C side must check
/// [`z_reply_is_ok`] first — pico documents the same precondition; here a
/// mismatched call yields null rather than a garbage sample.
///
/// Read the sample's Put/Del discriminant with `z_sample_kind`: R3a's
/// `z_query_reply_del` can produce a Del reply, whose payload is legitimately
/// empty.
#[no_mangle]
pub unsafe extern "C" fn z_reply_ok(reply: *const z_loaned_reply_t) -> *const z_loaned_sample_t {
    guard_val(|| match reply_marshal(reply) {
        Some(marshal) if marshal.is_ok => marshal.sample.as_loaned(),
        _ => core::ptr::null(),
    })
}

/// Borrow an error reply's error (pico `z_reply_err`). Null unless the reply is
/// an Err — the mirror of [`z_reply_ok`]'s gate.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err(
    reply: *const z_loaned_reply_t,
) -> *const z_loaned_reply_err_t {
    guard_val(|| match reply_marshal(reply) {
        Some(marshal) if !marshal.is_ok => {
            marshal as *const ReplyMarshal as *const z_loaned_reply_err_t
        }
        _ => core::ptr::null(),
    })
}

/// An owned reply of a loaned one (pico `z_reply_clone`): a copy of one lent to a callback, one
/// owner more of one kept already.
///
/// Routed through the SAME `clone_reply_marshal` `z_reply_take_from_loaned` uses, so the two
/// cannot diverge.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a live loaned
/// reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_clone(
    dst: *mut z_owned_reply_t,
    this_: *const z_loaned_reply_t,
) -> ZResult {
    crate::abi::element_copy_into(
        dst.cast(),
        this_.cast(),
        <z_owned_reply_t>::facts(),
        <z_owned_reply_t>::keep_copy,
    )
}

/// The global id of the entity that sent a reply (pico
/// `z_reply_replier_id`), `false` when the reply carried none.
///
/// The id is the one the Response names in its responder extension, for an Ok
/// reply and an Err alike, and not the source of the reply's sample: a reply
/// routed through a node, or one whose queryable stated a source info of its own,
/// names a source other than its replier. `false`, with `out_id` left as it
/// was, where the id names neither a node nor an entity, as pico's
/// `_z_entity_global_id_check` judges it (`vendor/zenoh-pico/src/api/api.c` @
/// `if (_z_entity_global_id_check(&reply->data.replier_id)) {`): a Response with
/// no responder extension, whose id pico leaves all zero.
///
/// # Safety
/// `reply` must be null or a live loaned reply; `out_id` must be null or valid
/// and writable.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_reply_replier_id(
    reply: *const z_loaned_reply_t,
    out_id: *mut crate::entity::z_entity_global_id_t,
) -> bool {
    guard_val(|| {
        if out_id.is_null() {
            return false;
        }
        let Some(marshal) = reply_marshal(reply) else {
            return false;
        };
        let replier = marshal.replier;
        if replier.zid.id == crate::zid::z_id_t::empty().id && replier.eid == 0 {
            return false;
        }
        *out_id = replier;
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Put reply of `"demo/stamped"` whose timestamp, when it has one, is held as parts, as every
    /// record states it.
    fn stamped(time: Option<u64>) -> ReplyRef<'static> {
        ReplyRef {
            timestamp: time
                .map(|time| wz_session_core::reply_stage::TimestampParts { time, zid: &[7, 8] }),
            ..ReplyRef::new(1, "demo/stamped", ReplyKind::Put, b"v")
        }
    }

    /// `then` of the marshal a callback is lent for `view`, each byte string of which lies in one
    /// slice.
    fn lent_reply<R>(view: &ReplyRef<'_>, then: impl FnOnce(&ReplyMarshal) -> R) -> R {
        let (mut then, mut answer) = (Some(then), None);
        let lent = lend_parts(view, HeldPayloadPieces::Whole, &mut |parts| {
            answer = then.take().map(|then| lent_over(view, parts, then));
        });
        assert!(lent, "a reply that lies whole is lent");
        answer.expect("lent once")
    }

    /// `then` of the marshal a callback is lent for `view` read with its byte strings in `parts`,
    /// as [`hand_whole`] lends it.
    fn lent_over<R>(
        view: &ReplyRef<'_>,
        parts: &ReplyParts<'_>,
        then: impl FnOnce(&ReplyMarshal) -> R,
    ) -> R {
        let sample = ReplyMarshal::sample_of(view, parts);
        // SAFETY: the marshal is let go before `sample`, `view` and `parts`.
        let marshal = unsafe { ReplyMarshal::lent(view, &sample, parts.payload) };
        then(&marshal)
    }

    /// `then` of a reply kept of the lent `lent`, written where it lies and let go of after.
    fn kept_reply<R>(lent: &ReplyMarshal, then: impl FnOnce(&ReplyMarshal) -> R) -> R {
        let mut at = core::mem::MaybeUninit::<KeptReply>::uninit();
        // SAFETY: a place of its own for the kept reply, written whole, read where it lies and
        // dropped once.
        unsafe {
            KeptReply::write_at(at.as_mut_ptr(), lent).expect("room for the copy");
            let answer = then(&(*at.as_ptr()).marshal);
            core::ptr::drop_in_place(at.as_mut_ptr());
            answer
        }
    }

    /// A reply names the node at the far end of its link where its engine stated one, and a copy
    /// kept past its callback keeps it; a reply its engine stated none for is answered as one of no
    /// link. Turned red by a marshal that does not read it off its view (`ReplyMarshal::sample_of`) or a
    /// kept copy that drops it (`SampleParts::write_kept`).
    #[cfg(feature = "link-peer")]
    #[test]
    fn a_reply_and_its_kept_copy_name_the_link_peer() {
        use crate::result::{ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_OK};
        let read = |marshal: &ReplyMarshal| {
            let mut out = crate::zid::z_id_t { id: [0; 16] };
            let loaned = marshal as *const ReplyMarshal as *const z_loaned_reply_t;
            // SAFETY: a reply this crate marshalled, and an out of this frame.
            let code = unsafe { crate::link_peer::zext_reply_get_link_peer(loaned, &mut out) };
            (code, out.id)
        };
        let mut id = [0u8; 16];
        id[..4].copy_from_slice(&[0xc1; 4]);
        let (named, none) = if crate::link_peer::CARRIED {
            ((Z_OK, id), ZEXT_ERR_NOT_FOUND)
        } else {
            ((ZEXT_ERR_UNSUPPORTED, [0; 16]), ZEXT_ERR_UNSUPPORTED)
        };
        let view = stamped(Some(42));
        let linked = ReplyRef {
            link_peer: wz_session_core::session_zid::SessionZid::new(&[0xc1; 4]).ok(),
            ..view
        };
        lent_reply(&linked, |marshal| {
            assert_eq!(read(marshal), named);
            kept_reply(marshal, |kept| {
                assert_eq!(read(kept), named, "the kept copy keeps it");
            });
        });
        lent_reply(&view, |plain| {
            assert_eq!(read(plain).0, none, "a reply of no link");
        });
    }

    /// A reply's payload is read where the view holds it, with nothing copied for the callback,
    /// and a reply kept past it holds a copy of its own.
    #[test]
    fn a_reply_reads_its_payload_in_place_and_a_kept_one_copies_it() {
        let view = stamped(Some(42));
        let read = |marshal: &ReplyMarshal| {
            // SAFETY: the marshal is bound and alive while it is read.
            unsafe {
                crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(marshal.sample.as_loaned()))
                    .expect("a payload")
                    .as_slice()
                    .as_ptr()
            }
        };
        lent_reply(&view, |marshal| {
            assert_eq!(
                read(marshal),
                view.payload.flat().expect("one slice").as_ptr(),
                "read where the view holds it"
            );
            kept_reply(marshal, |kept| {
                assert_ne!(
                    read(kept),
                    view.payload.flat().expect("one slice").as_ptr(),
                    "the kept reply owns its bytes"
                );
            });
        });
    }

    /// What a C reply callback read of the reply it was handed, through the program's accessors.
    #[derive(Debug, Default, PartialEq)]
    struct ReadReply {
        calls: usize,
        ok: bool,
        key: String,
        payload: Option<Vec<u8>>,
    }

    unsafe extern "C" fn read_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        let read = &mut *context.cast::<ReadReply>();
        read.calls += 1;
        read.ok = z_reply_is_ok(reply);
        let payload = if read.ok {
            let sample = z_reply_ok(reply);
            read.key = crate::keyexpr::keyexpr_str(crate::pubsub::z_sample_keyexpr(sample))
                .expect("a key")
                .to_owned();
            crate::pubsub::z_sample_payload(sample)
        } else {
            z_reply_err_payload(z_reply_err(reply))
        };
        read.payload = crate::bytes::bytes_ref(payload).map(|bytes| bytes.as_slice().to_vec());
    }

    /// A get's callback hands its C closure a reply whose accessors read what the record holds: a
    /// data reply's key and payload, and an error's payload. Turned red by a hand-out that passes
    /// the program another pointer or context.
    #[test]
    fn a_gets_callback_reads_through_its_accessors_what_the_reply_holds() {
        let mut read = ReadReply::default();
        let context = (&mut read as *mut ReadReply).cast::<c_void>();
        let callback = reply_callback(
            CReplyClosure::uncounted(context, Some(read_reply), None),
            None,
        );
        let hand = |reply: &ReplyRef<'_>| {
            wz_session_core::callbacks::GetCallback::hand(&callback, reply);
            // SAFETY: the context is `read`, which the callback wrote and returned from.
            unsafe { core::mem::take(&mut *context.cast::<ReadReply>()) }
        };
        assert_eq!(
            hand(&stamped(Some(42))),
            ReadReply {
                calls: 1,
                ok: true,
                key: "demo/stamped".to_owned(),
                payload: Some(b"v".to_vec()),
            }
        );
        assert_eq!(
            hand(&ReplyRef::new(2, "", ReplyKind::Err, b"boom")),
            ReadReply {
                calls: 1,
                ok: false,
                key: String::new(),
                payload: Some(b"boom".to_vec()),
            }
        );
        drop(callback);
    }

    /// A reply whose byte strings its answerer lends along chains of its chunks, as a cache of the
    /// session answers its own get, is marshalled with each of them whole, in order, read from a
    /// copy held for the call: its payload, attachment, schema and timestamp. An error lent along
    /// a chain is read whole the same way; a reply that lies whole is lent where it
    /// lies, with no copy; and one the pools have no room to copy is not lent at all. Turned red by
    /// a copy of a walked run's first slice alone, a part of the copy dropped, a copy made of a
    /// reply that lies whole (`lend_parts`), or a reply lent with no room for its copy.
    #[test]
    fn a_reply_lent_walked_is_read_whole_from_a_copy_held_for_the_call() {
        use wz_heap::chunks::{ChunkId, ChunkSpan};
        use wz_session_core::byte_run::{laid_in_chunks, ChainRun};
        let (mut payload, mut schema, mut attachment) = ([0u8; 32], [0u8; 32], [0u8; 32]);
        let payload = laid_in_chunks(&mut payload, 3, b"PAYLOAD").expect("a chain");
        let schema = laid_in_chunks(&mut schema, 2, b"text").expect("a chain");
        let attachment = laid_in_chunks(&mut attachment, 3, b"ATTACHED").expect("a chain");
        let view = ReplyRef {
            payload: payload.run(),
            encoding: Some((0x0B, Some(schema.run()))),
            attachment: Some(attachment.run()),
            ..stamped(Some(42))
        };
        let mut read = None;
        let lent = lend_parts(&view, HeldPayloadPieces::Whole, &mut |parts| {
            lent_over(&view, parts, |marshal| {
                let sample = marshal.sample.as_loaned();
                // SAFETY: the sample is the marshal's, alive and bound while it is read.
                read = Some(unsafe {
                    let bytes = |bytes: *const crate::abi::z_loaned_bytes_t| {
                        crate::bytes::bytes_ref(bytes)
                            .expect("bytes")
                            .as_slice()
                            .to_vec()
                    };
                    let encoding = crate::pubsub::z_sample_encoding(sample);
                    let state = &*(*encoding).handle.cast::<crate::encoding::EncodingState>();
                    (
                        bytes(crate::pubsub::z_sample_payload(sample)),
                        bytes(crate::pubsub::z_sample_attachment(sample)),
                        state.view().schema.map(<[u8]>::to_vec),
                        (*crate::pubsub::z_sample_timestamp(sample)).time,
                    )
                });
            });
        });
        assert!(lent, "a reply lent walked is lent whole");
        assert_eq!(
            read,
            Some((
                b"PAYLOAD".to_vec(),
                b"ATTACHED".to_vec(),
                Some(b"text".to_vec()),
                42
            ))
        );

        let error = ReplyRef {
            payload: payload.run(),
            ..ReplyRef::new(1, "demo/err", ReplyKind::Err, &[])
        };
        let mut error_read = None;
        lend_parts(&error, HeldPayloadPieces::Whole, &mut |parts| {
            lent_over(&error, parts, |marshal| {
                // SAFETY: the error of a marshal alive while it is read.
                error_read = unsafe {
                    crate::bytes::bytes_ref(z_reply_err_payload(z_reply_err(
                        core::ptr::from_ref(marshal).cast(),
                    )))
                }
                .map(|bytes| bytes.as_slice().to_vec());
            });
        });
        assert_eq!(error_read, Some(b"PAYLOAD".to_vec()), "an error, whole");

        let flat = stamped(Some(42));
        let mut at = None;
        lend_parts(&flat, HeldPayloadPieces::Whole, &mut |parts| {
            at = parts.payload.flat().map(<[u8]>::as_ptr);
        });
        assert_eq!(
            at,
            flat.payload.flat().map(<[u8]>::as_ptr),
            "a reply that lies whole is lent where it lies"
        );

        // A run longer than any block of the pools: one chunk's bytes, its length claimed past them.
        let mut one = [0u8; 8];
        laid_in_chunks(&mut one, 4, b"huge").expect("a chunk");
        let huge = ChainRun::of(
            ChunkSpan::over_bytes(&mut one, 8),
            ChunkId::FIRST,
            0,
            usize::MAX / 2,
        );
        let too_long = ReplyRef {
            payload: huge.run(),
            ..stamped(None)
        };
        let mut called = false;
        assert!(
            !lend_parts(&too_long, HeldPayloadPieces::Whole, &mut |_| called = true),
            "no room for the copy, nothing is lent"
        );
        assert!(!called);
    }

    /// Under `held-payload-pieces` at `fragments` a reply's payload its answerer lends along a chain
    /// of its chunks is lent as a chain of those pieces, no byte copied, and refused the contiguous
    /// view, while its attachment lent so is laid whole; a reply kept past the call lays its payload
    /// whole; and a payload too long for any block is lent all the same, as nothing copies it.
    /// Turned red by a payload laid whole under `fragments` (`lend_parts`), a marshal that views
    /// its sample's slice in place of the chain (`ReplyMarshal::lent`), or a kept copy that reads
    /// that slice (`SampleParts::write_kept`).
    #[test]
    fn a_reply_lent_walked_lends_its_payload_as_its_pieces_under_fragments() {
        use wz_heap::chunks::{ChunkId, ChunkSpan};
        use wz_session_core::byte_run::{laid_in_chunks, ChainRun};
        let (mut payload, mut attachment) = ([0u8; 32], [0u8; 32]);
        let payload = laid_in_chunks(&mut payload, 3, b"PAYLOAD").expect("a chain");
        let attachment = laid_in_chunks(&mut attachment, 3, b"ATTACHED").expect("a chain");
        let view = ReplyRef {
            payload: payload.run(),
            attachment: Some(attachment.run()),
            ..stamped(Some(42))
        };
        let mut slices = 0usize;
        payload.run().each(&mut |_| slices = slices.wrapping_add(1));
        assert!(slices > 1, "CONTROL: the payload lies in several chunks");
        let mut read = None;
        let lent = lend_parts(&view, HeldPayloadPieces::Fragments, &mut |parts| {
            lent_over(&view, parts, |marshal| {
                let sample = marshal.sample.as_loaned();
                // SAFETY: the sample is the marshal's, alive and bound while it is read.
                let (pieces, flat, bytes, attachment) = unsafe {
                    let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample))
                        .expect("a payload");
                    let attachment =
                        crate::bytes::bytes_ref(crate::pubsub::z_sample_attachment(sample))
                            .expect("an attachment");
                    (
                        payload.pieces(),
                        payload.flat().is_some(),
                        payload.copied().expect("room").as_slice().to_vec(),
                        attachment.flat().map(<[u8]>::to_vec),
                    )
                };
                let kept = kept_reply(marshal, |kept| {
                    let sample = kept.sample.as_loaned();
                    // SAFETY: the copy is bound and alive while it is read.
                    unsafe { crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample)) }
                        .and_then(crate::bytes::ByteBuf::flat)
                        .map(<[u8]>::to_vec)
                });
                read = Some((pieces, flat, bytes, attachment, kept));
            });
        });
        assert!(lent);
        assert_eq!(
            read,
            Some((
                slices,
                false,
                b"PAYLOAD".to_vec(),
                Some(b"ATTACHED".to_vec()),
                Some(b"PAYLOAD".to_vec())
            ))
        );

        let mut one = [0u8; 8];
        laid_in_chunks(&mut one, 4, b"huge").expect("a chunk");
        let huge = ChainRun::of(
            ChunkSpan::over_bytes(&mut one, 8),
            ChunkId::FIRST,
            0,
            1 << 40,
        );
        let too_long = ReplyRef {
            payload: huge.run(),
            ..stamped(None)
        };
        let mut len = None;
        assert!(lend_parts(
            &too_long,
            HeldPayloadPieces::Fragments,
            &mut |parts| {
                len = Some(parts.payload.len());
            }
        ));
        assert_eq!(len, Some(1 << 40), "lent where it lies, not copied");
    }

    /// A reply and a reply error are cloned through one body: each owned copy holds a kept reply
    /// of its own, a null destination is refused, and a null source is refused with the
    /// destination left null whatever it held.
    ///
    /// # Control
    ///
    /// A body that does not null the destination before it refuses a null source leaves the
    /// stale handle in place and reds the last assertion.
    #[test]
    fn both_reply_clones_keep_a_copy_through_one_body() {
        lent_reply(&stamped(Some(42)), both_clones_of);
    }

    /// [`both_reply_clones_keep_a_copy_through_one_body`] of the reply `marshal` lent.
    fn both_clones_of(marshal: &ReplyMarshal) {
        let at = core::ptr::from_ref(marshal);
        // SAFETY: a bound marshal, as a callback is lent it; each clone is dropped once, and the
        // stale handle below is never read.
        unsafe {
            let mut reply: z_owned_reply_t = core::mem::zeroed();
            assert_eq!(z_reply_clone(&mut reply, at.cast()), Z_OK);
            assert!(!reply.handle.is_null());
            assert_ne!(
                reply.handle.cast_const(),
                at.cast::<c_void>(),
                "a copy of its own"
            );
            let mut err = z_owned_reply_err_t {
                handle: core::ptr::null_mut(),
                _pad: [0u8; REPLY_ERR_BYTES - core::mem::size_of::<*mut c_void>()],
            };
            assert_eq!(z_reply_err_clone(&mut err, at.cast()), Z_OK);
            assert!(!err.handle.is_null());
            assert_ne!(err.handle, reply.handle, "each clone keeps its own");
            z_reply_drop(z_reply_move(&mut reply));
            z_reply_err_drop(z_reply_err_move(&mut err));

            assert_eq!(z_reply_clone(core::ptr::null_mut(), at.cast()), Z_ERR_NULL);
            err.handle = at.cast_mut().cast::<c_void>();
            assert_eq!(z_reply_err_clone(&mut err, core::ptr::null()), Z_ERR_NULL);
            assert!(
                err.handle.is_null(),
                "a refused clone leaves its destination null"
            );
        }
    }

    /// A kept reply's parts are written where they lie in the copy and read back as the reply lent
    /// them once the lent one is gone: its payload, its attachment and its timestamp. Turned red
    /// by a copy that writes its parts anywhere but its own field (`KeptReply::write_at`)
    /// or reads one part for another.
    #[test]
    fn a_kept_reply_reads_back_the_parts_it_was_lent() {
        let view = ReplyRef {
            attachment: Some(wz_session_core::byte_run::ReplyRun::of(b"att")),
            ..stamped(Some(42))
        };
        lent_reply(&view, |marshal| kept_reply(marshal, kept_parts_read_back));
    }

    /// [`a_kept_reply_reads_back_the_parts_it_was_lent`] of the kept reply `kept`.
    fn kept_parts_read_back(kept: &ReplyMarshal) {
        let sample = kept.sample.as_loaned();
        // SAFETY: the copy is bound and alive while it is read.
        unsafe {
            let bytes = |at| {
                crate::bytes::bytes_ref(at)
                    .expect("a part")
                    .as_slice()
                    .to_vec()
            };
            assert_eq!(bytes(crate::pubsub::z_sample_payload(sample)), b"v");
            assert_eq!(bytes(crate::pubsub::z_sample_attachment(sample)), b"att");
            let stamp = &*crate::pubsub::z_sample_timestamp(sample);
            assert!(stamp.valid);
            assert_eq!(stamp.time, 42);
            assert_eq!(stamp.id.id[..2], [7, 8]);
        }
    }

    /// A kept reply cloned is the one object held once more: the clone takes no place of the pool
    /// of replies, reads the reply after the first owner's drop, and the place goes back at the
    /// last owner's drop alone. An owned error of the kept reply is one owner more of it too.
    /// Turned red by a clone of a kept reply that copies it (another handle), or a drop that gives
    /// the place back while an owner still holds it.
    #[test]
    fn a_kept_reply_cloned_is_one_object_given_back_at_its_last_owners_drop() {
        let view = stamped(Some(42));
        // SAFETY: a marshal as a callback is lent it; the first clone is a kept reply of its own,
        // each further owner holds it, and each owner lets it go once.
        unsafe {
            let kept = lent_reply(&view, |lent| {
                clone_reply_marshal(core::ptr::from_ref(lent).cast()).expect("a copy")
            });
            assert_eq!((*kept.cast::<ReplyMarshal>()).holders.held(), 1);
            let again = clone_reply_marshal(kept.cast()).expect("one owner more");
            assert_eq!(again, kept, "the one object, no place of its own");
            let mut err = z_owned_reply_err_t {
                handle: core::ptr::null_mut(),
                _pad: [0u8; REPLY_ERR_BYTES - core::mem::size_of::<*mut c_void>()],
            };
            assert_eq!(z_reply_err_clone(&mut err, kept.cast()), Z_OK);
            assert_eq!(
                err.handle, kept,
                "an owned error of it holds the same object"
            );
            assert_eq!((*kept.cast::<ReplyMarshal>()).holders.held(), 3);
            assert!(!let_go_of_reply(kept), "two owners still hold it");
            assert!(!let_go_of_reply(err.handle), "one owner still holds it");
            let marshal = &*again.cast::<ReplyMarshal>();
            let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(
                marshal.sample.as_loaned(),
            ))
            .expect("a payload");
            assert_eq!(
                view.payload,
                payload.as_slice(),
                "read after the other owners let go"
            );
            assert!(let_go_of_reply(again), "the last owner gives it back");
        }
    }

    /// A kept reply of one owner, never cloned, gives its place back at that owner's drop.
    /// Turned red by a kept reply that counts no owner of its own (its drop would leave it held for
    /// good).
    #[test]
    fn a_kept_reply_of_one_owner_is_given_back_at_its_drop() {
        lent_reply(&stamped(None), |lent| {
            assert_eq!(lent.holders.held(), 0, "no owner holds a lent reply");
            // SAFETY: a marshal as a callback is lent it; its one kept copy is let go of once.
            unsafe {
                let kept = clone_reply_marshal(core::ptr::from_ref(lent).cast()).expect("a copy");
                assert_ne!(
                    kept.cast_const(),
                    core::ptr::from_ref(lent).cast::<c_void>()
                );
                assert!(let_go_of_reply(kept), "its one owner gives it back");
            }
        });
    }

    /// A reply whose Response names `responder` in its responder extension and whose sample
    /// names `source` as its source: two nodes once a router forwards the reply, or once the
    /// queryable states a source info of its own.
    #[cfg(feature = "unstable-api")]
    struct Answered {
        kind: ReplyKind,
        responder: Option<(&'static [u8], u32)>,
        source: Option<wz_session_core::sample::SourceInfo>,
    }

    #[cfg(feature = "unstable-api")]
    impl Answered {
        fn record(&self) -> ReplyRef<'_> {
            ReplyRef {
                responder: self.responder,
                source_info: self.source.as_ref(),
                ..ReplyRef::new(1, "demo/answered", self.kind, b"v")
            }
        }
    }

    /// What `z_reply_replier_id` answers for a reply `marshal` holds: whether it named one, and
    /// the id it left, which starts as a pattern no reply names.
    #[cfg(feature = "unstable-api")]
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

    /// The replier of a reply as its marshal is built for the callback.
    #[cfg(feature = "unstable-api")]
    fn replier_of_record(view: &Answered) -> (bool, [u8; 16], u32) {
        lent_reply(&view.record(), replier_answer)
    }

    #[cfg(feature = "unstable-api")]
    fn padded(zid: &[u8]) -> [u8; 16] {
        let mut id = [0u8; 16];
        for (to, from) in id.iter_mut().zip(zid) {
            *to = *from;
        }
        id
    }

    /// The replier is the node and entity the Response's responder extension names, not the
    /// source of the reply's sample, for an Ok reply and an Err alike, and a reply kept past its
    /// callback names the same one. Turned red by a door that answers the sample's source info
    /// (`z_reply_replier_id`), by a marshal that does not read the view's responder
    /// (`ReplyMarshal::lent`), or by a kept copy that does not carry it (`KeptReply::write_at`).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_replier_is_the_responder_the_response_names_not_the_sample_source() {
        let routed = Answered {
            kind: ReplyKind::Put,
            responder: Some((&[0x11, 0x22][..], 7)),
            source: Some(wz_session_core::sample::SourceInfo::new(
                &[0x99, 0x88],
                3,
                1,
            )),
        };
        assert_eq!(
            replier_of_record(&routed),
            (true, padded(&[0x11, 0x22]), 7),
            "the responder, zero-padded, not the source"
        );
        let err = Answered {
            kind: ReplyKind::Err,
            ..routed
        };
        assert_eq!(
            replier_of_record(&err),
            (true, padded(&[0x11, 0x22]), 7),
            "an Err reply names its replier too"
        );

        let full = Answered {
            kind: ReplyKind::Put,
            responder: Some((&[0x33; 16][..], u32::MAX)),
            source: None,
        };
        let kept = lent_reply(&full.record(), |marshal| {
            kept_reply(marshal, replier_answer)
        });
        assert_eq!(
            kept,
            (true, [0x33; 16], u32::MAX),
            "a kept reply names the replier its Response named"
        );
    }

    /// A Response that names no responder has no replier, whatever source its sample names, and
    /// the id is left as it was; one whose responder is the all-zero id with entity 0 has none
    /// either, as pico judges it, while one with a zero zid and an entity names that entity.
    /// Turned red by a door that answers the sample's source info for a reply with no
    /// responder, or one that answers `true` for an id that names nothing.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_reply_with_no_responder_names_no_replier() {
        let anonymous = Answered {
            kind: ReplyKind::Put,
            responder: None,
            source: Some(wz_session_core::sample::SourceInfo::new(&[0x99], 3, 1)),
        };
        assert_eq!(
            replier_of_record(&anonymous),
            (false, [0xa5; 16], 0xa5a5),
            "no replier, and the id left as it was"
        );
        let zero = Answered {
            kind: ReplyKind::Put,
            responder: Some((&[0x00][..], 0)),
            source: None,
        };
        assert_eq!(replier_of_record(&zero), (false, [0xa5; 16], 0xa5a5));
        let entity_only = Answered {
            kind: ReplyKind::Del,
            responder: Some((&[0x00][..], 5)),
            source: None,
        };
        assert_eq!(replier_of_record(&entity_only), (true, [0u8; 16], 5));
        // SAFETY: a null reply is refused before anything is read.
        let named = unsafe { z_reply_replier_id(core::ptr::null(), core::ptr::null_mut()) };
        assert!(!named);
    }

    /// A reply lent to a callback reads its row where the row lies, and a reply kept of it reads
    /// its own copy: a Put's payload through `z_reply_ok`, an error's payload and encoding through
    /// `z_reply_err`, each kind refused the other's accessor, a Del's payload empty. An error's
    /// payload is the one view its sample lends, as its encoding is the sample's, as zenoh-pico's
    /// reply holds its sample or its error in one place (`_z_reply_data_t`). Turned red by an
    /// error payload held apart from the sample, or a kept reply that reads the lent bytes.
    #[test]
    fn a_reply_lent_reads_its_row_and_a_kept_one_its_copy() {
        let bytes = |at: *const crate::abi::z_loaned_bytes_t| {
            // SAFETY: the loaned bytes of a marshal alive while they are read.
            unsafe { crate::bytes::bytes_ref(at).expect("bytes").as_slice() }
        };
        let schema = |at: *const crate::encoding::z_loaned_encoding_t| {
            // SAFETY: the loaned encoding of a marshal alive while it is read.
            unsafe {
                let state = &*(*at).handle.cast::<crate::encoding::EncodingState>();
                state.view().schema.map(<[u8]>::to_vec)
            }
        };
        let err = ReplyRef {
            encoding: Some((0x0B, Some(wz_session_core::byte_run::ReplyRun::of(b"text")))),
            ..ReplyRef::new(1, "demo/err", ReplyKind::Err, b"broken")
        };
        let lent_at = err.payload.flat().expect("one slice").as_ptr();
        lent_reply(&err, |marshal| {
            let at = core::ptr::from_ref(marshal).cast::<z_loaned_reply_t>();
            // SAFETY: a reply lent as a callback is lent it, alive while it is read.
            unsafe {
                assert!(!z_reply_is_ok(at));
                assert!(z_reply_ok(at).is_null(), "an error lends no sample");
                let error = z_reply_err(at);
                assert!(!error.is_null());
                let payload = z_reply_err_payload(error);
                assert_eq!(
                    payload,
                    crate::pubsub::z_sample_payload(marshal.sample.as_loaned()),
                    "the one view its sample lends"
                );
                assert_eq!(bytes(payload), b"broken");
                assert_eq!(bytes(payload).as_ptr(), lent_at, "read where the row lies");
                assert_eq!(schema(z_reply_err_encoding(error)), Some(b"text".to_vec()));
            }
            kept_reply(marshal, |kept| {
                let at = core::ptr::from_ref(kept).cast::<z_loaned_reply_t>();
                // SAFETY: a kept reply, alive while it is read.
                unsafe {
                    assert!(!z_reply_is_ok(at));
                    let error = z_reply_err(at);
                    let payload = z_reply_err_payload(error);
                    assert_eq!(bytes(payload), b"broken", "the kept error's own copy");
                    assert_ne!(bytes(payload).as_ptr(), lent_at);
                    assert_eq!(schema(z_reply_err_encoding(error)), Some(b"text".to_vec()));
                }
            });
        });

        let put = stamped(Some(42));
        let lent_at = put.payload.flat().expect("one slice").as_ptr();
        lent_reply(&put, |marshal| {
            let at = core::ptr::from_ref(marshal).cast::<z_loaned_reply_t>();
            // SAFETY: as above.
            unsafe {
                assert!(z_reply_is_ok(at));
                assert!(z_reply_err(at).is_null(), "a value lends no error");
                let payload = crate::pubsub::z_sample_payload(z_reply_ok(at));
                assert_eq!(bytes(payload), b"v");
                assert_eq!(bytes(payload).as_ptr(), lent_at);
            }
            kept_reply(marshal, |kept| {
                let at = core::ptr::from_ref(kept).cast::<z_loaned_reply_t>();
                // SAFETY: as above.
                unsafe {
                    let payload = crate::pubsub::z_sample_payload(z_reply_ok(at));
                    assert_eq!(bytes(payload), b"v");
                    assert_ne!(bytes(payload).as_ptr(), lent_at);
                }
            });
        });

        let del = ReplyRef::new(1, "demo/del", ReplyKind::Del, b"ignored");
        lent_reply(&del, |marshal| {
            let at = core::ptr::from_ref(marshal).cast::<z_loaned_reply_t>();
            // SAFETY: as above.
            unsafe {
                assert!(z_reply_is_ok(at));
                let sample = z_reply_ok(at);
                let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample));
                assert_eq!(payload.map_or(0, |bytes| bytes.as_slice().len()), 0);
                assert_eq!(
                    crate::pubsub::z_sample_kind(sample),
                    crate::pubsub::Z_SAMPLE_KIND_DELETE
                );
            }
        });
    }

    /// The time word the reply's sample answers `z_sample_timestamp` with.
    fn sample_time(view: &ReplyRef<'_>) -> Option<u64> {
        lent_reply(view, |marshal| {
            // SAFETY: the sample is the marshal's, alive for the call.
            let stamp = unsafe { crate::pubsub::z_sample_timestamp(marshal.sample.as_loaned()) };
            // SAFETY: a non-null answer points at the marshal's timestamp, alive here.
            (!stamp.is_null()).then(|| unsafe { (*stamp).time })
        })
    }

    /// A reply's timestamp reaches its sample from the parts its view states, and a reply with
    /// none has none.
    #[test]
    fn a_reply_timestamp_is_read_from_its_parts() {
        assert_eq!(sample_time(&stamped(Some(42))), Some(42), "from the parts");
        assert_eq!(sample_time(&stamped(None)), None, "none stated");
    }

    /// A pico get asks its deadline told silently, as zenoh-pico's get ends at its deadline with
    /// its dropper alone, whatever else its options state. Turned red by `GetMoved::ask` leaving
    /// the default, upstream zenoh's timeout reply.
    #[test]
    fn a_pico_get_asks_its_deadline_told_silently() {
        use wz_session_core::reply_sink::DeadlineTold;
        assert_eq!(
            asked(&[], GetShape::defaults(), |query| query.deadline_told),
            DeadlineTold::Silent
        );
        let any = GetShape {
            accept_replies: crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY,
            ..GetShape::defaults()
        };
        assert_eq!(
            asked(b"_time=[..]", any, |query| query.deadline_told),
            DeadlineTold::Silent,
            "with parameters and the flag appended"
        );
    }

    /// pico rewrites `timeout_ms == 0` to `Z_GET_TIMEOUT_DEFAULT` before
    /// issuing (`api.c:1762-1764`); [`get_timeout_ms`] mirrors that so C's 0
    /// becomes the 10s default. R311y326 — the rewrite is now belt-and-suspenders
    /// on a `query-timeout` build (this crate composes it): wz's
    /// `QueryOptions::effective_timeout_ms` ALSO resolves a 0 to the default, so
    /// C's 0 would reach 10s either way. The rewrite is kept for the `u64 -> u32`
    /// saturation and to stay correct on a hypothetical `query-timeout`-off
    /// build, where wz's 0 still means never-expire. The test name predates
    /// y326; what it pins is `get_timeout_ms(0) == 10_000`, which is unchanged.
    #[test]
    fn timeout_zero_means_picos_default_not_wzs_never_expires() {
        assert_eq!(
            get_timeout_ms(0),
            10_000,
            "0 is pico's DEFAULT sentinel, not 'no timeout'"
        );
        assert_eq!(get_timeout_ms(1), 1, "a real timeout passes through");
        assert_eq!(get_timeout_ms(100), 100);
        // pico's field is u64, wz's is u32: saturate rather than wrap. Wrapping
        // would turn a huge timeout into a tiny one and expire the get almost
        // at once — the one failure mode worth guarding.
        assert_eq!(get_timeout_ms(u64::MAX), u32::MAX);
        assert_eq!(get_timeout_ms(u32::MAX as u64 + 1), u32::MAX);
    }

    /// The request-side QoS trio reaches the query from pico's option struct. The twin of `wz-capi-c`'s
    /// `a_get_options_qos_trio_reaches_the_query_options_and_the_wire`, and the
    /// continuation into the wire is `wz-runtime-tokio`'s
    /// `query_options_qos_reaches_the_request_wire`.
    ///
    /// The reason BOTH ABIs need their own copy rather than sharing one: pico's
    /// `z_congestion_control_t` is INVERTED against zenoh-c's — BLOCK is **1**
    /// here and **0** there. R311y545 shipped pico's values into the zenoh-c
    /// crate for exactly this reason and the defect survived because no reader
    /// existed. Now that both are read, each mapping is pinned against its own
    /// upstream's constant, and the arm below deliberately picks the value that
    /// means the OPPOSITE thing in the sibling ABI.
    #[test]
    fn the_get_options_qos_trio_reaches_the_query() {
        use wz_session_core::qos::{CongestionControl, Priority};

        // 0 is DROP in pico and BLOCK in zenoh-c. A mapping cribbed from the
        // sibling inverts the `nodrop` bit, and this assertion is what sees it.
        let qos = PicoQueryQos {
            congestion_control: crate::qos::Z_CONGESTION_CONTROL_DROP,
            priority: 1, // Z_PRIORITY_REAL_TIME, distinct from the default (5).
            is_express: true,
            destination: Locality::Remote,
        };
        let shape = GetShape {
            qos,
            ..GetShape::defaults()
        };
        let packed = asked(&[], shape, |query| query.parts.qos);
        assert_eq!(packed.priority(), Priority::RealTime, "priority");
        assert_eq!(packed.congestion(), CongestionControl::Drop, "congestion");
        assert!(packed.is_express(), "express");

        // The options-default triple must populate the slot too: pico's
        // request-side default is BLOCK, which is NOT the wire DEFAULT byte, so
        // a default `z_get` legitimately carries a QoS ext. Leaving it unset
        // would downgrade every default query to Drop.
        let packed = asked(&[], GetShape::defaults(), |query| query.parts.qos);
        assert_eq!(packed.congestion(), CongestionControl::Block);
        assert_eq!(packed.priority(), Priority::Data);
        assert!(!packed.is_express());
    }

    /// A get's parameters, value, encoding and attachment are read where the caller holds them:
    /// the query lends each, and none of them is copied; parameters that need no `_anyke` are
    /// the caller's own bytes too.
    #[test]
    fn a_gets_query_lends_what_the_caller_holds() {
        let schema = *b"utf8";
        let encoding = wz_session_core::sample::EncodingRef {
            packed_id: (4 << 1) | 1,
            schema: Some(&schema),
        };
        let params_in = b"a=1".as_slice();
        let held = GetMoved {
            payload: crate::bytes::ByteBuf::copy_of(b"value")
                .and_then(crate::bytes::Flat::of)
                .map(Some),
            attachment: crate::bytes::ByteBuf::copy_of(b"attached")
                .and_then(crate::bytes::Flat::of)
                .map(Some),
            encoding: Some(crate::encoding::hold(encoding).expect("room for the encoding")),
            ..GetMoved::none()
        };
        let parts = held.ask(params_in, GetShape::defaults(), None).parts;
        let (carried, payload) = parts.value.expect("a get states its value");
        let bytes_of = |slot: &Result<Option<crate::bytes::Flat>, crate::bytes::NoRoom>| match slot
        {
            Ok(Some(bytes)) => bytes.as_ptr(),
            _ => core::ptr::null(),
        };
        assert_eq!(payload, b"value");
        assert_eq!(
            payload.as_ptr(),
            bytes_of(&held.payload),
            "the value is lent"
        );
        assert_eq!(parts.attachment, b"attached");
        assert_eq!(
            parts.attachment.as_ptr(),
            bytes_of(&held.attachment),
            "the attachment is lent"
        );
        assert_eq!(
            parts.parameters.as_ptr(),
            params_in.as_ptr(),
            "the parameters are lent"
        );
        assert_eq!(carried, encoding);
        // A get that accepts any key lends the same bytes: the flag is written after them where the
        // get is written, and only a reader that asks for them in one piece copies them.
        let any = GetShape {
            accept_replies: crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY,
            ..GetShape::defaults()
        };
        asked(params_in, any, |query| {
            assert_eq!(query.parts.parameters.as_ptr(), params_in.as_ptr());
        });
        assert_eq!(
            sent(params_in, crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY),
            b"a=1;_anyke"
        );
    }

    /// The query a get hands the core is its shape as the door read it, each field of it, and a
    /// get that states none hands zenoh-pico's defaults; what its options moved in is there too.
    /// Turned red by a field of the shape `GetMoved::ask` leaves at the query's default, or by
    /// one it reads from another.
    #[test]
    fn a_get_hands_the_core_its_shape_as_read() {
        use wz_session_core::qos::{CongestionControl, Priority};

        let plain = asked(b"", GetShape::defaults(), |query| {
            assert!(query.target_peer.is_none() && !query.links.is_restricted());
            (
                query.allowed_destination,
                query.parts.target,
                query.parts.consolidation,
                query.parts.timeout_ms,
                query.parts.anyke,
                query.parts.source_info.is_none(),
                query.parts.carried().map(|carried| carried.value.is_none()),
                query.parts.attachment.is_empty(),
            )
        });
        assert_eq!(
            plain,
            (
                GetShape::defaults().qos.destination,
                None,
                Some(ConsolidationMode::Latest),
                10_000,
                false,
                true,
                Ok(true),
                true,
            )
        );
        let shape = GetShape {
            target: Z_QUERY_TARGET_ALL_COMPLETE,
            consolidation: Z_CONSOLIDATION_MODE_MONOTONIC,
            timeout_ms: 1_234,
            accept_replies: crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY,
            qos: PicoQueryQos {
                congestion_control: crate::qos::Z_CONGESTION_CONTROL_DROP,
                priority: 1,
                is_express: true,
                destination: Locality::SessionLocal,
            },
        };
        let held = GetMoved {
            source_info: Some(wz_session_core::sample::SourceInfo::new(&[7; 4], 9, 11)),
            ..GetMoved::none()
        };
        let query = held.ask(b"a=1", shape, None);
        assert_eq!(query.allowed_destination, Locality::SessionLocal);
        assert_eq!(query.parts.target, Some(QueryTarget::AllComplete));
        assert_eq!(
            query.parts.consolidation,
            Some(ConsolidationMode::Monotonic)
        );
        assert_eq!(query.parts.timeout_ms, 1_234);
        assert_eq!(query.parts.parameters, b"a=1");
        assert!(query.parts.anyke);
        assert_eq!(query.parts.source_info, held.source_info.as_ref());
        assert_eq!(
            query.parts.qos,
            QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true)
        );
    }

    /// A get with no encoding of its own sends its value with the fallback, a querier's, and one
    /// with its own sends its own. Turned red by `GetMoved::ask` preferring the fallback or
    /// reading none.
    #[test]
    fn a_gets_own_encoding_wins_over_its_queriers() {
        fn encoding(schema: &[u8]) -> wz_session_core::sample::EncodingRef<'_> {
            wz_session_core::sample::EncodingRef {
                packed_id: (4 << 1) | 1,
                schema: Some(schema),
            }
        }
        let (own, querier): (&[u8], &[u8]) = (b"own", b"querier");
        let fallback = crate::encoding::hold(encoding(querier)).expect("room for the encoding");
        let sent = |held: &GetMoved| {
            held.ask(&[], GetShape::defaults(), Some(&fallback))
                .parts
                .value
                .map(|(carried, _)| carried.schema.map(<[u8]>::to_vec))
        };
        assert_eq!(
            sent(&GetMoved::none()),
            Some(Some(querier.to_vec())),
            "none of its own: the querier's"
        );
        let held = GetMoved {
            encoding: Some(crate::encoding::hold(encoding(own)).expect("room for the encoding")),
            ..GetMoved::none()
        };
        assert_eq!(sent(&held), Some(Some(own.to_vec())), "its own");
    }

    /// The parameters a get with `parameters` and `accept_replies` sends, in one piece.
    fn sent(parameters: &[u8], accept_replies: z_reply_keyexpr_t) -> Vec<u8> {
        let shape = GetShape {
            accept_replies,
            ..GetShape::defaults()
        };
        asked(parameters, shape, |query| {
            query.parts.metadata().parameters.unwrap_or_default()
        })
    }

    /// `accept_replies = ANY` is transmitted by APPENDING `_anyke` to the
    /// selector, which is precisely what R3a's responder-side parse recovers.
    /// This is the querier half of that round-trip.
    #[test]
    fn accept_replies_any_appends_picos_implicit_anyke() {
        let any = crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY;
        let matching = crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY;

        // Empty selector → the bare key (pico's no-params encoder arm).
        assert_eq!(sent(b"", any), b"_anyke".to_vec());
        // Non-empty → `;`-separated (pico's has_params arm).
        assert_eq!(sent(b"a=1", any), b"a=1;_anyke".to_vec());
        // MATCHING_QUERY (the DEFAULT) appends nothing.
        assert_eq!(sent(b"a=1", matching), b"a=1".to_vec());
        assert_eq!(sent(b"", matching), b"".to_vec());
        // pico's own guard: don't append when the caller already wrote it.
        assert_eq!(sent(b"_anyke", any), b"_anyke".to_vec());
        assert_eq!(sent(b"a=1;_anyke", any), b"a=1;_anyke".to_vec());
        // ...but a DECOY is not the flag, so the append still happens (the
        // boundary rules R3a ported are what make this the right answer).
        assert_eq!(sent(b"no_anyke", any), b"no_anyke;_anyke".to_vec());
    }

    /// The querier-side round-trip that pins R3a against R3b: what
    /// a get sends is what `parameters_has_anyke` reads back.
    #[test]
    fn transmitted_anyke_is_recovered_by_the_responder_parse() {
        for selector in [&b""[..], b"a=1", b"a=1;b=2", b"no_anyke", b"_anykey=1"] {
            let any = sent(selector, crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY);
            assert!(
                parameters_has_anyke(&any),
                "an ANY get's selector {any:?} must parse as _anyke on the responder"
            );
            let matching = sent(
                selector,
                crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY,
            );
            assert!(
                !parameters_has_anyke(&matching),
                "a MATCHING_QUERY get's selector {matching:?} must NOT parse as _anyke"
            );
        }
    }

    /// The get's row reads which reply keys the get accepts as zenoh-pico reads them, in the
    /// dialect the pico ABI opens its sessions in: the option's `_anyke` or a bare one the caller
    /// wrote is any key, and a plain get, a decoy and an `_anyke` with a value are the matching
    /// ones, so the door judges no reply again. Turned red by `GetMoved::ask` not ORing a written flag
    /// into the query, by the query losing the appended flag, and by the row reading zenoh's
    /// dialect, which takes `_anyke=1` as any key.
    #[test]
    fn the_gets_row_reads_its_acceptance_as_zenoh_pico_does() {
        let any = crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY;
        let matching = crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY;
        // What a get asks: zenoh-pico's acceptance and the row's.
        let read = |parameters: &[u8], accept_replies| {
            let written = parameters_has_anyke(parameters);
            let anyke = appends_anyke(written, accept_replies);
            let shape = GetShape {
                accept_replies,
                ..GetShape::defaults()
            };
            let row = asked(parameters, shape, |query| {
                query
                    .parts
                    .accepts_in(wz_session_core::reply_acceptance::ReplyKeyDialect::Pico)
            });
            (anyke || written, row)
        };
        use wz_session_core::reply_acceptance::ReplyKeyExpr;
        let (any_key, matching_keys) = (ReplyKeyExpr::Any, ReplyKeyExpr::MatchingQuery);
        assert_eq!(read(b"", matching), (false, matching_keys), "a plain get");
        assert_eq!(
            read(b"a=1", any),
            (true, any_key),
            "the option's flag, appended"
        );
        assert_eq!(
            read(b"_anyke", matching),
            (true, any_key),
            "a bare flag by hand"
        );
        assert_eq!(
            read(b"a=1;_anyke", any),
            (true, any_key),
            "both, the flag once"
        );
        assert_eq!(
            read(b"no_anyke", matching),
            (false, matching_keys),
            "a decoy"
        );
        assert_eq!(
            read(b"_anyke=1", matching),
            (false, matching_keys),
            "a flag with a value: the matching keys, to zenoh-pico and to the row alike"
        );
    }

    /// pico resolves AUTO on the client: `_time=` in the selector → NONE, else
    /// LATEST (`src/net/primitives.c:567-573`). The search is an unanchored
    /// `_z_strstr`, so — unlike `_anyke` — a decoy DOES match, and reproducing
    /// that is fidelity, not a bug.
    #[test]
    fn auto_consolidation_resolves_on_the_time_selector_like_pico() {
        assert!(parameters_has_time_selector(b"_time=[now(-1h)..now()]"));
        assert!(parameters_has_time_selector(b"a=1;_time=[..]"));
        assert!(!parameters_has_time_selector(b""));
        assert!(!parameters_has_time_selector(b"a=1"));
        // `_z_strstr` is unanchored: pico matches these too, so we must.
        assert!(parameters_has_time_selector(b"xx_time=1"));
        // ...but a `_time` without the `=` is not the key.
        assert!(!parameters_has_time_selector(b"_time"));
    }

    /// What `read` reads of the query of a get that asks with `parameters`, shaped `shape`, and
    /// carries nothing the options moved in.
    fn asked<R>(parameters: &[u8], shape: GetShape, read: impl FnOnce(QueryAsk<'_>) -> R) -> R {
        read(GetMoved::none().ask(parameters, shape, None))
    }

    /// The consolidation an AUTO `z_get` is given, for `parameters`.
    fn auto_get_consolidation(parameters: &str) -> Option<ConsolidationMode> {
        asked(parameters.as_bytes(), GetShape::defaults(), |query| {
            query.parts.consolidation
        })
    }

    /// The C ABI and the Rust API resolve AUTO by ONE rule: on every selector
    /// both upstreams read alike, a default `z_get` is given the mode the Rust
    /// API's `resolve_auto` gives. They part only where the two READINGS of a
    /// time range part, and those inputs are pinned to pico's answer, so a
    /// change to the rule moves both paths and a change to either reading is
    /// seen here.
    #[test]
    fn auto_resolves_by_the_rust_apis_rule_and_differs_only_by_picos_reading() {
        for parameters in [
            "",
            "a=1",
            "_max=5;_anyke",
            "_time=[now(-1h)..now()]",
            "a=1;_time=[..]",
            "_timeout=5",
        ] {
            assert_eq!(
                auto_get_consolidation(parameters),
                Some(ConsolidationMode::resolve_auto(None, parameters)),
                "{parameters:?}: the C ABI and the Rust API must agree"
            );
        }
        // pico's unanchored `_z_strstr` matches inside another key, and does not
        // match a key with no `=`; zenoh's key match does the opposite.
        assert_eq!(
            auto_get_consolidation("xx_time=1"),
            Some(ConsolidationMode::None)
        );
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "xx_time=1"),
            ConsolidationMode::Latest
        );
        assert_eq!(
            auto_get_consolidation("_time"),
            Some(ConsolidationMode::Latest)
        );
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "_time"),
            ConsolidationMode::None
        );
    }

    /// A named mode is kept, even under a time range, and a value outside
    /// pico's enum is read as AUTO, by pico's reading of the time range.
    #[test]
    fn a_named_consolidation_is_kept_and_a_raw_one_is_auto() {
        let named = |mode, parameters: &str| {
            let shape = GetShape {
                consolidation: mode,
                ..GetShape::defaults()
            };
            asked(parameters.as_bytes(), shape, |query| {
                query.parts.consolidation
            })
        };
        assert_eq!(
            named(Z_CONSOLIDATION_MODE_MONOTONIC, "_time=[..]"),
            Some(ConsolidationMode::Monotonic)
        );
        assert_eq!(
            named(Z_CONSOLIDATION_MODE_LATEST, "_time=[..]"),
            Some(ConsolidationMode::Latest)
        );
        assert_eq!(
            named(Z_CONSOLIDATION_MODE_NONE, ""),
            Some(ConsolidationMode::None)
        );
        assert_eq!(named(7, ""), Some(ConsolidationMode::Latest));
        assert_eq!(named(7, "xx_time=1"), Some(ConsolidationMode::None));
    }

    /// A get lies in no place: the session lays out none, and the engine is handed its one
    /// callback, made of its C closure, whose drop is the get's end; a get with no leg and a
    /// refused get are over within the call, their callback dropped by the engine. A get with a
    /// token is handed so too, its token handed to the engine to register the get's fan on in its
    /// own record, the door registering nothing; the engine's refusal of a token cancelling
    /// already answers `Z_ERR_CANCELLED`. Turned red by a session that lays out a get's place, by
    /// a token the engine is not handed or the door registers itself, or by a callback dropped
    /// twice or never.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_get_of_no_told_end_takes_no_place_and_hands_its_token_to_the_engine() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use core::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let callback = || {
            reply_callback(
                CReplyClosure::uncounted(core::ptr::null_mut(), None, Some(counted_drop)),
                None,
            )
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        assert!(
            Slot::<u64>::take_entity(&engine, Kind::Get).is_none(),
            "the session lays out no place of a get"
        );

        let mut held = None;
        let code = fan_get(
            &engine,
            Kind::Get,
            callback(),
            "demo/get",
            None,
            &mut |asked, token, callback| {
                assert_eq!(
                    asked, "demo/get",
                    "the get asks under the key it was handed"
                );
                assert!(token.is_none(), "a get with no token hands none");
                held = Some(callback);
                Ok(2)
            },
        );
        assert_eq!(code, Z_OK);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            0,
            "the callback the engine holds holds the get"
        );
        drop(held.take());
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the callback's drop is the get's end"
        );

        let code = fan_get(
            &engine,
            Kind::Get,
            callback(),
            "demo/get",
            None,
            &mut |_, _, _| Ok(0),
        );
        assert_eq!(code, Z_OK, "a get that reached nobody is over");
        assert_eq!(DROPS.load(Ordering::SeqCst), 2);

        let code = fan_get(
            &engine,
            Kind::Get,
            callback(),
            "demo/get",
            None,
            &mut |_, _, _| Err(Refusal::TableFull),
        );
        assert_ne!(code, Z_OK, "a refused get is told so");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            3,
            "a refused get is over once"
        );

        let token = CancellationToken::new().expect("a token place is free");
        let code = fan_get(
            &engine,
            Kind::Get,
            callback(),
            "demo/get",
            None,
            &mut |_, _, _| Ok(0),
        );
        assert_eq!(code, Z_OK, "a get that reached nobody is over");
        assert_eq!(DROPS.load(Ordering::SeqCst), 4);
        // A get with a token lies in no place either: its token is handed to the engine, which
        // registers the get's fan in its own record of the get.
        let mut kept = None;
        let code = fan_get(
            &engine,
            Kind::Get,
            callback(),
            "demo/get",
            Some(TokenRef::shared(token.clone())),
            &mut |_, token, callback| {
                assert!(token.is_some(), "the get's token is handed to the engine");
                kept = Some(callback);
                Ok(1)
            },
        );
        assert_eq!(code, Z_OK, "a get with a token is asked");
        assert_eq!(
            token.active(),
            0,
            "the door registered nothing on the token"
        );
        drop(kept);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            5,
            "the callback's drop is the get's end"
        );

        // The engine's refusal of a token cancelling already answers pico's code for it, the get
        // reported over.
        token.cancel();
        let code = fan_get(
            &engine,
            Kind::Get,
            callback(),
            "demo/get",
            Some(TokenRef::shared(token.clone())),
            &mut |_, _, _| Err(Refusal::Cancelled),
        );
        assert_eq!(code, crate::result::Z_ERR_CANCELLED);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            6,
            "the cancelled get is reported over"
        );

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Each get door's default is written by its own row through the one writer, as pico's
    /// defaults by name: a struct that held `0xAA` in every byte holds what a zeroed struct given
    /// pico's defaults field by field holds, a get's shape where its struct states one. Turned red
    /// by a default door that writes its struct itself or by another door's row, a row whose size
    /// leaves a byte unwritten, or a shape default laid at another field's offset.
    #[test]
    fn each_get_default_is_written_by_its_row() {
        use crate::option_defaults::defaulted;
        use crate::option_fields::zeroed_with;
        use crate::qos::{Z_CONGESTION_CONTROL_BLOCK, Z_PRIORITY_DEFAULT};
        use crate::querier::{
            z_querier_get_options_default, z_querier_get_options_t, z_querier_options_default,
            z_querier_options_t, QUERIER_DEFAULTS, QUERIER_GET_DEFAULTS,
        };
        use crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY;
        // SAFETY: each door fills a struct of its own type; each expected value is a zeroed
        // struct given pico's defaults by name.
        unsafe {
            let get = defaulted(&GET_DEFAULTS, |at| z_get_options_default(at.cast()));
            let want = zeroed_with(|want: &mut z_get_options_t| {
                want.consolidation = z_query_consolidation_t {
                    mode: Z_CONSOLIDATION_MODE_AUTO,
                };
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
                want.target = Z_QUERY_TARGET_BEST_MATCHING;
                want.accept_replies = Z_REPLY_KEYEXPR_MATCHING_QUERY;
                #[cfg(feature = "locality-options-query")]
                {
                    want.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(get, want, "pico's get defaults");

            let querier = defaulted(&QUERIER_DEFAULTS, |at| z_querier_options_default(at.cast()));
            let want = zeroed_with(|want: &mut z_querier_options_t| {
                want.consolidation = z_query_consolidation_t {
                    mode: Z_CONSOLIDATION_MODE_AUTO,
                };
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
                want.target = Z_QUERY_TARGET_BEST_MATCHING;
                want.accept_replies = Z_REPLY_KEYEXPR_MATCHING_QUERY;
                #[cfg(feature = "locality-options-query")]
                {
                    want.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(querier, want, "pico's querier defaults");

            let querier_get = defaulted(&QUERIER_GET_DEFAULTS, |at| {
                z_querier_get_options_default(at.cast());
            });
            let want = zeroed_with(|_: &mut z_querier_get_options_t| {});
            assert_eq!(querier_get, want, "every querier get option null");

            #[cfg(feature = "liveliness-get")]
            {
                use crate::liveliness::{
                    z_liveliness_get_options_default, z_liveliness_get_options_t,
                    LIVELINESS_GET_DEFAULTS,
                };
                let liveliness = defaulted(&LIVELINESS_GET_DEFAULTS, |at| {
                    assert_eq!(z_liveliness_get_options_default(at.cast()), Z_OK);
                });
                let want = zeroed_with(|_: &mut z_liveliness_get_options_t| {});
                assert_eq!(liveliness, want, "a zero timeout and no token");
            }
        }
    }

    /// A get and a querier asked with pico's default options, and a get given none, ask at the pico
    /// preset's request default, which blocks. The CONTROL is pico's DROP, read as `Drop`. Turned
    /// red by a default door that writes DROP, or by one that no longer reads the preset's value.
    #[test]
    fn a_default_get_and_querier_ask_at_the_presets_request_qos() {
        use crate::qos::{congestion_from_pico, Z_CONGESTION_CONTROL_DROP};
        use crate::querier::{z_querier_options_default, z_querier_options_t};
        use wz_session_core::qos::CongestionControl;

        let contract = CongestionControl::DEFAULT_REQUEST;
        assert_eq!(
            congestion_from_pico(Z_CONGESTION_CONTROL_DROP),
            CongestionControl::Drop,
            "CONTROL: DROP reads as Drop"
        );
        // SAFETY: each struct is zeroed, live and writable, and filled by its own door.
        let (get, querier) = unsafe {
            let mut get: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut get);
            let mut querier: z_querier_options_t = core::mem::zeroed();
            z_querier_options_default(&mut querier);
            (get, querier)
        };
        assert_eq!(
            congestion_from_pico(get.congestion_control),
            contract,
            "z_get"
        );
        assert_eq!(
            congestion_from_pico(querier.congestion_control),
            contract,
            "z_querier"
        );
        assert_eq!(
            congestion_from_pico(PicoQueryQos::defaults().congestion_control),
            contract,
            "a get given no options"
        );
    }

    /// A NULL options pointer shapes a get as the options `z_get_options_default` writes do, read
    /// through the one reader a caller's options go through.
    #[test]
    fn a_null_gets_shape_is_the_default_options_shape() {
        let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct; NULL is read as the defaults.
        let (defaulted, null) = unsafe {
            z_get_options_default(&mut options);
            (
                GetShape::of(core::ptr::from_ref(&options).cast(), &GET_SHAPE),
                GetShape::of(core::ptr::null(), &GET_SHAPE),
            )
        };
        assert_eq!(defaulted, GetShape::defaults());
        assert_eq!(null, GetShape::defaults());
    }

    /// Every field a caller sets reaches the get's shape from its own field.
    #[test]
    fn a_gets_shape_reads_each_field_the_caller_set() {
        let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct.
        unsafe { z_get_options_default(&mut options) };
        options.target = Z_QUERY_TARGET_ALL;
        options.consolidation = z_query_consolidation_t {
            mode: Z_CONSOLIDATION_MODE_NONE,
        };
        options.timeout_ms = 1234;
        options.accept_replies = crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY;
        options.congestion_control = crate::qos::Z_CONGESTION_CONTROL_DROP;
        options.priority = 2;
        options.is_express = true;
        // SAFETY: `options` is a live struct.
        let shape = unsafe { GetShape::of(core::ptr::from_ref(&options).cast(), &GET_SHAPE) };
        assert_eq!(shape.target, Z_QUERY_TARGET_ALL);
        assert_eq!(shape.consolidation, Z_CONSOLIDATION_MODE_NONE);
        assert_eq!(shape.timeout_ms, 1234);
        assert_eq!(
            shape.accept_replies,
            crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY
        );
        assert_eq!(
            shape.qos.congestion_control,
            crate::qos::Z_CONGESTION_CONTROL_DROP
        );
        assert_eq!(shape.qos.priority, 2);
        assert!(shape.qos.is_express);
        assert_ne!(shape, GetShape::defaults());
    }

    /// A get's closure is adopted only from a non-null callback, and a get whose payload or
    /// attachment had no room to be copied is refused with that code AFTER its closure is
    /// adopted, so the closure's drop runs and the caller's closure is left null.
    #[test]
    fn a_get_adopts_its_closure_before_a_refusal_for_room() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let closure = || {
            let mut owned = z_owned_closure_reply_t::null_value();
            // SAFETY: `owned` is a live, writable closure struct.
            let code = unsafe {
                z_closure_reply(&mut owned, None, Some(counted_drop), core::ptr::null_mut())
            };
            assert_eq!(code, Z_OK);
            owned
        };

        // SAFETY: a null callback is refused before anything is adopted.
        let refused = unsafe { GetMoved::none().adopt(core::ptr::null_mut()) };
        assert!(matches!(refused, Err(Z_ERR_NULL)));
        assert_eq!(DROPS.load(Ordering::SeqCst), 0);

        for (payload, attachment) in [
            (Err(crate::bytes::NoRoom), Ok(None)),
            (Ok(None), Err(crate::bytes::NoRoom)),
        ] {
            let before = DROPS.load(Ordering::SeqCst);
            let mut owned = closure();
            let moved = GetMoved {
                payload,
                attachment,
                ..GetMoved::none()
            };
            // SAFETY: `owned` is a valid closure moved into the call.
            let refused = unsafe { moved.adopt(z_closure_reply_move(&mut owned)) };
            assert!(matches!(refused, Err(code) if code == crate::bytes::NoRoom.code()));
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                before + 1,
                "the refused get's closure is reported over"
            );
            assert!(owned.drop.is_none(), "the caller's closure was taken");
        }

        let before = DROPS.load(Ordering::SeqCst);
        let mut owned = closure();
        let held = GetMoved::none();
        // SAFETY: `owned` is a valid closure moved into the call.
        let adopted = unsafe { held.adopt(z_closure_reply_move(&mut owned)) };
        let cclosure = adopted.unwrap_or_else(|_| panic!("a get with room adopts"));
        assert!(owned.drop.is_none(), "the caller's closure was taken");
        assert!(held.token.is_none());
        let parts = held.ask(b"p=1", GetShape::defaults(), None).parts;
        assert_eq!(parts.parameters, b"p=1");
        let carried = parts.carried().expect("the wire carries it");
        assert!(carried.value.is_none() && carried.attachment.is_none());
        assert!(carried.source_info.is_none());
        drop(cclosure);
        assert_eq!(DROPS.load(Ordering::SeqCst), before + 1);
    }

    /// Each get door's options move their parts into the get through that door's facts table, at
    /// the field it names, and once: a second take off the same options finds each moved value
    /// gone. NULL options move nothing. Turned red by a table that names another field than the
    /// struct holds the part in (`GET_MOVED`, `QUERIER_GET_MOVED`, `LIVELINESS_GET_MOVED`), or
    /// a take that leaves the caller's value in place (`GetMoved::of`).
    #[test]
    fn a_get_doors_options_move_their_parts_in_through_its_table_once() {
        use crate::abi::z_owned_bytes_t;
        use crate::encoding::{z_encoding_from_str, z_encoding_move, z_owned_encoding_t};
        use crate::{z_bytes_copy_from_str, z_bytes_move};

        // SAFETY: NULL options are read as moving nothing.
        let none = unsafe { GetMoved::of(core::ptr::null_mut(), &GET_MOVED) };
        assert!(matches!(none.payload, Ok(None)) && none.encoding.is_none());

        let bytes = |text: &core::ffi::CStr| {
            let mut owned = z_owned_bytes_t::null_value();
            // SAFETY: `owned` is a live, writable struct and `text` NUL-terminated.
            assert_eq!(
                unsafe { z_bytes_copy_from_str(&mut owned, text.as_ptr()) },
                Z_OK
            );
            owned
        };
        let encoding = || {
            let mut owned = z_owned_encoding_t::null_value();
            // SAFETY: as above.
            assert_eq!(
                unsafe { z_encoding_from_str(&mut owned, c"text/plain".as_ptr()) },
                Z_OK
            );
            owned
        };
        let read = |moved: &GetMoved| {
            (
                moved
                    .payload
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|b| b.to_vec()),
                moved
                    .attachment
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|b| b.to_vec()),
                moved.encoding.is_some(),
            )
        };
        let taken = (Some(b"v".to_vec()), Some(b"a".to_vec()), true);
        let gone = (None, None, false);

        let (mut value, mut attachment, mut coding) = (bytes(c"v"), bytes(c"a"), encoding());
        let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct; the moved values live in this frame.
        unsafe {
            z_get_options_default(&mut options);
            options.payload = z_bytes_move(&mut value);
            options.attachment = z_bytes_move(&mut attachment);
            options.encoding = z_encoding_move(&mut coding);
            let at = core::ptr::from_mut(&mut options).cast();
            assert_eq!(read(&GetMoved::of(at, &GET_MOVED)), taken, "a get's own");
            assert_eq!(read(&GetMoved::of(at, &GET_MOVED)), gone, "taken once");
        }

        let (mut value, mut attachment, mut coding) = (bytes(c"v"), bytes(c"a"), encoding());
        let mut options: crate::querier::z_querier_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe {
            crate::querier::z_querier_get_options_default(&mut options);
            options.payload = z_bytes_move(&mut value);
            options.attachment = z_bytes_move(&mut attachment);
            options.encoding = z_encoding_move(&mut coding).cast();
            let at = core::ptr::from_mut(&mut options).cast();
            let facts = &crate::querier::QUERIER_GET_MOVED;
            assert_eq!(read(&GetMoved::of(at, facts)), taken, "a querier's get's");
            assert_eq!(read(&GetMoved::of(at, facts)), gone, "taken once");
        }
    }

    /// The token a get door's options move in is taken through its table, once, for a get of the
    /// session, of a querier and of the liveliness tokens alike. Turned red by a table whose
    /// token names another field (`GetFacts::token`).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_get_doors_token_is_taken_through_its_table_once() {
        use crate::cancellation::{
            z_cancellation_token_move, z_cancellation_token_new, z_owned_cancellation_token_t,
        };
        #[cfg(feature = "object-pool")]
        let _held = crate::cancellation::pool_of_tokens_held();
        let token = || {
            let mut owned: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
            // SAFETY: `owned` is a live, writable struct.
            assert_eq!(unsafe { z_cancellation_token_new(&mut owned) }, Z_OK);
            owned
        };
        // SAFETY: each options struct is a live local whose token is moved in from this frame.
        unsafe {
            let mut held = token();
            let mut options: z_get_options_t = core::mem::zeroed();
            options.cancellation_token = z_cancellation_token_move(&mut held);
            let at = core::ptr::from_mut(&mut options).cast();
            assert!(GetMoved::of(at, &GET_MOVED).token.is_some(), "a get's own");
            assert!(GetMoved::of(at, &GET_MOVED).token.is_none(), "taken once");

            let mut held = token();
            let mut options: crate::querier::z_querier_get_options_t = core::mem::zeroed();
            options.cancellation_token = z_cancellation_token_move(&mut held);
            let at = core::ptr::from_mut(&mut options).cast();
            let facts = &crate::querier::QUERIER_GET_MOVED;
            assert!(GetMoved::of(at, facts).token.is_some(), "a querier's get's");
            assert!(GetMoved::of(at, facts).token.is_none(), "taken once");

            #[cfg(feature = "liveliness-get")]
            {
                let mut held = token();
                let mut options: crate::liveliness::z_liveliness_get_options_t =
                    core::mem::zeroed();
                options.cancellation_token = z_cancellation_token_move(&mut held);
                let at = core::ptr::from_mut(&mut options).cast();
                let facts = &crate::liveliness::LIVELINESS_GET_MOVED;
                assert!(
                    GetMoved::of(at, facts).token.is_some(),
                    "a liveliness get's"
                );
                assert!(GetMoved::of(at, facts).token.is_none(), "taken once");
            }
        }
    }

    /// A pooled token's slot goes back to its pool once the last of its handles and of the gets it
    /// was handed to let go, in whichever order they end, over a seeded run of news, clones,
    /// cancels, drops, gets of the session, of a querier and of the liveliness tokens, and ends of
    /// those gets: after each step the pool holds one slot for each token a handle or a get still
    /// holds. Turned red by a get door that takes no count of the token it is handed
    /// (`GetMoved::of`), or a token whose slot its last count keeps (`give_back_token`).
    #[cfg(feature = "object-pool")]
    #[test]
    fn a_pooled_tokens_slot_goes_back_once_its_handles_and_gets_let_go() {
        use crate::cancellation::{
            z_cancellation_token_cancel, z_cancellation_token_clone, z_cancellation_token_drop,
            z_cancellation_token_loan, z_cancellation_token_loan_mut, z_cancellation_token_move,
            z_cancellation_token_new, z_owned_cancellation_token_t,
        };
        /// A token of the run: the handles the program holds and the counts its gets hold.
        struct Held {
            handles: std::vec::Vec<z_owned_cancellation_token_t>,
            gets: std::vec::Vec<Strong<CancellationToken>>,
        }
        /// A get door's options with `handle` moved in, read as that door reads them: the count
        /// the get holds.
        unsafe fn handed(
            handle: &mut z_owned_cancellation_token_t,
            door: usize,
        ) -> Strong<CancellationToken> {
            // SAFETY: each options struct is a live local, every moved field null but the token.
            unsafe {
                let mut moved = match door {
                    0 => {
                        let mut options: z_get_options_t = core::mem::zeroed();
                        options.cancellation_token = z_cancellation_token_move(handle);
                        GetMoved::of(core::ptr::from_mut(&mut options).cast(), &GET_MOVED)
                    }
                    #[cfg(feature = "liveliness-get")]
                    2 => {
                        let mut options: crate::liveliness::z_liveliness_get_options_t =
                            core::mem::zeroed();
                        options.cancellation_token = z_cancellation_token_move(handle);
                        GetMoved::of(
                            core::ptr::from_mut(&mut options).cast(),
                            &crate::liveliness::LIVELINESS_GET_MOVED,
                        )
                    }
                    _ => {
                        let mut options: crate::querier::z_querier_get_options_t =
                            core::mem::zeroed();
                        options.cancellation_token = z_cancellation_token_move(handle);
                        GetMoved::of(
                            core::ptr::from_mut(&mut options).cast(),
                            &crate::querier::QUERIER_GET_MOVED,
                        )
                    }
                };
                moved
                    .token
                    .take()
                    .expect("the door takes the token it is handed")
            }
        }

        let _held = crate::cancellation::pool_of_tokens_held();
        let in_use = || crate::process_pool::token_report().in_use;
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        let mut tokens: std::vec::Vec<Held> = std::vec::Vec::new();
        // SAFETY: all-zero bytes are a null token.
        let mut first: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local handle.
        assert_eq!(
            unsafe { z_cancellation_token_new(&mut first) },
            Z_OK,
            "CONTROL: the pools are reserved and hold a token"
        );
        let before = in_use();
        let (mut gets_handed, mut gets_ended) = (0usize, 0usize);
        for _ in 0..2000 {
            let step = next(6);
            match step {
                0 if tokens.len() < 8 => {
                    // SAFETY: all-zero bytes are a null token.
                    let mut handle: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
                    // SAFETY: a local handle.
                    assert_eq!(unsafe { z_cancellation_token_new(&mut handle) }, Z_OK);
                    tokens.push(Held {
                        handles: std::vec![handle],
                        gets: std::vec::Vec::new(),
                    });
                }
                1 | 2 | 5 if !tokens.is_empty() => {
                    let at = next(tokens.len());
                    let held = &mut tokens[at];
                    if held.handles.is_empty() {
                        continue;
                    }
                    let one = next(held.handles.len());
                    match step {
                        1 => {
                            // SAFETY: all-zero bytes are a null token.
                            let mut copy: z_owned_cancellation_token_t =
                                unsafe { core::mem::zeroed() };
                            // SAFETY: a live handle and a local one.
                            let cloned = unsafe {
                                z_cancellation_token_clone(
                                    &mut copy,
                                    z_cancellation_token_loan(&held.handles[one]),
                                )
                            };
                            assert_eq!(cloned, Z_OK);
                            held.handles.push(copy);
                        }
                        2 => {
                            let mut handle = held.handles.swap_remove(one);
                            // SAFETY: a live handle, let go of once.
                            unsafe {
                                z_cancellation_token_drop(z_cancellation_token_move(&mut handle))
                            };
                        }
                        _ => {
                            // SAFETY: a live handle; no get registered a link to wait for.
                            let cancelled = unsafe {
                                z_cancellation_token_cancel(z_cancellation_token_loan_mut(
                                    &mut held.handles[one],
                                ))
                            };
                            assert_eq!(cancelled, Z_OK);
                        }
                    }
                }
                3 if !tokens.is_empty() => {
                    let at = next(tokens.len());
                    let held = &mut tokens[at];
                    if held.handles.is_empty() {
                        continue;
                    }
                    let one = next(held.handles.len());
                    let mut handle = held.handles.swap_remove(one);
                    // SAFETY: a live handle, moved into the options once.
                    held.gets.push(unsafe { handed(&mut handle, next(3)) });
                    gets_handed += 1;
                }
                4 if !tokens.is_empty() => {
                    let at = next(tokens.len());
                    let held = &mut tokens[at];
                    if held.gets.is_empty() {
                        continue;
                    }
                    let one = next(held.gets.len());
                    drop(held.gets.swap_remove(one));
                    gets_ended += 1;
                }
                _ => continue,
            }
            tokens.retain(|held| !held.handles.is_empty() || !held.gets.is_empty());
            assert_eq!(
                in_use(),
                before + tokens.len(),
                "one slot for each token a handle or a get holds"
            );
        }
        assert!(
            gets_handed > 0 && gets_ended > 0,
            "CONTROL: the run handed tokens to gets and ended gets"
        );
        for held in tokens {
            for mut handle in held.handles {
                // SAFETY: a live handle, let go of once.
                unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut handle)) };
            }
            drop(held.gets);
        }
        assert_eq!(in_use(), before, "every token of the run went back");
        // SAFETY: a live handle, let go of once.
        unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut first)) };
        assert_eq!(in_use(), before - 1);
    }

    /// The parameters a get reads: none for a null pointer or a zero length, the bytes otherwise.
    #[test]
    fn a_gets_parameters_are_read_where_they_lie() {
        let text = b"a=1;b=2\0";
        let ptr = text.as_ptr().cast::<core::ffi::c_char>();
        // SAFETY: `text` is NUL-terminated and readable for its length.
        unsafe {
            assert_eq!(parameters_in(core::ptr::null(), 3), b"");
            assert_eq!(parameters_in(ptr, 0), b"");
            assert_eq!(parameters_in(ptr, 3), b"a=1");
        }
    }

    /// Every get door adopts its closure before it reads where the get is asked from: a get on no
    /// session and a get through no querier each run the closure's drop once, answer
    /// `Z_ERR_NULL` and leave the caller's closure null. Turned red by an arm of `get_family` that
    /// reads the session or the querier before the adoption (the drop count stays where it was).
    #[test]
    fn a_get_from_a_querier_and_from_a_session_adopt_alike() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let closure = || {
            let mut owned = z_owned_closure_reply_t::null_value();
            // SAFETY: `owned` is a live, writable closure struct.
            let code = unsafe {
                z_closure_reply(&mut owned, None, Some(counted_drop), core::ptr::null_mut())
            };
            assert_eq!(code, Z_OK);
            owned
        };

        let mut owned = closure();
        // SAFETY: a null session, key and parameters; `owned` is a valid closure moved in.
        let rc = unsafe {
            z_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the session's get dropped it"
        );
        assert!(owned.drop.is_none(), "the caller's closure was taken");

        let mut owned = closure();
        // SAFETY: a null querier and parameters; `owned` is a valid closure moved in.
        let rc = unsafe {
            crate::querier::z_querier_get_with_parameters_substr(
                core::ptr::null(),
                core::ptr::null(),
                0,
                z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no querier");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            2,
            "the querier's get dropped it"
        );
        assert!(owned.drop.is_none(), "the caller's closure was taken");
    }
}
