// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The queryable (responder) half of the pico query plane: `z_closure_query`,
//! `z_declare_queryable` / `z_declare_background_queryable` /
//! `z_undeclare_queryable`, the loaned-query accessors, and
//! `z_query_reply` / `_del` / `_err`.
//!
//! A C queryable is recorded in the session's registry as a SECOND SSOT
//! alongside the subscription one (the `faces` module) and replayed onto every
//! face, so one C declaration answers queries from every connected peer — the
//! responder-side mirror of the subscriber fan-out. Per-face request-id
//! independence (each face's wz session allocates its own request ids) makes
//! cross-face rid collision unrepresentable rather than merely untested.
//!
//! ## The owned query
//!
//! The owned-query family (`z_query_clone` / `z_query_take_from_loaned` / the
//! `z_owned_query_t` ownership set) is exported, with the query's accessors
//! (`z_query_encoding`, `z_query_source_info`, `z_query_accepts_replies`) and
//! `z_queryable_id`. pico's channel handlers
//! (`include/zenoh-pico/api/handlers.h`, e.g. `z_fifo_channel_query_new`) are
//! `static inline`: they compile into the USER's object file and their bodies
//! call `z_query_take_from_loaned` / `z_query_move` / `z_query_drop`, so a
//! program that keeps a query and answers it later links against these.
//!
//! What lets a kept query answer after its callback is the engine's keep of it
//! (R2953, open-debt item 836): it answers on the query's own route and holds
//! the `ResponseFinal` until the copy is let go, as pico's `_z_query_clear`
//! does. Either engine keeps the query by the row it handed the callback and
//! names the keep by a row of its own (`wz_capi_port::SessionApi::keep_query`), and the
//! copy owns its key and parameters (in
//! the process pools' payload arena, or on the heap in a library without
//! them) and holds its session weakly, as pico's `_z_query_t` owns its key and
//! parameters and holds a weak session, so a copy kept past its session holds
//! none of the session's memory. The family
//! was withheld until that seam existed, because exporting it without one would
//! have made every channel-based queryable link and then silently fail to
//! answer; the owned query is answered by the row of its keep.
//!
//! ## Replies
//!
//! `z_query_reply` hands its reply to the session's engine by the row of the
//! query (`wz_capi_port::SessionApi::reply_query`), read where the caller holds it: no
//! copy of the caller's key and no list of replies is kept for later. While the
//! C callback runs, the row is the call's, and the engine writes the reply into
//! the responder of the dispatch the query arrived in, whose `Response`s leave
//! the session after the handler returns; a kept query's row answers on the
//! query's own route. The session is reached as zenoh-pico's `z_query_reply`
//! reaches it, by upgrading the weak session the query holds, once per reply
//! (`vendor/zenoh-pico/src/api/api.c` @ `_z_session_weak_upgrade_if_open`).

use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering};

use wz_capi_port::{QueryRow, Refusal};
use wz_session_core::byte_run::ReplyRun;
use wz_session_core::query_sink::{
    AnswerParts, ErrParts, QueryAnswer, QueryRef, ReplyError, ReplyFrom, ShownQuery,
};
use wz_session_core::reply_stage::TimestampParts;
use wz_session_core::sample::SourceInfo;

use crate::abi::{impl_handle_ownership7, z_loaned_bytes_t, z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::ffi::{guarded, CClosure as FfiClosure};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::option_fields::field_at;
use crate::pubsub::{SendFacts, SendParts};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_KEYEXPR_NOT_MATCH, Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_TX_FAILED,
    Z_OK,
};
use crate::session::{z_loaned_session_t, EngineHandle};

// The loaned query, its closure and its readers are in every build; a queryable's are these.
pub use crate::lent_query::*;

// The enum-typed option fields (`z_congestion_control_t`, `z_priority_t`) are in
// `crate::qos`. Both are documented "Deprecated: ignored, taken from query" on the
// reply options, `z_query_reply_options_t` (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
// `} z_query_reply_options_t;`), so the reply
// options below carry them for layout only.
use crate::qos::{z_congestion_control_t, z_priority_t};

/// The door a reply came by: zenoh-pico sends a Put and a Del through one body with the kind
/// beside the payload (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_reply(`)
/// and an Err through its own, with the encoding the options carried
/// (`vendor/zenoh-pico/src/api/api.c` @ `_z_encoding_from_moved(opts.encoding));`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReplyKind {
    /// `z_query_reply`.
    Put,
    /// `z_query_reply_del`.
    Del,
    /// `z_query_reply_err`.
    Err,
}

/// The route a query is answered and kept by: the row its engine names it by, the call's while
/// its callback runs or the keep's for a query kept past it, on the session the queryable's row
/// keeps weakly, upgraded for each reply and each keep, as zenoh-pico's `z_query_reply` upgrades
/// its query's weak session (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_session_weak_upgrade_if_open`). Two plain values: a marshal holds it by value, and a keep
/// holds it with the row of the keep ([`Deferred`]).
#[derive(Clone, Copy)]
struct Route {
    session: EngineHandle,
    row: QueryRow,
}

impl Route {
    /// Answer the query, whose key is `query_key`, with `answer` by its row
    /// ([`wz_capi_port::SessionApi::reply_query`]): the one way of every reply, in the callback
    /// and after a keep. Each reply names the session as its responder, as zenoh-pico names itself
    /// on every reply it sends, a sample, a delete and an error alike: its own zid with entity
    /// id 0 (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_n_msg_make_reply_ok_put(&z_msg, &zn->_local_zid,`). A querier reads it back as the
    /// reply's replier (`z_reply_replier_id`). Upstream zenoh's own queryable names its entity id
    /// there instead (`zenoh/src/api/queryable.rs` @ `eid: self.eid,`); the pico ABI answers as
    /// the library it stands in for. A session gone since the door asked for it sends nothing, and the
    /// reply is told so.
    fn reply(&self, query_key: &str, answer: &QueryAnswer<'_>) -> Result<(), ReplyError> {
        let Some(engine) = self.session.upgrade() else {
            return Err(ReplyError::SessionClosed);
        };
        let zid = wz_capi_port::SessionApi::session_zid(&*engine);
        wz_capi_port::SessionApi::reply_query(
            &*engine,
            self.row,
            query_key,
            answer,
            ReplyFrom::named(zid.as_slice(), 0),
        )
    }

    /// The code of `answer`, refused as `why`, its cause told beside it where the code does not say it.
    // Out of line: a reply that is sent goes through none of it.
    #[cfg(feature = "call-cause")]
    #[cold]
    #[inline(never)]
    fn refused(&self, why: ReplyError, answer: &QueryAnswer<'_>) -> ZResult {
        match why {
            ReplyError::NoRoom => self.unsent(),
            ReplyError::PayloadTooLarge => too_long(),
            ReplyError::Unwritable if past_a_message(answer) => too_long(),
            why => reply_code(Err(why)),
        }
    }

    /// The code of a reply its link did not take, told as that link ended or for want of its room, or
    /// as the session's state where the reply was made inside its own transport's send.
    #[cfg(feature = "call-cause")]
    fn unsent(&self) -> ZResult {
        if let Some(engine) = self.session.upgrade() {
            if engine.is_in_program_call() {
                return crate::session::refused_in_call();
            }
            engine.note_refused_reply(self.row);
        }
        Z_ERR_TRANSPORT_TX_FAILED
    }

    /// Keep the query past its call, its Final held until the keep is released: the row of the
    /// keep, or `None` where the engine finds no call of the query to keep
    /// ([`wz_capi_port::SessionApi::keep_query`]). A session gone is closed.
    fn keep(&self) -> Result<Option<QueryRow>, Refusal> {
        match self.session.upgrade() {
            Some(engine) => wz_capi_port::SessionApi::keep_query(&*engine, self.row),
            None => Err(Refusal::Closed),
        }
    }

    /// Whether the session the query came in on has been closed, or is gone.
    fn session_closed(&self) -> bool {
        <crate::session::EngineHold as wz_capi_port::EngineHolder>::handle_closed(&self.session)
    }
}

/// The parts of a door's one answer ([`door_answer`]), of either kind in the one place.
enum DoorAnswer<'a> {
    Sample(AnswerParts<'a>),
    Err(ErrParts<'a>),
}

/// The one reply a door of `kind` was moved, handed to `hand` as the answer the engine writes
/// ([`QueryAnswer`]), read where it lies: a sample under `keyexpr` with `payload`, `attachment` and what the door's
/// options carried (`parts`); an Err names no key, the responder sends it under the query's own,
/// with only its encoding read of the options. Every reply is handed to the engine as this value
/// ([`Route::reply`]), whichever route it takes, so no two answer differently.
///
/// `query_qos` is the QoS of the query being answered: a reply takes its congestion control and
/// priority from it and its express bit from its own options, which replaces the query's, as
/// zenoh-pico builds every reply's QoS (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_n_qos_create(is_express, _z_n_qos_get_congestion_control(query->_qos), _z_n_qos_get_priority(query->_qos));`).
/// The stamps are the options' own: `timestamp` lent where the options hold it, and `source_info`,
/// which the caller reads and the answer borrows. One answer is made, and handed once.
fn door_answer<'a, R>(
    kind: ReplyKind,
    keyexpr: &'a str,
    payload: &'a [u8],
    attachment: Option<&'a [u8]>,
    parts: &'a SendParts,
    (timestamp, source_info, query_qos): (
        Option<TimestampParts<'a>>,
        Option<&'a SourceInfo>,
        wz_session_core::sample::QosLevel,
    ),
    hand: impl FnOnce(&QueryAnswer<'_>) -> R,
) -> R {
    let mut made = if kind == ReplyKind::Err {
        // UNPACKED. `EncodingHint::packed_id` is the wire word `(id << 1) | has_schema`, while
        // `ErrParts::new` takes the content-type prefix and packs it itself, so the packed word
        // would be shifted twice and put a different content type on the wire. The zenoh-c ABI's
        // Err arm does the same projection.
        let (id, schema) = match parts.encoding() {
            Some(encoding) => (Some(encoding.packed_id >> 1), encoding.schema),
            None => (None, None),
        };
        DoorAnswer::Err(ErrParts::new(id, schema, payload))
    } else if kind == ReplyKind::Put {
        DoorAnswer::Sample(AnswerParts::keyed_encoded(
            keyexpr,
            payload,
            parts.encoding(),
        ))
    } else {
        // A Del's body declares no encoding.
        DoorAnswer::Sample(AnswerParts::keyed_del(keyexpr))
    };
    // The fields are laid over the answer where it lies, so a Put and a Del are made by one write
    // of each.
    let answer = match &mut made {
        DoorAnswer::Err(error) => QueryAnswer::Err(error),
        DoorAnswer::Sample(answer) => {
            answer.auto_stamp = true;
            answer.timestamp = timestamp;
            answer.source_info = source_info;
            answer.attachment = attachment.map(ReplyRun::of);
            answer.qos = Some(query_qos.with_express(parts.is_express()));
            QueryAnswer::Sample(answer)
        }
    };
    // Called once for either, so its one caller holds it once.
    hand(&answer)
}

/// The code `z_query_reply` / `z_query_reply_del` answer for a reply the session's responder
/// staged or refused: `Z_ERR_GENERIC` for a query no call or keep answers by its row, `_Z_ERR_KEYEXPR_NOT_MATCH` for a reply keyed outside the query, which the
/// responder judges in the dialect the pico ABI opens its sessions in, zenoh-pico's
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_Z_ERR_KEYEXPR_NOT_MATCH`), so the door judges no
/// key itself. Every other refusal is a reply that went to nobody, answered as pico's
/// `_z_send_reply` answers a send that failed (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`):
/// its link had no room for it once its wait was spent, or none for one the thread that reads the
/// links made, which may not wait, past the replies the session holds for that link; its own bytes
/// cannot be written; or it is past a bound of the build.
fn reply_code(staged: Result<(), wz_session_core::query_sink::ReplyError>) -> ZResult {
    match staged {
        Ok(()) => Z_OK,
        Err(wz_session_core::query_sink::ReplyError::KeyExprNotMatch) => Z_ERR_KEYEXPR_NOT_MATCH,
        // No call of the query runs on this thread and no keep of it is held: a loaned query
        // answered from another thread, or after its callback returned.
        Err(wz_session_core::query_sink::ReplyError::NoQuery) => crate::result::Z_ERR_GENERIC,
        // The session's close came first: answered as every call on a closed session is.
        Err(wz_session_core::query_sink::ReplyError::SessionClosed) => Z_ERR_SESSION_CLOSED,
        Err(_) => Z_ERR_TRANSPORT_TX_FAILED,
    }
}

/// Whether `answer` states more bytes than a message's 32-bit length counts: a reply that could not be
/// written is refused as one whose timestamp could not be, and says no more.
#[cfg(feature = "call-cause")]
fn past_a_message(answer: &QueryAnswer<'_>) -> bool {
    use wz_session_core::query_sink::PartsBody;
    let (payload, attachment) = match *answer {
        QueryAnswer::Sample(parts) => (
            match &parts.body {
                PartsBody::Put(payload) => payload.len(),
                _ => 0,
            },
            parts.attachment.map_or(0, |attachment| attachment.len()),
        ),
        QueryAnswer::Err(parts) => (parts.payload.len(), 0),
    };
    u32::try_from(payload.max(attachment)).is_err()
}

/// The code of a reply of more bytes than the library carries, its cause told beside it.
#[cfg(feature = "call-cause")]
#[cold]
#[inline(never)]
fn too_long() -> ZResult {
    use crate::call_cause::{because, Why};
    let why = Why::of(wz_session_core::link::LinkCauseKind::TooLong);
    because(Z_ERR_TRANSPORT_TX_FAILED, why)
}

/// What a query kept past its callback copies of the query it was copied from
/// ([`QueryMarshal::escaped_parts`]): the bytes no row of the engine lends, its key, its
/// parameters, its payload, its attachment and its encoding's schema, one after another in one
/// block, and where each starts there. What a reply is built from beside the key (the replies the
/// query accepts and its QoS) is the engine's kept row's, and its route is the keep's
/// ([`Deferred`]).
struct EscapedParts {
    block: crate::bytes::Block,
    starts: [*const u8; 5],
}

/// A query kept past its dispatch: the row of the engine's keep, released once, at the drop, and
/// the session, held weakly as zenoh-pico's `_z_query_t` holds its session, so a copy kept past its
/// session holds none of the session's memory. The bytes the query reads are the copy's own
/// ([`QueryMarshal::escaped_parts`]). The owned queries that hold it are counted, as zenoh-pico counts
/// the clones of its `_z_query_rc_t`: a clone of a kept query is one count more of the same object,
/// and the last let go of drops it, with its keep, so the query's Final leaves once.
#[repr(C)]
struct Deferred {
    /// The route of the keep: its row, on the query's session.
    route: Route,
    /// The owned queries that hold this one, one at its escape.
    copies: AtomicU32,
}

impl Deferred {
    /// The keep of the query `route` answers by the row of the keep, held by its one escaped copy.
    fn kept(route: Route) -> Self {
        Self {
            route,
            copies: AtomicU32::new(1),
        }
    }

    /// One owned query more holds this one: refused with `Z_ERR_OVERFLOW` when the count is at the
    /// most it holds, which it never passes.
    fn hold_once_more(&self) -> Result<(), ZResult> {
        self.copies
            .try_update(Ordering::AcqRel, Ordering::Acquire, |copies| {
                copies.checked_add(1)
            })
            .map(|_| ())
            .map_err(|_| crate::result::Z_ERR_OVERFLOW)
    }

    /// One owned query that held this one lets go: whether it was the last.
    fn let_go_once(&self) -> bool {
        self.copies.fetch_sub(1, Ordering::AcqRel) == 1
    }
}

impl Drop for Deferred {
    fn drop(&mut self) {
        #[cfg(test)]
        tests::KEEPS_RELEASED.with(|released| released.set(released.get() + 1));
        // A session gone took its keep of the query with its memory.
        if let Some(engine) = self.route.session.upgrade() {
            wz_capi_port::SessionApi::release_query(&*engine, self.route.row);
        }
    }
}

/// The owned marshal behind a borrowed `z_loaned_query_t` during one callback.
///
/// Reads the query's keyexpr, parameters and value where the wz [`QueryRef`] holds them for the
/// call, caches the loaned views the accessors hand back, and hands each reply the callback asks
/// for to the query's engine as it is asked for, by the call's row ([`Answered::Call`]).
pub(crate) struct QueryMarshal {
    /// The query's key, as its accessor hands it out: where the view holds it for the callback's
    /// call, or in the block of a query kept past it ([`Kept`]).
    pub(crate) loaned_keyexpr: z_loaned_keyexpr_t,
    /// The query's parameters, where its key lies.
    parameters: *const [u8],
    /// R311y559 — the query's `(zid, eid, sn)` source triple, in the pico ABI
    /// shape `z_query_source_info` hands back a POINTER to. Stored rather than
    /// synthesised per call for the same reason every cached view here is: the
    /// accessor returns a pointer, and a stack temporary would dangle. Pico's
    /// null source for a query that carried none, as pico's own query holds one.
    pub(crate) source_info: crate::pubsub::z_source_info_t,
    /// The query's ENCODING, held in the view its accessor hands out, so it is let go of with the
    /// marshal and costs no place of its own; the null view for a query that carried none, which
    /// lends the default encoding's constant (`z_query_encoding`). It names its state once
    /// [`Self::bind`] ran.
    pub(crate) loaned_encoding: crate::encoding::z_loaned_encoding_t,
    /// The query's value payload, EMPTY when the query carried no value ext.
    ///
    /// There is deliberately no `has_payload` companion. pico's
    /// `z_query_payload` is `return &..->_value.payload` — it hands back a
    /// pointer unconditionally and lets an empty payload speak for itself
    /// (`vendor/zenoh-pico/src/api/api.c:476`), and the same is true of
    /// `z_query_attachment` (:472). Carrying a presence flag here invites the
    /// accessor to return NULL for absence, which is the one thing a pico
    /// program cannot survive; see the accessors' own docstrings.
    ///
    /// One piece, as it is lent over the bytes a query carried in one run: what keeps it copies
    /// that run ([`Self::escaped_parts`]).
    pub(crate) loaned_payload: z_loaned_bytes_t,
    /// The query's attachment, EMPTY when absent. Same no-presence-flag rule as
    /// [`Self::loaned_payload`].
    pub(crate) loaned_attachment: z_loaned_bytes_t,
    /// The id of the request the query came in; none for a query the session asked of itself
    /// ([`Self::request_id`]). A reply names its query by the hold it goes through, not by this.
    #[cfg(feature = "query-request-id")]
    request_id: Option<wz_session_core::wire_id::RequestId>,
    /// R2594 — the query's QoS, which a DEFERRED reply inherits. It
    /// has no pico accessor; it is carried only so the escaped responder can
    /// seed its replies from it.
    qos: wz_session_core::sample::QosLevel,
    /// How the query is answered, and what a kept one holds.
    ///
    /// It also says whether the session has been closed: a reply on a query whose
    /// session has been closed answers `_Z_ERR_SESSION_CLOSED`, as pico's
    /// `z_query_reply*` do before anything else (`vendor/zenoh-pico/src/api/api.c`,
    /// `_z_session_weak_upgrade_if_open`). Only an ESCAPED query can meet a closed
    /// session: a callback's own query cannot outlive the session it runs on.
    answered: Answered,
    /// The node at the far end of the link the query came over, when its engine named one
    /// ([`zext_query_get_link_peer`](crate::link_peer::zext_query_get_link_peer)).
    #[cfg(feature = "link-peer")]
    link_peer: Option<wz_session_core::session_zid::SessionZid>,
}

/// How a query a marshal shows is answered ([`QueryMarshal::answered`]).
// Laid out as C lays it, as [`Kept`] and [`Deferred`] are, their first field first: the route of a
// call and that of a keep lie at one place, so reading it asks nothing of which the query has.
#[repr(C)]
enum Answered {
    /// By nothing: built outside a dispatch (a test's fixture), which can neither answer nor be
    /// escaped ([`clone_query_marshal`]).
    #[cfg(test)]
    Nothing,
    /// By the row the engine handed the call, while the callback runs, on the session the
    /// queryable's row keeps weakly ([`queryable_sink`]).
    Call(Route),
    /// By its keep, once kept past the callback.
    Kept(Kept),
}

/// What a query kept past its callback holds, let go of in this order: the keep each reply issued
/// long after goes through, then the block its bytes lie in. Each escape from a callback is its own
/// hold (pushing the same query into two channels is legal); a clone of an escaped marshal is one
/// count more of it ([`Deferred::hold_once_more`]), and the hold is released with the last of them.
#[repr(C)]
struct Kept {
    deferred: Deferred,
    /// Held for its drop alone: the one block the copy's bytes were copied into
    /// ([`EscapedParts`]), which its key, parameters, payload, attachment and schema read.
    _block: crate::bytes::Block,
}

impl QueryMarshal {
    /// The word a kept query holds another by while both wait in a line of their one owner's, who hands
    /// neither to anybody: the declared row of its key, which a query that came by a link names none of
    /// ([`z_loaned_keyexpr_t::borrowed`]). It is null again before the query is read.
    ///
    /// # Safety
    /// `handle` is a kept query's.
    #[cfg(feature = "replay-cache")]
    unsafe fn next_in_line(handle: *mut c_void) -> *mut *mut c_void {
        // SAFETY: the caller's; the field is an option of a pointer to a sized type, laid out as one.
        unsafe { core::ptr::addr_of_mut!((*handle.cast::<Self>()).loaned_keyexpr._handle).cast() }
    }

    /// The marshal showing `view`, its bytes read where the view holds them, answered as `answered`
    /// says.
    /// Its encoding's view is UNBOUND: [`Self::bind`] runs once the value lies at its final address,
    /// which [`Self::write_at`] is.
    ///
    /// # Safety
    /// What `view` borrows outlives the marshal.
    #[inline(always)]
    unsafe fn showing(view: &QueryRef<'_>, answered: Answered) -> Self {
        // SAFETY: the bytes outlive the marshal, the view's for the call or the block's it holds,
        // and a payload lent over them holds nothing a drop would let go of.
        let lent =
            |bytes: Option<&[u8]>| unsafe { z_loaned_bytes_t::lent(bytes.unwrap_or_default()) };
        Self {
            loaned_keyexpr: z_loaned_keyexpr_t::borrowed(view.keyexpr.as_ptr(), view.keyexpr.len()),
            // Absence collapses to EMPTY, not to a flag: the accessors hand C a pointer either way.
            parameters: view.parameters.unwrap_or_default() as *const [u8],
            loaned_payload: lent(view.payload),
            loaned_attachment: lent(view.attachment),
            loaned_encoding: crate::encoding::z_loaned_encoding_t::holding(view.encoding.map(
                |(packed_id, schema)| {
                    // SAFETY: as the payload's.
                    unsafe { crate::encoding::EncodingState::lent(packed_id, schema) }
                },
            )),
            source_info: crate::pubsub::z_source_info_t::empty(),
            #[cfg(feature = "query-request-id")]
            request_id: (!view.is_local).then_some(view.rid),
            qos: view.qos,
            answered,
            #[cfg(feature = "link-peer")]
            link_peer: view.link_peer,
        }
    }

    /// Write at `at` the marshal [`Self::showing`] makes, and bind it there, at its final address:
    /// the dispatch's marshal, in its call's frame, and a kept copy, in its slot, are written by
    /// this one body, so neither is moved nor patched after.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for one and holds none; what `view`
    /// borrows outlives the marshal.
    #[inline(never)]
    unsafe fn write_at(at: *mut Self, view: &QueryRef<'_>, answered: Answered) {
        // SAFETY: the caller's.
        unsafe {
            at.write(Self::showing(view, answered));
            // Through the projection the sample plane uses, so a `(zid, eid, sn)` read off a query
            // and one read off a sample cannot render differently.
            if let Some(info) = view.source_info {
                crate::pubsub::source_info_at(core::ptr::addr_of_mut!((*at).source_info), info);
            }
            (*at).bind();
        }
    }

    /// [`Self::write_at`] of the marshal `query` is shown by for a callback's call, answered by
    /// `row` on `session`.
    ///
    /// # Safety
    /// [`Self::write_at`]'s, what `query` borrows outliving the marshal.
    // Out of line: the query's record and the route its replies take lie in this frame, which is
    // given back before the program's callback is called.
    #[inline(never)]
    unsafe fn write_for_call(
        at: *mut Self,
        query: &impl ShownQuery,
        session: &EngineHandle,
        row: QueryRow,
    ) {
        let call = Route {
            session: *session,
            row,
        };
        // SAFETY: the caller's.
        unsafe { Self::write_at(at, &query.shown(), Answered::Call(call)) }
    }

    /// The marshal of `view` as a value, UNBOUND, answered by nothing: a fixture for the tests,
    /// which bind it where it lies.
    ///
    /// # Safety
    /// The marshal is dropped before the borrow of `view` ends.
    #[cfg(test)]
    unsafe fn new(view: &QueryRef<'_>) -> Self {
        // SAFETY: the caller's.
        unsafe { Self::showing(view, Answered::Nothing) }
    }

    /// The query's key.
    fn key_text(&self) -> &str {
        let (start, len) = (self.loaned_keyexpr._start, self.loaned_keyexpr._len);
        // SAFETY: the view is of a `str` (`Self::showing`), which lies where the query's view holds
        // it for as long as the marshal lives, or in the block a kept copy holds.
        unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(start, len)) }
    }

    /// The query's payload, as its accessor lends it.
    fn payload(&self) -> &crate::bytes::ByteBuf {
        // SAFETY: a view `Self::showing` made, which holds the payload in its words.
        unsafe { crate::bytes::bytes_ref(&self.loaned_payload) }
            .unwrap_or(&crate::bytes::NULL_PAYLOAD)
    }

    /// The query's attachment, as its accessor lends it.
    fn attachment(&self) -> &crate::bytes::ByteBuf {
        // SAFETY: as `Self::payload`'s.
        unsafe { crate::bytes::bytes_ref(&self.loaned_attachment) }
            .unwrap_or(&crate::bytes::NULL_PAYLOAD)
    }

    /// The query's parameters.
    pub(crate) fn parameter_bytes(&self) -> &[u8] {
        // SAFETY: as `Self::key_text`'s.
        unsafe { &*self.parameters }
    }

    /// The node at the far end of the link the query came over, when its engine named one: the
    /// query's own, which an escaped copy keeps.
    #[cfg(feature = "link-peer")]
    pub(crate) fn link_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        self.link_peer
    }

    /// The id of the REQUEST the query came in, as its sender wrote it; `None` for a query the
    /// session asked of itself, which came in none. An escaped copy keeps both.
    #[cfg(feature = "query-request-id")]
    pub(crate) fn request_id(&self) -> Option<wz_session_core::wire_id::RequestId> {
        self.request_id
    }

    /// The route the query is answered by: its keep's for an ESCAPED query, whose callback returned
    /// long ago, and the call's while the callback runs; none for a marshal built outside a
    /// dispatch.
    fn route(&self) -> Option<&Route> {
        match &self.answered {
            #[cfg(test)]
            Answered::Nothing => None,
            Answered::Call(route) => Some(route),
            Answered::Kept(kept) => Some(&kept.deferred.route),
        }
    }

    /// The keep of an ESCAPED query; none for a callback's own.
    fn deferred(&self) -> Option<&Deferred> {
        match &self.answered {
            Answered::Kept(kept) => Some(&kept.deferred),
            _ => None,
        }
    }

    /// Whether the session this query arrived on has been closed: the held query's answer for an
    /// escaped copy, the call's while the callback runs.
    pub(crate) fn session_closed(&self) -> bool {
        self.route().is_some_and(|route| route.session_closed())
    }

    /// The session this query is answered on and its row there: the keep's for an escaped copy, the
    /// call's while the callback runs, and none for one built outside a dispatch.
    #[cfg(feature = "replay-cache")]
    pub(crate) fn answered_on(&self) -> Option<(EngineHandle, QueryRow)> {
        self.route().map(|route| (route.session, route.row))
    }

    /// What a copy kept past the dispatch copies of this query: the bytes it reads that no row of
    /// the engine lends (its key, its parameters, its payload, its attachment and its encoding's
    /// schema), copied once into one block, as a kept sample's are
    /// ([`crate::pubsub::SampleParts::write_kept`]). Made before the hold is taken, so that no room for
    /// them holds nothing open; refused as zenoh-pico refuses a copy it cannot allocate. The block is
    /// the slot `into` claimed where there is a claim (`crate::bytes::Block::laid`).
    fn escaped_parts(
        &self,
        into: crate::bytes::LayIn<'_>,
    ) -> Result<EscapedParts, crate::bytes::NoRoom> {
        let schema = self
            .loaned_encoding
            .held()
            .and_then(|encoding| encoding.view().schema)
            .unwrap_or_default();
        // SAFETY: each run is this marshal's, which outlives the payloads lent over them here.
        let [key, parameters, schema] =
            [self.key_text().as_bytes(), self.parameter_bytes(), schema]
                .map(|bytes| unsafe { crate::bytes::ByteBuf::lent(bytes) });
        let lent = [
            &key,
            &parameters,
            self.payload(),
            self.attachment(),
            &schema,
        ];
        let mut starts = [core::ptr::null::<u8>(); 5];
        let block =
            crate::bytes::lay_parts(&lent, &mut starts, into).ok_or(crate::bytes::NoRoom)?;
        Ok(EscapedParts { block, starts })
    }

    /// An INDEPENDENT copy answered by its keep — what `z_query_take_from_loaned` hands back — as
    /// a value, for the tests, which bind it where it lies.
    #[cfg(test)]
    fn deep_copy_deferred(&self, held: Deferred, parts: EscapedParts) -> Self {
        let mut copy = core::mem::MaybeUninit::<Self>::uninit();
        // SAFETY: the place is a `Self`'s and holds none, and the copy writes it whole.
        unsafe {
            self.write_kept(copy.as_mut_ptr(), held, parts);
            copy.assume_init()
        }
    }

    /// An INDEPENDENT copy answered by its keep, as `z_query_take_from_loaned` hands it back,
    /// written at `at`, where it stays: what this marshal shows, its bytes read in the block of
    /// `parts` ([`Self::escaped_parts`]), which it holds, and its replies going through `held`.
    /// It holds nothing the dispatch lent.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for one and holds none.
    unsafe fn write_kept(&self, at: *mut Self, held: Deferred, parts: EscapedParts) {
        let EscapedParts { block, starts } = parts;
        let [key_at, parameters_at, payload_at, attachment_at, schema_at] = starts;
        // SAFETY: `laid` wrote each part's bytes at its start of `block`, the key's valid UTF-8
        // as they were; the copy holds the block, so what it reads there lives as long as it.
        let at_block = |start: *const u8, len: usize| -> &'static [u8] {
            unsafe { core::slice::from_raw_parts(start, len) }
        };
        let key = self.key_text();
        let encoding = self.loaned_encoding.held().map(|encoding| {
            let view = encoding.view();
            (
                view.packed_id,
                view.schema.map(|schema| at_block(schema_at, schema.len())),
            )
        });
        // SAFETY: as `at_block`'s: a copy of the key's bytes.
        let key = unsafe { core::str::from_utf8_unchecked(at_block(key_at, key.len())) };
        let view = QueryRef {
            parameters: Some(at_block(parameters_at, self.parameter_bytes().len())),
            payload: Some(at_block(payload_at, self.payload().len())),
            attachment: Some(at_block(attachment_at, self.attachment().len())),
            encoding,
            #[cfg(feature = "link-peer")]
            link_peer: self.link_peer,
            ..QueryRef::new(0, key, self.qos)
        };
        // SAFETY: the caller's; the bytes `view` reads lie in the block the copy holds. The call
        // was lent for the callback alone; the copy answers by the keep it carries.
        unsafe {
            let kept = Kept {
                deferred: held,
                _block: block,
            };
            Self::write_at(at, &view, Answered::Kept(kept));
            // Held in the form C reads them in, so they go to the copy as they are.
            (*at).source_info = self.source_info;
            #[cfg(feature = "query-request-id")]
            {
                (*at).request_id = self.request_id;
            }
        }
    }

    /// Point the encoding's view at the state it holds, which lies in the marshal: run once the
    /// marshal lies at its final address, since a move leaves the view naming the old one. The key,
    /// the payload and the attachment are held in the views that lend them and name bytes that
    /// lie outside the marshal, so they read the same wherever it lies.
    fn bind(&mut self) {
        self.loaned_encoding.bind_held();
    }

    /// Hand a reply the C callback asked for to the query's engine, by the query's row
    /// ([`Self::route`]). A marshal that has none, built outside a dispatch, has no route to
    /// answer, and a row the engine runs no call of on this thread (a loaned query answered from
    /// another thread) is refused the same way ([`reply_code`]).
    fn reply(&self, answer: &QueryAnswer<'_>) -> ZResult {
        let Some(route) = self.route() else {
            return crate::result::Z_ERR_GENERIC;
        };
        let told = route.reply(self.key_text(), answer);
        #[cfg(feature = "call-cause")]
        if let Err(why) = told {
            return route.refused(why, answer);
        }
        reply_code(told)
    }
}

/// The marshal the loaned query's cell names, or `None` on a null pointer or an empty cell.
///
/// # Safety
/// `query` must be null or a query's cell this crate wrote.
pub(crate) unsafe fn query_marshal<'a>(query: *const z_loaned_query_t) -> Option<&'a QueryMarshal> {
    crate::abi::handle_ref::<z_loaned_query_t, QueryMarshal>(query)
}

/// Exchange the query `names` names with the one `query` names for its keeper
/// (`ZEXT_AFTER_ANSWER_LINE`), which is no hold of either: `Z_ERR_NULL` for none of the two, and
/// `Z_EINVAL` for a query lent for a callback, which nobody keeps.
///
/// # Safety
/// `query` is null or a live loan, and one that is kept has one keeper, this call's; `names` is null or
/// an owned query's storage.
#[cfg(feature = "replay-cache")]
pub(crate) unsafe fn exchange_next_in_line(
    query: *const z_loaned_query_t,
    names: *mut z_owned_query_t,
) -> ZResult {
    // SAFETY: the caller's.
    let (Some(marshal), Some(names)) = (unsafe { query_marshal(query) }, unsafe { names.as_mut() })
    else {
        return crate::result::Z_ERR_NULL;
    };
    if marshal.deferred().is_none() {
        return Z_EINVAL;
    }
    // SAFETY: a query's cell, whose word is its block's own pointer and not one made of the borrow
    // above, which ended.
    unsafe {
        let handle = *query.cast::<*mut c_void>();
        core::ptr::swap(QueryMarshal::next_in_line(handle), &mut names.handle);
    }
    Z_OK
}

/// A C queryable's closure as its door takes it: the queryable plane's instantiation of the shared
/// [`crate::ffi::CClosure`] mechanism, whose parts its row holds from the declaration on
/// ([`queryable_sink`]). Its C `drop(context)` runs exactly once: when the engine lets the row's
/// callback go after its last call, or when a refusal drops the closure before it was handed over.
pub(crate) type CQueryClosure = FfiClosure<z_closure_query_callback_t>;

// SAFETY: the responder plane's own argument, written here rather than granted
// by a blanket impl on the generic (see `crate::ffi::CClosure`).
//
// The row's callback reads the closure through a shared borrow from whichever thread hands it a
// query. Sharing `&CQueryClosure` is sound because the closure is two C pointers Rust only
// reads, and WHO calls `call` is pico's contract, kept in each arm:
//
// - Without `local-queryable` every queryable is `Locality::Remote`, which the
//   queryable's own declaration makes MECHANICAL rather than a promise: a Remote
//   queryable is unreachable from the session's in-process fan (gated on the
//   queryable's locality), so no `z_get` on the C thread, whatever
//   locality IT chooses, can run this handler there. The handler fires from the
//   session's inbound dispatch alone, as pico's default build fires it from
//   its read task alone.
// - With `local-queryable` a queryable whose `allowed_origin` admits it answers
//   the session's own get inside `z_get`, on the calling thread, while the read
//   task may be answering a peer's query with it at once. pico does exactly that:
//   `_z_session_deliver_query_locally` runs on the thread that called `z_get`,
//   and the queryable callback runs outside the session lock. A program built
//   with that switch is written for it.
//
// `drop` runs only when the engine lets the row's callback go, after its last call has returned.
unsafe impl Sync for CQueryClosure {}

/// The C function of a queryable's closure, its first argument erased as the port holds it.
fn erase_query_call(
    call: unsafe extern "C" fn(*const z_loaned_query_t, *mut c_void),
) -> wz_capi_port::CCall {
    // SAFETY: the two differ in the pointee of the first argument alone, and pointers to sized
    // types are passed alike, so the function is called as it was written to be.
    unsafe {
        core::mem::transmute::<
            unsafe extern "C" fn(*const z_loaned_query_t, *mut c_void),
            wz_capi_port::CCall,
        >(call)
    }
}

/// A C queryable's closure as the engine's row holds it, as a subscriber's is
/// ([`crate::pubsub::subscriber_sink`]): its C function, context and drop, with the query
/// marshal, `session`, the queryable's session held weakly for a query its callback keeps
/// past the call ([`Deferred`]), and for a background queryable `then`, the hold of its session's
/// count, let go of after the C drop, so the session's close waits for the closure as pico's does
/// (`_z_sync_group_wait`). Nothing of it lies in the queryable's place, which goes back with its
/// handle.
pub(crate) fn queryable_sink(
    closure: CQueryClosure,
    session: EngineHandle,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Queryable {
    let (context, call, drop) = closure.into_c_parts();
    // SAFETY: `marshal_query` calls the closure's own C function with its own context, which a C
    // query closure admits from any thread and from inside itself (`CQueryClosure` is `Sync` for
    // this plane); the row runs the drop once, after the last call, lets `then` go after it, and
    // the session last.
    unsafe { held_queryable(call.map(erase_query_call), context, drop, then, session) }
}

/// Hand `query` with `row` to a C queryable's closure: the function its row holds, erased, called
/// with `context` and the borrowed `z_loaned_query_t` it reads for the length of the call, each
/// reply it asks for and an escape it asks for made by `row` on `session`, the queryable's
/// session for a query the callback keeps.
///
/// The marshal (and so the borrowed keyexpr / payload) is valid only for the duration of that
/// call — pico's contract, which is why the C side must copy anything it keeps.
///
/// # Safety
/// `call` is a query callback `erase_query_call` erased, `context` its closure's context, and
/// the call may be made from here, now.
pub(crate) unsafe fn marshal_query(
    call: wz_capi_port::CCall,
    context: *mut c_void,
    query: &impl ShownQuery,
    row: QueryRow,
    session: &EngineHandle,
) {
    // Never dropped: every part of a borrowed marshal is lent, so its drop would let go of nothing.
    let mut marshal = core::mem::MaybeUninit::<QueryMarshal>::uninit();
    // SAFETY: the place is this frame's and holds none; the marshal is read no later than this
    // call's end, inside the borrow of `query`.
    unsafe {
        QueryMarshal::write_for_call(marshal.as_mut_ptr(), query, session, row);
    }
    let mut cell = crate::abi::Cell::lending(marshal.as_ptr());
    // SAFETY: the caller's; the marshal outlives the call, and the borrowed query is valid only
    // for its length (pico's contract). A take empties the cell, so the pointer is its mutable one.
    unsafe {
        crate::ffi::InCallback::call(
            call,
            core::ptr::from_mut(&mut cell).cast_const().cast::<c_void>(),
            context,
        );
    }
}

/// A C queryable closure's parts as the cooperative engine's row holds them, with its session:
/// this ABI's own queryable callback.
///
/// # Safety
/// [`crate::callbacks::PicoQueryable::c`]'s.
#[inline(always)]
unsafe fn held_queryable(
    call: Option<wz_capi_port::CCall>,
    context: *mut c_void,
    drop: Option<wz_capi_port::CDrop>,
    then: Option<wz_capi_port::LetGo>,
    session: EngineHandle,
) -> crate::session::Queryable {
    // SAFETY: the caller's.
    unsafe { crate::callbacks::PicoQueryable::c(call, context, drop, then, session) }
}

/// A Rust closure the library answers queries with itself, as a row of the session holds it: the
/// admin space's.
#[cfg(feature = "admin-space")]
pub(crate) fn shared_queryable(
    call: impl Fn(&QueryRef<'_>, QueryRow, wz_capi_port::QblId) + Send + Sync + 'static,
) -> crate::session::Queryable {
    {
        crate::callbacks::PicoQueryable::shared(call)
    }
}

/// Release a [`QueryMarshal`] in its place.
///
/// Dropping it drops its keep of the query ([`Deferred`]), which is what emits the
/// `ResponseFinal` — pico's `_z_query_clear` contract.
///
/// # Safety
/// `handle` must be a live `QueryMarshal` handle.
unsafe fn free_query_marshal(handle: *mut c_void) {
    let marshal = handle.cast::<QueryMarshal>();
    // A kept query another owned one still holds stays where it lies.
    if let Some(deferred) = (*marshal).deferred() {
        if !deferred.let_go_once() {
            return;
        }
    }
    crate::object_slot::release(marshal);
}

/// Escape the query the loaned cell `src` names into an owned one bound to a deferred responder,
/// and write at `dst` the owned cell that names it.
///
/// # Safety
/// `dst` is a nulled owned query; `src` a query's cell whose handle is not null, which every
/// caller has checked, so it is read without a check of its own.
unsafe fn keep_query(dst: *mut u8, src: *const c_void, into: crate::bytes::LayIn<'_>) -> ZResult {
    match clone_query_marshal(src.cast::<*const QueryMarshal>().read(), into) {
        Ok(kept) => {
            dst.cast::<*mut c_void>().write(kept);
            crate::result::Z_OK
        }
        Err(code) => code,
    }
}

/// How the query cell `cell` holds the query it names: an owned query's is one of the owners of
/// its kept query, and a callback's lends what the engine lends.
///
/// # Safety
/// `cell` is a query's cell whose handle is not null.
unsafe fn query_holding(cell: *const c_void) -> crate::abi::Holding {
    match query_marshal(cell.cast()) {
        Some(marshal) if marshal.deferred().is_some() => crate::abi::Holding::Owns,
        _ => crate::abi::Holding::Lends,
    }
}

/// The kept query of the query `marshal`: one count more of a query kept already, the same object,
/// and of a callback's query an escaped copy in a place of its own.
///
/// # Safety
/// `at` is a live `QueryMarshal`'s handle, as the cell that names it holds it.
unsafe fn clone_query_marshal(
    at: *const QueryMarshal,
    into: crate::bytes::LayIn<'_>,
) -> Result<*mut c_void, ZResult> {
    // SAFETY: the caller's.
    let marshal = unsafe { &*at };
    // A query kept already is the one object every clone of it holds: one count more of it.
    if let Some(deferred) = marshal.deferred() {
        deferred.hold_once_more()?;
        // The handle as the cell holds it, not one made of the borrow above: the last owner drops
        // the marshal through it.
        return Ok(at.cast_mut().cast::<c_void>());
    }
    // Only a marshal the DISPATCH built is escaped by a copy: the session it must reply through,
    // held weakly by the copy, and the call the keep is taken through both come from there. A
    // marshal with neither is one this crate built outside a dispatch (a unit-test fixture), and
    // escaping it would produce an owned query with no way to answer, reported as a failure rather
    // than silently handed back.
    let Some(call) = marshal.route() else {
        return Err(crate::result::Z_ERR_GENERIC);
    };
    // The place is taken before the copies and the hold, so a full pool refuses the escape and
    // holds nothing open.
    let Some(slot) = crate::object_slot::Slot::take(crate::object_slot::Kind::Query) else {
        return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    };
    // The copies are made before the hold, so no room for them holds nothing open; a refused hold
    // lets the copies go with the place, at the one refusal below.
    let escaped = match marshal.escaped_parts(into) {
        Ok(parts) => keep_escaped(call).map(|held| (held, parts)),
        Err(no_room) => Err(crate::bytes::no_room_code(no_room)),
    };
    let (held, parts) = escaped?;
    // SAFETY: the copy writes a whole `QueryMarshal` at the slot's place, bound there.
    let owned = unsafe { slot.fill_in_place(|at| marshal.write_kept(at, held, parts)) };
    Ok(owned.cast::<c_void>())
}

/// The hold of the call's query an escaped copy keeps, taken by the row of `call` inside the C
/// callback, the copy holding its session weakly. R2953: the hold is taken HERE, inside the
/// callback, the handler job every terminator job of its drain batch runs after, which is what
/// makes the hold visible to the job it must suppress; one hold per escape.
fn keep_escaped(call: &Route) -> Result<Deferred, ZResult> {
    kept_row(call.keep()).map(|row| Deferred::kept(Route { row, ..*call }))
}

/// What an escape answers for the keep its call's row made: the row of the keep, or the code of
/// its refusal. A keep the session has no row for is pico's failed allocation of the copy, and a
/// query the engine cannot keep is not escaped.
fn kept_row(kept: Result<Option<QueryRow>, Refusal>) -> Result<QueryRow, ZResult> {
    match kept {
        Ok(Some(row)) => Ok(row),
        Ok(None) => Err(crate::result::Z_ERR_GENERIC),
        Err(Refusal::Closed) => Err(Z_ERR_SESSION_CLOSED),
        Err(_) => Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY),
    }
}

crate::abi::impl_boxed_element!(
    z_owned_query_t,
    z_moved_query_t,
    z_loaned_query_t,
    (),
    16,
    free_query_marshal,
    keep_query,
    query_holding,
    crate::handlers::ChannelElement::Query,
    z_internal_query_null,
    z_internal_query_check,
    z_query_loan,
    z_query_loan_mut,
    z_query_move,
    z_query_take,
    z_query_drop,
    z_query_take_from_loaned
);

// --- queryable options -----------------------------------------------------

/// Queryable options (pico `z_queryable_options_t`).
///
/// `{ bool complete; }` — the `allowed_origin` field exists only under
/// `Z_FEATURE_LOCAL_QUERYABLE`, which pico defaults to **0**
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @
/// `set(Z_FEATURE_LOCAL_QUERYABLE 0 CACHE STRING "Toggle local queriables")`), so the default-config layout is this
/// one. Mirroring pico's api.c feature gates rather than its header is the rule
/// here: the header declares fields/ops unconditionally, the gates decide what a
/// default build actually has.
///
/// With `locality-options-query` the struct gains `allowed_origin` after `complete`
/// (`#if Z_FEATURE_LOCAL_QUERYABLE == 1` upstream), 8 B with its alignment.
#[repr(C)]
pub struct z_queryable_options_t {
    pub complete: bool,
    #[cfg(feature = "locality-options-query")]
    pub allowed_origin: crate::locality::z_locality_t,
}

crate::locality::locality_option_field!(
    z_queryable_options_t,
    allowed_origin,
    "locality-options-query",
    "local-queryable"
);

/// The defaults [`z_queryable_options_default`] writes: not complete, and with
/// `locality-options-query` an `allowed_origin` of `Z_LOCALITY_ANY`.
const QUERYABLE_DEFAULTS: Defaults = defaults!(
    z_queryable_options_t,
    &[
        #[cfg(feature = "locality-options-query")]
        preset!(
            z_queryable_options_t,
            allowed_origin: crate::locality::z_locality_t = crate::locality::Z_LOCALITY_ANY
        ),
    ]
);

/// Fill default queryable options (pico `z_queryable_options_default`):
/// `complete = false`, the incomplete default, and with `locality-options-query` an
/// `allowed_origin` of `Z_LOCALITY_ANY`.
#[no_mangle]
pub unsafe extern "C" fn z_queryable_options_default(options: *mut z_queryable_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), QUERYABLE_DEFAULTS) };
}

/// Reply options (pico `z_query_reply_options_t`, `api/types.h:327-337`).
/// `congestion_control` / `priority` are carried for layout only — pico
/// documents both "Deprecated: ignored, taken from query" (`api/types.h:318-321`).
///
/// R311y562 — `encoding` and `timestamp` are TYPED and READ now, and
/// `source_info` exists at all. All three were carried as opaque `*mut c_void`
/// (source_info was simply absent) with two stated reasons, and BOTH had
/// expired: the encoding said "no exported `z_encoding_*` to build one with"
/// while [`crate::encoding::z_encoding_from_str`] and its family have been
/// exported since R311y529, and the timestamp said "the timestamp family is a
/// follow-up round" while `z_timestamp_t` / `z_timestamp_new` landed at
/// R311y557. This is the same class R311y561 named — a residual is a claim with
/// a date on it — recurring in the file next door.
#[repr(C)]
pub struct z_query_reply_options_t {
    /// `z_moved_encoding_t*` — the value encoding, CONSUMED (pico
    /// `z_encoding_drop(opts.encoding)`, `src/api/api.c:2152`).
    pub encoding: *mut crate::encoding::z_moved_encoding_t,
    pub congestion_control: z_congestion_control_t,
    pub priority: z_priority_t,
    /// `z_timestamp_t*` — borrowed, not moved: pico reads through it into
    /// `_z_send_reply` and never drops it.
    pub timestamp: *mut crate::pubsub::z_timestamp_t,
    pub is_express: bool,
    pub attachment: *mut z_moved_bytes_t,
    /// `z_source_info_t*` — the `(zid, eid, sn)` the reply is stamped with.
    /// Unstable-gated upstream (`#ifdef Z_FEATURE_UNSTABLE_API`), and here with
    /// `unstable-api` (so is `z_put_options_t`'s).
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut crate::pubsub::z_source_info_t,
}

/// The upstream layout this struct must match, measured against the vendored
/// header with `Z_FEATURE_UNSTABLE_API` on: 48 B, `source_info` last at
/// offset 40; without it, 40 B and 32 B for the two reply structs.
///
/// R311y562 — the FIRST ABI layout guard on this crate's reply options. Adding
/// `source_info` moves this struct from 40 B to 48 B, and nothing else in the
/// tree would have caught getting that wrong: a C caller passing the upstream
/// struct into a wz build with a short one writes past the end of wz's view and
/// reads garbage for every field after the mismatch, silently.
///
/// The numbers are the LP64 header's (the crate root says how a 32-bit image is pinned).
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::size_of::<z_query_reply_err_options_t>() == 8);
    // By OFFSET, not only by size — see `crate::get::z_get_options_t`, where the
    // same feature-conditional tail displaced a field and a size check would
    // have read that as a harmless omission. Here the unstable field IS last,
    // so nothing moves; pinning it anyway is what keeps that a measured fact
    // rather than an assumption about upstream's field order, which is exactly
    // what was wrong next door.
    assert!(core::mem::offset_of!(z_query_reply_options_t, timestamp) == 16);
    assert!(core::mem::offset_of!(z_query_reply_options_t, attachment) == 32);
    assert!(core::mem::offset_of!(z_query_reply_del_options_t, timestamp) == 8);
    assert!(core::mem::offset_of!(z_query_reply_del_options_t, attachment) == 24);
};

#[cfg(all(feature = "unstable-api", target_pointer_width = "64"))]
const _: () = {
    assert!(core::mem::size_of::<z_query_reply_options_t>() == 48);
    assert!(core::mem::size_of::<z_query_reply_del_options_t>() == 40);
    assert!(core::mem::offset_of!(z_query_reply_options_t, source_info) == 40);
    assert!(core::mem::offset_of!(z_query_reply_del_options_t, source_info) == 32);
};

#[cfg(all(not(feature = "unstable-api"), target_pointer_width = "64"))]
const _: () = {
    assert!(core::mem::size_of::<z_query_reply_options_t>() == 40);
    assert!(core::mem::size_of::<z_query_reply_del_options_t>() == 32);
};

/// What `z_query_reply_options_t` sends beside a Put reply ([`SendFacts`]): no levels, which a reply
/// takes from the query it answers but for its express bit.
static REPLY_SEND: SendFacts = SendFacts {
    encoding: Some(field_at!(
        z_query_reply_options_t,
        encoding: *mut crate::encoding::z_moved_encoding_t
    )),
    attachment: Some(field_at!(z_query_reply_options_t, attachment: *mut z_moved_bytes_t)),
    timestamp: Some(field_at!(
        z_query_reply_options_t,
        timestamp: *mut crate::pubsub::z_timestamp_t
    )),
    #[cfg(feature = "unstable-api")]
    source_info: Some(field_at!(
        z_query_reply_options_t,
        source_info: *mut crate::pubsub::z_source_info_t
    )),
    #[cfg(not(feature = "unstable-api"))]
    source_info: None,
    is_express: Some(field_at!(z_query_reply_options_t, is_express: bool)),
    levels: None,
};

/// The defaults [`z_query_reply_options_default`] writes: the levels pico writes and ignores
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `void z_query_reply_options_default(z_query_reply_options_t *options) {`), the rest null and
/// `false`.
const REPLY_DEFAULTS: Defaults = defaults!(
    z_query_reply_options_t,
    &[
        preset!(z_query_reply_options_t, priority: z_priority_t = crate::qos::Z_PRIORITY_DEFAULT),
        preset!(
            z_query_reply_options_t,
            congestion_control: z_congestion_control_t = crate::qos::Z_CONGESTION_CONTROL_BLOCK
        ),
    ]
);

/// Fill default reply options (pico `z_query_reply_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_options_default(options: *mut z_query_reply_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), REPLY_DEFAULTS) };
}

/// Del-reply options (pico `z_query_reply_del_options_t`,
/// `api/types.h:352-361`) — the reply options without the encoding (a Del
/// carries no payload to encode).
///
/// The `attachment` goes out with the Del, whose body has a field for it
/// (`commons/zenoh-protocol/src/zenoh/del.rs` @ `pub ext_attachment: Option<ext::AttachmentType>,`).
/// zenoh-pico takes the value and writes nothing, the cell `z_query_reply_del 0 scene-attachment`
/// (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `bool has_attachment = pshb->_is_put`).
#[repr(C)]
pub struct z_query_reply_del_options_t {
    pub congestion_control: z_congestion_control_t,
    pub priority: z_priority_t,
    /// `z_timestamp_t*` — READ (R311y562). A Del body DOES carry a timestamp:
    /// `_z_push_body_encode` sets `_Z_FLAG_Z_D_T` on the Del arm exactly as it
    /// sets `_Z_FLAG_Z_P_T` on the Put arm (`message.c:269-281`).
    pub timestamp: *mut crate::pubsub::z_timestamp_t,
    pub is_express: bool,
    pub attachment: *mut z_moved_bytes_t,
    /// `z_source_info_t*` — READ (R311y562). `has_source_info` is computed off
    /// the shared push-body `_commons`, BEFORE the `_is_put` split
    /// (`message.c:259-261`), so a Del reply carries its source identity.
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut crate::pubsub::z_source_info_t,
}

/// What `z_query_reply_del_options_t` sends beside a Del reply ([`SendFacts`]).
static REPLY_DEL_SEND: SendFacts = SendFacts {
    encoding: None,
    attachment: Some(field_at!(z_query_reply_del_options_t, attachment: *mut z_moved_bytes_t)),
    timestamp: Some(field_at!(
        z_query_reply_del_options_t,
        timestamp: *mut crate::pubsub::z_timestamp_t
    )),
    #[cfg(feature = "unstable-api")]
    source_info: Some(field_at!(
        z_query_reply_del_options_t,
        source_info: *mut crate::pubsub::z_source_info_t
    )),
    #[cfg(not(feature = "unstable-api"))]
    source_info: None,
    is_express: Some(field_at!(z_query_reply_del_options_t, is_express: bool)),
    levels: None,
};

/// The defaults [`z_query_reply_del_options_default`] writes: the levels pico writes and ignores,
/// as a Put reply's, the rest null and `false`.
const REPLY_DEL_DEFAULTS: Defaults = defaults!(
    z_query_reply_del_options_t,
    &[
        preset!(z_query_reply_del_options_t, priority: z_priority_t = crate::qos::Z_PRIORITY_DEFAULT),
        preset!(
            z_query_reply_del_options_t,
            congestion_control: z_congestion_control_t = crate::qos::Z_CONGESTION_CONTROL_BLOCK
        ),
    ]
);

/// Fill default del-reply options (pico `z_query_reply_del_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_del_options_default(
    options: *mut z_query_reply_del_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), REPLY_DEL_DEFAULTS) };
}

/// Err-reply options (pico `z_query_reply_err_options_t`) — `{ encoding }`.
#[repr(C)]
pub struct z_query_reply_err_options_t {
    /// `z_moved_encoding_t*` — opaque; see [`z_query_reply_options_t::encoding`].
    pub encoding: *mut c_void,
}

/// What `z_query_reply_err_options_t` sends beside an Err reply ([`SendFacts`]): its encoding alone.
static REPLY_ERR_SEND: SendFacts = SendFacts {
    encoding: Some(field_at!(z_query_reply_err_options_t, encoding: *mut c_void)),
    attachment: None,
    timestamp: None,
    source_info: None,
    is_express: None,
    levels: None,
};

/// The defaults [`z_query_reply_err_options_default`] writes: a null encoding.
const REPLY_ERR_DEFAULTS: Defaults = defaults!(z_query_reply_err_options_t);

/// Fill default err-reply options (pico `z_query_reply_err_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_err_options_default(
    options: *mut z_query_reply_err_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), REPLY_ERR_DEFAULTS) };
}

// --- queryable handle ------------------------------------------------------

// A queryable's handle is the entity's ([`crate::entity_handle::EntityHandle`]): its session's
// engine and its row, whose record keeps its key and its entity id and holds the declaration pico
// makes for the key's non-wild prefix, and keeps the loan of that key in its own words. Its C
// closure lies in the row ([`queryable_sink`]).

/// Owned queryable (pico `z_owned_queryable_t`): the entity's handle, in the block pico's layout
/// pads to four words.
#[repr(C)]
pub struct z_owned_queryable_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Loaned queryable (pico `z_loaned_queryable_t`).
#[repr(C)]
pub struct z_loaned_queryable_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Moved queryable (pico `z_moved_queryable_t`).
#[repr(C)]
pub struct z_moved_queryable_t {
    pub(crate) _this: z_owned_queryable_t,
}

impl z_owned_queryable_t {
    #[cfg(all(test, feature = "peer", feature = "link-tcp"))]
    #[inline]
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }
}

// Let go of as every entity is (`crate::entity_handle::release_entity_handle`): its row is
// retracted, which returns once the row's callback has been let go of after its last call, unless
// made from inside a callback of this session.
impl_handle_ownership7!(
    z_owned_queryable_t,
    z_loaned_queryable_t,
    z_moved_queryable_t,
    entity,
    z_internal_queryable_null,
    z_internal_queryable_check,
    z_queryable_loan,
    z_queryable_loan_mut,
    z_queryable_move,
    z_queryable_take,
    z_queryable_drop
);

// --- declare / undeclare ---------------------------------------------------

/// The queryable's order: the moved query closure adopted into the row's sink (`queryable_sink`),
/// with the session held weakly for a query its callback keeps and a background queryable's
/// session hold let go of after the closure, and whether it answers completely and whose queries
/// it answers, from the options.
///
/// R311y554 — `allowed_origin` is the caller's with `locality-options-query`. Without it
/// `z_queryable_options_t` carries no `allowed_origin` field, as `Z_FEATURE_LOCAL_QUERYABLE`
/// defaults to 0 upstream, and the origin is `Locality::Remote` where the build has no
/// `local-queryable`, as a default pico build has no local queryable at all, and `Locality::Any`
/// where it has, the session's policy deciding.
///
/// # Safety
/// `callback` is a valid moved query closure; `options` null or a queryable's options.
pub(crate) unsafe fn queryable_order<'p>(
    callback: *mut c_void,
    options: *const c_void,
    engine: &crate::session::EngineHold,
    then: Option<wz_capi_port::LetGo>,
    place: crate::door::OrderPlace<'p>,
) -> Result<crate::door::OrderWritten<'p>, crate::locality::FieldRefusal> {
    // SAFETY: the caller's: a valid moved query closure, nulled once adopted, as pico nulls it.
    let closure = unsafe {
        let owned = &mut (*callback.cast::<z_moved_closure_query_t>())._this;
        let closure = CQueryClosure::uncounted(owned.context, owned.call, owned.drop);
        *owned = z_owned_closure_query_t::null_value();
        closure
    };
    // SAFETY: the caller's: null or a queryable's options.
    let (complete, allowed_origin) = unsafe { queryable_asks(options.cast()) }?;
    Ok(place.write(Some(crate::session::Order::queryable(
        allowed_origin,
        complete,
        false,
        queryable_sink(closure, crate::session::EngineHold::downgrade(engine), then),
    ))))
}

/// What a queryable's options ask for: whether it answers completely, and whose queries it
/// answers, `Z_EINVAL` for an origin the enum does not name. NULL options ask for what
/// `z_queryable_options_default` writes. Typed, so the reads are of the options type and not of
/// the type-erased order's pointer.
///
/// # Safety
/// `options` null or a queryable's options.
unsafe fn queryable_asks(
    options: *const z_queryable_options_t,
) -> Result<(bool, wz_session_core::locality::Locality), crate::locality::FieldRefusal> {
    if options.is_null() {
        Ok((false, crate::locality::default_locality!("local-queryable")))
    } else {
        Ok(((*options).complete, (*options).allowed_origin()?))
    }
}

/// A queryable's facts, for the C doors and for a composite whose answerer is its own (an
/// advanced publisher's cache, the admin space): what reaches a peer is decided here once, and the
/// sink is the only thing that differs.
///
/// R2959 — pico declares the queryable's NON-WILD PREFIX and announces the queryable ON that
/// declaration, the wild tail as suffix (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(&q._key, _Z_RC_IN_VAL(zn));`) —
/// unlike the subscriber, which announces on the caller's key. Measured: `DeclKexpr =
/// demo/kd/qbl` then `DeclQueryable on K + "/*/x"`. A peer or router-hat session retracts the
/// queryable naming its key (`_z_undeclare_queryable`), the announced one.
pub(crate) const QUERYABLE_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    keyed: crate::door::KeyedKind::Queryable,
    retraction: crate::door::Retraction::ByRole,
    door: crate::refusal::Door::Entity,
    encoding_at: None,
};

/// A queryable's order, handed by its doors beside their rows.
pub(crate) const QUERYABLE_MOVES: crate::door::Moves =
    crate::door::Moves::Listener(queryable_order);

/// A pico queryable with no C handle around it, for a composite that answers with something other
/// than a C closure (an advanced publisher's cache, the admin space). The session's record of the
/// queryable keeps its key. It names no engine: its owner keeps the session it was declared on and
/// retracts it there ([`Self::retract`]).
#[cfg(any(feature = "advanced", feature = "admin-space"))]
pub(crate) struct PlainQueryable {
    row: wz_capi_port::EntityRow,
}

#[cfg(any(feature = "advanced", feature = "admin-space"))]
impl PlainQueryable {
    /// Declare a queryable on `keyexpr` answered by `sink`, on the links of `links` (`Any` for
    /// none).
    #[cfg(feature = "admin-space")]
    pub(crate) fn declare(
        session: crate::write_filter::PicoSession<'_>,
        keyexpr: &str,
        sink: crate::session::Queryable,
        links: wz_session_core::link_restriction::EntityLinks,
    ) -> Result<Self, ZResult> {
        Self::declare_as(session, keyexpr, false, sink, links)
    }

    /// Declare the queryable of a history cache on `keyexpr`, answered by `sink` and incomplete,
    /// on the links of `links`: it takes a row the session's open kept for caches while the
    /// session's share of them has one (`MAX_HISTORY_QUERYABLES`).
    #[cfg(feature = "advanced")]
    pub(crate) fn declare_cache(
        session: crate::write_filter::PicoSession<'_>,
        keyexpr: &str,
        sink: crate::session::Queryable,
        links: wz_session_core::link_restriction::EntityLinks,
    ) -> Result<Self, ZResult> {
        Self::declare_as(session, keyexpr, true, sink, links)
    }

    /// Declare an incomplete queryable on `keyexpr` answered by `sink` on the links of `links`, a
    /// history cache's with `history`, whose key its publisher made of its own.
    fn declare_as(
        session: crate::write_filter::PicoSession<'_>,
        keyexpr: &str,
        history: bool,
        sink: crate::session::Queryable,
        links: wz_session_core::link_restriction::EntityLinks,
    ) -> Result<Self, ZResult> {
        // Declared as pico declares its own (`z_declare_queryable` with NULL options):
        // the default origin.
        let (row, _) = crate::door::declare_part(
            &QUERYABLE_FACTS,
            crate::door::PartsOf {
                derived: history,
                ..session.parts()
            },
            keyexpr,
            None,
            crate::session::RowAsk::Listener(&mut Some(crate::session::Order::queryable(
                crate::locality::default_locality!("local-queryable"),
                false,
                history,
                sink,
            ))),
            links,
        )?;
        Ok(Self { row })
    }

    /// The queryable's row: the one an advanced publisher's gate names its cache by
    /// (`link-history-gate`), and for a test that reads the set it was declared on.
    #[cfg(any(
        feature = "link-history-gate",
        all(
            test,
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
        )
    ))]
    pub(crate) fn row(&self) -> wz_capi_port::EntityRow {
        self.row
    }

    /// Retract the queryable from `engine`, the session it was declared on: once, by its owner,
    /// which lets go of it with this.
    pub(crate) fn retract(self, engine: &crate::session::Engine) {
        wz_capi_port::SessionApi::undeclare_entity(engine, self.row);
    }
}

/// Declare a queryable (pico `z_declare_queryable`). Consumes the moved
/// closure. A row of the one declaration body (`crate::door::declare`): the session is read
/// and the key judged before the queryable's place is taken.
#[no_mangle]
pub unsafe extern "C" fn z_declare_queryable(
    zs: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
) -> ZResult {
    // With the doors that state a set, this door is theirs stating none: one body for both.
    #[cfg(feature = "switch-doors")]
    {
        // SAFETY: the caller's; null options state no set.
        unsafe {
            crate::link_sets::queryable_on(
                zs,
                queryable,
                keyexpr,
                callback,
                options,
                core::ptr::null(),
            )
        }
    }
    #[cfg(not(feature = "switch-doors"))]
    {
        crate::ffi::guarded(|| {
            crate::door::declare(
                &QUERYABLE,
                QUERYABLE_MOVES,
                zs,
                queryable.cast(),
                keyexpr,
                callback.cast(),
                options.cast(),
            )
        })
    }
}

/// Declare a background queryable (pico `z_declare_background_queryable`): the
/// declaration lives until the session is closed or dropped, with no handle
/// handed back.
///
/// The declaration is simply never retracted by a handle drop — the engine
/// holds it (and so the C closure) until the session is closed or dropped,
/// which is exactly pico's "until the corresponding session is closed or
/// dropped" contract. Its closure lies in its row, as a queryable's with a
/// handle does, and holds the session's count open until the row lets it go, so
/// the close waits for it.
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_queryable(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
) -> ZResult {
    z_declare_queryable(zs, core::ptr::null_mut(), keyexpr, callback, options)
}

/// The queryable door's row. A null block asks for the background form, as zenoh-pico reads it
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (queryable != NULL) {`): no handle undeclares it, and
/// the row keeps the closure until the session's close lets it go.
pub(crate) static QUERYABLE: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_queryable_t>(),
    declare: crate::door::Declare::Entity(QUERYABLE_FACTS),
    needs_block: false,
};

/// A history cache's queryable declared through the queryable door (a replay publisher's): the
/// door's facts, its order marked a cache's, so it takes a row the session's open kept for caches
/// while the session's share of them has one (`MAX_HISTORY_QUERYABLES`).
#[cfg(feature = "replay-cache")]
pub(crate) const HISTORY_QUERYABLE_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    keyed: crate::door::KeyedKind::Queryable,
    retraction: crate::door::Retraction::ByRole,
    door: crate::refusal::Door::Entity,
    encoding_at: None,
};

/// A history cache's queryable's order, handed by its door beside its row.
#[cfg(feature = "replay-cache")]
pub(crate) const HISTORY_QUERYABLE_MOVES: crate::door::Moves =
    crate::door::Moves::Listener(history_queryable_order);

/// [`queryable_order`] of a history cache's queryable.
///
/// # Safety
/// [`queryable_order`]'s.
#[cfg(feature = "replay-cache")]
pub(crate) unsafe fn history_queryable_order<'p>(
    callback: *mut c_void,
    options: *const c_void,
    engine: &crate::session::EngineHold,
    then: Option<wz_capi_port::LetGo>,
    place: crate::door::OrderPlace<'p>,
) -> Result<crate::door::OrderWritten<'p>, crate::locality::FieldRefusal> {
    // SAFETY: the caller's, which are `queryable_order`'s.
    let mut order = unsafe { queryable_order(callback, options, engine, then, place) }?;
    if let Some(asked) = order.take() {
        *order = Some(asked.history_cache());
    }
    Ok(order)
}

/// The row of the door a history cache's queryable is declared by.
#[cfg(feature = "replay-cache")]
pub(crate) static HISTORY_QUERYABLE: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_queryable_t>(),
    declare: crate::door::Declare::Entity(HISTORY_QUERYABLE_FACTS),
    needs_block: true,
};

/// Declare a history cache's queryable (a replay publisher's) as `z_declare_queryable` declares
/// one, its row one the session's open kept for caches while the session's share of them has one:
/// the core's half of `zext_interface_declare_history_queryable`, which the replay doors call in
/// either form of the library. In a core built apart from them the doors are not compiled, and the
/// interface's export is what reaches this.
///
/// # Safety
/// `z_declare_queryable`'s.
#[cfg(feature = "replay-cache")]
pub(crate) unsafe fn declare_history_queryable(
    zs: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
) -> ZResult {
    crate::door::declare(
        &HISTORY_QUERYABLE,
        HISTORY_QUERYABLE_MOVES,
        zs,
        queryable.cast(),
        keyexpr,
        callback.cast(),
        options.cast(),
    )
}

crate::abi::retire_doors! {
    /// Undeclare a queryable (pico `z_undeclare_queryable`): its drop, which retracts it (undeclared
    /// on the wire) and lets the callback go (the C `drop(context)`).
    z_undeclare_queryable(z_moved_queryable_t => z_owned_queryable_t) -> ZResult;
}

/// Borrow a queryable's keyexpr (pico `z_queryable_keyexpr`).
#[no_mangle]
pub unsafe extern "C" fn z_queryable_keyexpr(
    queryable: *const z_loaned_queryable_t,
) -> *const z_loaned_keyexpr_t {
    match crate::entity_handle::entity_of(queryable.cast()) {
        Some(handle) => handle.key_loan(),
        None => core::ptr::null(),
    }
}

// --- z_query_reply family --------------------------------------------------

/// Reply to a query (pico `z_query_reply`). Consumes the moved payload AND the
/// moved `options->attachment`.
///
/// Enforces zenoh's `reply ⊆ query` contract as pico does, by the verdict of the session's
/// responder, which reads the query's acceptance in zenoh-pico's dialect (`reply_code`). The
/// reply goes to the query's responder as it is asked for (see the module doc).
///
/// Inside the callback, on the thread that reads the session's links, a reply its link has no
/// room for is held for that link, the query's Final after it, and the queries the link sends
/// until it left are read and kept, each handed once the link owes nothing. The session holds at
/// most eight such replies, or `MAX_PENDING_REPLIES` where that is fewer, together the bytes of
/// one reply of `MAX_REPLY_PAYLOAD_BYTES`: one past them waits in this call, as a blocking message
/// does whatever congestion control the get stated, for as long as the peer takes what it is sent, and
/// is answered `_Z_ERR_TRANSPORT_TX_FAILED`, not sent, once it took nothing for the time a send waits
/// before it closes; the next ones to that peer are answered so at once until it takes more. The
/// session's other links are read meanwhile, by this call itself where the build has no thread of its
/// own. It is answered so at once, with no wait, where the `callback-reply-waits` policy is off, and in
/// a step the program makes (`zext_session_step`): to answer more there, keep the query
/// (`z_query_clone`) and reply outside the callback.
///
/// R311y562 — of `options`, `attachment`, `encoding`, `timestamp` AND
/// `source_info` are all honoured now. `congestion_control` / `priority` are
/// documented ignored by pico itself: a reply takes both from the query.
/// `is_express` is READ, and it is the reply's express bit: pico builds the
/// reply's QoS from it and the query's congestion control and priority
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_n_qos_create(is_express,`).
/// It stood here as a NAMED DIVERGENCE ("wz's `ReplyOut` has no express arm on
/// any reply form"), which stopped being true when an answer's own QoS
/// ([`AnswerParts::qos`](wz_session_core::query_sink::AnswerParts::qos)) landed
/// for the advanced cache's replies, and nothing struck the sentence.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply(
    query: *const z_loaned_query_t,
    keyexpr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *const z_query_reply_options_t,
) -> ZResult {
    send_reply(
        ReplyKind::Put,
        query,
        keyexpr,
        payload,
        options.cast(),
        &REPLY_SEND,
    )
}

/// Reply to a query with a Del (pico `z_query_reply_del`). Consumes the moved
/// `options->attachment`.
///
/// Takes an arbitrary reply keyexpr, as pico's does, and enforces the same
/// `reply ⊆ query` rule as [`z_query_reply`]. An earlier cut of this round
/// accepted only a keyexpr STRING-EQUAL to the query's and rejected the rest as
/// a "named divergence" — that was wrong twice over: string equality against a
/// query key that is routinely a PATTERN rejects the ordinary wildcard case, and
/// the seam it claimed to be blocked on ([`AnswerParts::keyed_del`](wz_session_core::query_sink::AnswerParts::keyed_del)) was a
/// ten-line addition to the Put arm's existing keyed family, not a missing
/// concept. It was a cost-deferral wearing a divergence's clothes; the seam is
/// now built, so there is nothing to diverge about.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_del(
    query: *const z_loaned_query_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *const z_query_reply_del_options_t,
) -> ZResult {
    send_reply(
        ReplyKind::Del,
        query,
        keyexpr,
        core::ptr::null_mut(),
        options.cast(),
        &REPLY_DEL_SEND,
    )
}

/// Reply to a query with an error (pico `z_query_reply_err`). Consumes the
/// moved payload and the options' moved encoding, which goes out with the error.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_err(
    query: *const z_loaned_query_t,
    payload: *mut z_moved_bytes_t,
    options: *const z_query_reply_err_options_t,
) -> ZResult {
    send_reply(
        ReplyKind::Err,
        query,
        core::ptr::null(),
        payload,
        options.cast(),
        &REPLY_ERR_SEND,
    )
}

/// The one body of the three reply doors, zenoh-pico's `_z_send_reply` and `_z_send_reply_err`,
/// over the reply's `kind`: what the door was moved is consumed first, its payload and what its
/// options moved in, read with the options' stamps and express bit through the door's row of
/// [`SendFacts`] ([`SendParts::of`]), so every refusal after has spent them (pico's "z_move
/// consumes on all paths"); a payload of more than one piece with no room for its join is refused. Then the query the reply answers, refused on a
/// closed session, the key a sample names judged against the query's, and the
/// reply written once as the answer the engine reads ([`door_answer`]) and handed to the
/// query's responder. An Err names no key (`keyexpr` is not read) and goes out under the
/// query's own. The options of a Put and of a Del may move an attachment in, which goes out with
/// either; an Err's hold none. Out of line so that no door holds a copy of it.
///
/// # Safety
/// `query` is null or a query this crate handed to a callback, or a copy of one, used by its
/// callback or by the holder of the copy; `keyexpr` is null or a live loaned keyexpr; `payload`
/// is null or a moved payload; `options` is null or the options struct `facts` was written for.
#[inline(never)]
unsafe fn send_reply(
    kind: ReplyKind,
    query: *const z_loaned_query_t,
    keyexpr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *const c_void,
    facts: &'static SendFacts,
) -> ZResult {
    guarded(|| {
        let payload = crate::bytes::take_moved_bytes(payload);
        let parts = SendParts::of(options, facts);
        // A payload or an attachment of more than one piece is joined as it is sent; with no room
        // for the join the reply is refused, every moved argument consumed all the same.
        let payload = match &payload {
            Ok(Some(payload)) => payload.flat().unwrap_or_default(),
            // A reply of no payload is one of no bytes, as zenoh-pico's is.
            Ok(None) => &[][..],
            Err(no_room) => return crate::bytes::no_room_code(*no_room),
        };
        let attachment = match parts.sent_attachment() {
            Ok(attachment) => attachment,
            Err(no_room) => return crate::bytes::no_room_code(no_room),
        };
        let Some(marshal) = query_marshal(query) else {
            return crate::abi::vacant_code(query, Z_EINVAL);
        };
        // pico refuses a reply on a closed session before reading anything else; what the door was
        // moved is consumed all the same, so none of it leaks.
        if marshal.session_closed() {
            return Z_ERR_SESSION_CLOSED;
        }
        // Whether the key is one the query accepts is the session's responder's to say, in the
        // dialect the pico ABI opens its sessions in ([`reply_code`]). A null key is refused (cell
        // `z_query_reply 2 null`) and not replaced by the query's own, which would hide the
        // caller's bug. A key of no text is one no query accepts (cell
        // `z_query_reply 2 loan-of-gravestone`).
        let key = if kind == ReplyKind::Err {
            None
        } else {
            match keyexpr_str(keyexpr) {
                Some(key) => Some(key),
                None => return crate::abi::vacant_code(keyexpr, Z_ERR_KEYEXPR_NOT_MATCH),
            }
        };
        // Held once, where the answer borrows it: a pair of it and the timestamp would be made
        // beside the two and taken apart.
        let source_info = parts.source_info();
        door_answer(
            kind,
            key.unwrap_or(""),
            payload,
            attachment,
            &parts,
            (parts.timestamp_lent(), source_info.as_ref(), marshal.qos),
            |answer| marshal.reply(answer),
        )
    })
}

/// Clone a query into an owned one (pico `z_query_clone`).
///
/// Routed through the SAME `clone_query_marshal` `z_query_take_from_loaned` uses, so the two
/// cannot diverge. A callback's query is copied once into a kept query, which holds the
/// `ResponseFinal` open; a kept query is cloned as zenoh-pico clones its `_z_query_rc_t`, one count
/// more of the same object, and its Final leaves when the last clone is dropped. A count at the most
/// it holds refuses the clone with `Z_ERR_OVERFLOW`.
///
/// A query is a handle and no value of its own, so a loan of none is refused with `Z_EINVAL`: zenoh-pico
/// refuses it too, by the code of a memory it was not short of.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a live loaned
/// query.
#[no_mangle]
pub unsafe extern "C" fn z_query_clone(
    dst: *mut z_owned_query_t,
    this_: *const z_loaned_query_t,
) -> ZResult {
    guarded(|| {
        let code = crate::abi::element_copy_into(
            dst.cast(),
            this_.cast(),
            <z_owned_query_t>::facts(),
            <z_owned_query_t>::KEEP_COPY,
        );
        // SAFETY: a copy answered `Z_OK` wrote the block at `dst`.
        if code == Z_OK && !unsafe { z_internal_query_check(dst) } {
            return Z_EINVAL;
        }
        code
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::abi::z_view_string_t;
    use crate::prelude::*;
    use crate::reply_keyexpr::parameters_has_anyke;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::query_sink::ReplyOut;

    /// A reply that went to nobody answers pico's transmit failure whatever refused it, and one
    /// keyed outside the query its key refusal. Turned red by one answered `Z_OK`, which tells the
    /// program of a reply nobody receives.
    #[test]
    fn a_reply_with_no_room_answers_the_transmit_failure() {
        use wz_session_core::query_sink::ReplyError;
        for failed in [
            ReplyError::NoRoom,
            ReplyError::Unwritable,
            ReplyError::PayloadTooLarge,
            ReplyError::StagingFull,
        ] {
            assert_eq!(reply_code(Err(failed)), Z_ERR_TRANSPORT_TX_FAILED);
        }
        assert_eq!(
            reply_code(Err(ReplyError::KeyExprNotMatch)),
            Z_ERR_KEYEXPR_NOT_MATCH
        );
        assert_eq!(
            reply_code(Err(ReplyError::NoQuery)),
            crate::result::Z_ERR_GENERIC
        );
        assert_eq!(
            reply_code(Err(ReplyError::SessionClosed)),
            Z_ERR_SESSION_CLOSED,
            "a reply the session's close overtook"
        );
        assert_eq!(reply_code(Ok(())), Z_OK);
    }

    /// A queryable's options are read for what they ask: NULL asks for the default (incomplete,
    /// the build's default origin), and a filled struct's `complete` and, with
    /// `locality-options-query`, its `allowed_origin` reach the order. Turned red by a
    /// `queryable_asks` that answers `false` for `complete` or ignores `allowed_origin`.
    #[test]
    fn a_queryables_options_are_read_for_what_they_ask() {
        // SAFETY: null options.
        let (complete, origin) = unsafe { queryable_asks(core::ptr::null()) }.expect("the default");
        assert!(!complete);
        assert_eq!(
            origin,
            crate::locality::default_locality!("local-queryable")
        );

        let options = z_queryable_options_t {
            complete: true,
            #[cfg(feature = "locality-options-query")]
            allowed_origin: crate::locality::Z_LOCALITY_SESSION_LOCAL,
        };
        // SAFETY: options of this frame.
        let (complete, origin) = unsafe { queryable_asks(&options) }.expect("named");
        assert!(complete, "the caller's complete flag is read");
        #[cfg(feature = "locality-options-query")]
        assert_eq!(
            origin,
            wz_session_core::locality::Locality::SessionLocal,
            "the caller's origin is read"
        );
        #[cfg(not(feature = "locality-options-query"))]
        assert_eq!(
            origin,
            crate::locality::default_locality!("local-queryable"),
            "without the field, the origin of every queryable of the build"
        );
    }

    /// A query carrying a value payload + an attachment.
    struct FakeQuery {
        keyexpr: String,
        payload: Vec<u8>,
        attachment: Vec<u8>,
    }

    impl FakeQuery {
        fn record(&self) -> QueryRef<'_> {
            QueryRef {
                attachment: Some(&self.attachment),
                payload: Some(&self.payload),
                ..QueryRef::new(7, &self.keyexpr, wz_session_core::sample::QosLevel::DEFAULT)
            }
        }
    }

    /// Hand `call` the loan of a query built outside a dispatch, which no session answers.
    #[cfg(feature = "replay-cache")]
    pub(crate) fn with_a_query_no_session_answers(call: impl FnOnce(*const z_loaned_query_t)) {
        let query = FakeQuery {
            keyexpr: "demo/none".to_string(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `query`.
        let mut marshal = unsafe { QueryMarshal::new(&query.record()) };
        marshal.bind();
        call(crate::abi::Cell::lending(&marshal).as_loaned::<z_loaned_query_t>());
    }

    /// pico's `_anyke` is a SELECTOR PARAMETER, not a wire field, and the
    /// boundary rules are what make it a parse rather than a substring search.
    /// Ported from `vendor/zenoh-pico/src/utils/query_params.c` @
    /// `bool _z_parameters_has_anyke(const char *parameters, size_t parameters_len) {`; what a
    /// program sees of the flag end to end is held to the real `libzenohpico.so` by
    /// `pico_accept_replies_twice_and_diff.rs`.
    #[test]
    fn anyke_parses_with_picos_parameter_boundary_rules() {
        assert!(parameters_has_anyke(b"_anyke"));
        assert!(parameters_has_anyke(b"a=1;_anyke"));
        assert!(parameters_has_anyke(b"_anyke;a=1"));
        assert!(parameters_has_anyke(b"a=1;_anyke;b=2"));
        assert!(!parameters_has_anyke(b""));
        assert!(!parameters_has_anyke(b"a=1"));
        // The boundary rules earn their keep here: each of these CONTAINS
        // "_anyke" and must NOT be read as the flag.
        assert!(!parameters_has_anyke(b"no_anyke"));
        assert!(!parameters_has_anyke(b"_anykey=1"));
        assert!(!parameters_has_anyke(b"a=1;xx_anyke_yy;b=2"));
        // ...but a real flag AFTER a decoy is still found (the scan continues).
        assert!(parameters_has_anyke(b"_anykey=1;_anyke"));
    }

    /// The views a marshal hands out name the query's own bytes, uncopied, and its encoding's view
    /// the state held in the view itself, where the marshal lies once bound: a marshal moved after
    /// it was bound names the state's old place until it is bound again. The ADDRESS is asserted,
    /// not the bytes: a read through a dangling handle often reads what still lies there. Turned
    /// red by a `bind` that leaves the view, or a payload copied for the callback.
    #[test]
    fn bind_points_the_cached_views_at_this_marshals_own_fields() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: b"value-payload".to_vec(),
            attachment: b"att".to_vec(),
        };
        let encoded = QueryRef {
            encoding: Some((7, None)),
            ..view.record()
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&encoded) };
        marshal.bind();
        let own_words = core::ptr::from_ref(&marshal.loaned_encoding._pad) as usize;
        assert_eq!(marshal.loaned_encoding.handle as usize, own_words);

        assert_eq!(
            marshal.loaned_payload.handle as usize,
            view.payload.as_ptr() as usize,
            "the cached payload view must read the query's payload, uncopied"
        );
        assert_eq!(
            marshal.loaned_attachment.handle as usize,
            view.attachment.as_ptr() as usize,
            "the cached attachment view must read the query's attachment, uncopied"
        );
        assert_eq!(
            marshal.loaned_keyexpr._start as usize,
            view.keyexpr.as_ptr() as usize,
            "the cached keyexpr view must address the key where the view holds it, uncopied"
        );

        // The accessors built on those views resolve to the query's bytes.
        let query_cell = crate::abi::Cell::lending(&marshal);
        let query = query_cell.as_loaned::<z_loaned_query_t>();
        unsafe {
            // Read through the one reader of a loaned payload, which knows its words.
            let buf = crate::bytes::bytes_ref(z_query_payload(query))
                .expect("the cached payload view must resolve");
            assert_eq!(buf.as_slice(), b"value-payload");
            let buf = crate::bytes::bytes_ref(z_query_attachment(query))
                .expect("the cached attachment view must resolve");
            assert_eq!(buf.as_slice(), b"att");
            assert_eq!(
                crate::keyexpr::keyexpr_str(z_query_keyexpr(query)),
                Some("demo/q")
            );
        }
    }

    /// A staged sample's payload, none for a Del, and its attachment, each copied out.
    type SentSample = (Option<Vec<u8>>, Option<Vec<u8>>);

    /// A [`ReplyOut`] that records the QoS, the payload and the attachment each staged sample was
    /// given.
    #[derive(Default)]
    struct QosTap {
        seen: Vec<Option<wz_session_core::sample::QosLevel>>,
        sent: Vec<SentSample>,
    }

    impl ReplyOut for QosTap {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            assert!(
                parts.wants_stamp(),
                "a program's bare answer is the node's to stamp"
            );
            // The ABI's answers are keyed; a QoS is what each was sent at.
            if parts.key.is_some() {
                self.seen.push(parts.qos);
            }
            let payload = match parts.body {
                wz_session_core::query_sink::PartsBody::Put(run) => Some(run.to_vec()),
                _ => None,
            };
            self.sent
                .push((payload, parts.attachment.map(|run| run.to_vec())));
            Ok(())
        }
        fn send_err(
            &mut self,
            _parts: wz_session_core::query_sink::ErrParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    /// A reply's QoS is the query's congestion control and priority with the express bit of the
    /// reply's OWN options as its door reads them through its row, and the options' bit REPLACES
    /// the query's: a reply made with default options, or with none, is not express even when the
    /// query was (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_n_qos_create(is_express,`). Both
    /// sample forms, both directions of the bit. Turned red by an answer that keeps the query's
    /// express bit, a row that reads no `is_express` or reads it at another offset.
    #[test]
    fn a_reply_takes_the_express_bit_of_its_options_and_the_rest_of_the_queries_qos() {
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::sample::QosLevel;
        let query_qos = QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, false);
        let mut tap = QosTap::default();
        // SAFETY: each options struct is a live local holding nothing moved.
        unsafe {
            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            let mut del: z_query_reply_del_options_t = core::mem::zeroed();
            z_query_reply_del_options_default(&mut del);
            for (express, qos) in [(true, query_qos), (false, query_qos.with_express(true))] {
                put.is_express = express;
                del.is_express = express;
                let parts = SendParts::of(core::ptr::from_ref(&put).cast(), &REPLY_SEND);
                let (timestamp, source_info) = (parts.timestamp_lent(), parts.source_info());
                let staged = door_answer(
                    ReplyKind::Put,
                    "a/b",
                    &[1],
                    None,
                    &parts,
                    (timestamp, source_info.as_ref(), qos),
                    |answer| answer.write_to(&mut tap),
                );
                assert_eq!(staged, Ok(()));
                let parts = SendParts::of(core::ptr::from_ref(&del).cast(), &REPLY_DEL_SEND);
                let (timestamp, source_info) = (parts.timestamp_lent(), parts.source_info());
                let staged = door_answer(
                    ReplyKind::Del,
                    "a/b",
                    &[],
                    None,
                    &parts,
                    (timestamp, source_info.as_ref(), qos),
                    |answer| answer.write_to(&mut tap),
                );
                assert_eq!(staged, Ok(()));
            }
            let parts = SendParts::of(core::ptr::null(), &REPLY_SEND);
            let (timestamp, source_info) = (parts.timestamp_lent(), parts.source_info());
            let staged = door_answer(
                ReplyKind::Put,
                "a/b",
                &[1],
                None,
                &parts,
                (timestamp, source_info.as_ref(), query_qos),
                |answer| answer.write_to(&mut tap),
            );
            assert_eq!(staged, Ok(()));
        }
        let expressed = query_qos.with_express(true);
        assert_eq!(
            tap.seen,
            vec![
                Some(expressed),
                Some(expressed),
                Some(query_qos),
                Some(query_qos),
                Some(query_qos)
            ],
            "the express bit is the options', over the query's priority and congestion control"
        );
    }

    /// With the unstable API the source info a reply's options state is its answer's, a Put's and a
    /// Del's alike, and pico's all-zero value is none. Turned red by an answer made without it or a
    /// row that reads it at another offset.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_reply_states_the_source_of_its_options() {
        let said = |options, row, kind| {
            // SAFETY: the options are a live local of the struct the row reads.
            let parts = unsafe { SendParts::of(options, row) };
            let (timestamp, source_info) = (parts.timestamp_lent(), parts.source_info());
            let source_info = source_info.as_ref();
            let qos = wz_session_core::sample::QosLevel::DEFAULT;
            let stamps = (timestamp, source_info, qos);
            door_answer(kind, "a/b", &[], None, &parts, stamps, |answer| {
                let QueryAnswer::Sample(answer) = answer else {
                    panic!("a sample is answered");
                };
                let source = answer.source_info?;
                Some((source.zid().to_vec(), source.eid(), source.sn()))
            })
        };
        let mut info = crate::pubsub::z_source_info_t {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t {
                    id: [0xa1; crate::zid::Z_ID_SIZE],
                },
                eid: 0x5150,
            },
            _source_sn: 9001,
        };
        let mut unset = crate::pubsub::z_source_info_t::empty();
        let stated = Some((vec![0xa1; crate::zid::Z_ID_SIZE], 0x5150, 9001));
        for (info, expected) in [(&mut info, stated), (&mut unset, None)] {
            // SAFETY: each options struct is a live local holding nothing moved.
            let (mut put, mut del) = unsafe {
                let mut put: z_query_reply_options_t = core::mem::zeroed();
                z_query_reply_options_default(&mut put);
                let mut del: z_query_reply_del_options_t = core::mem::zeroed();
                z_query_reply_del_options_default(&mut del);
                (put, del)
            };
            put.source_info = info;
            del.source_info = info;
            let put = core::ptr::from_ref(&put).cast();
            assert_eq!(said(put, &REPLY_SEND, ReplyKind::Put), expected);
            let del = core::ptr::from_ref(&del).cast();
            assert_eq!(said(del, &REPLY_DEL_SEND, ReplyKind::Del), expected);
        }
    }

    /// A Put reply moved a payload and an attachment of more than one piece is answered with each
    /// joined in one piece, as the session sends it, and spends the caller's. Turned red by an
    /// answer that sends the first piece alone or reads the attachment from elsewhere than the
    /// options' parts.
    #[test]
    fn a_reply_moved_a_chain_is_answered_joined() {
        let chain = || {
            let mut chain =
                crate::bytes::ChainWriter::of(crate::bytes::ByteBuf::copy_of(b"ab").expect("room"));
            chain
                .append(crate::bytes::ByteBuf::copy_of(b"cd").expect("room"))
                .expect("room");
            let mut owned = crate::abi::z_owned_bytes_t::null_value();
            // SAFETY: `owned` is a live, writable struct.
            let stored = unsafe { crate::bytes::store_owned_bytes(&mut owned, Ok(chain.finish())) };
            assert_eq!(stored, Z_OK);
            owned
        };
        let mut tap = QosTap::default();
        // SAFETY: each options struct is a live local; the values moved into it live in this frame.
        unsafe {
            let (mut payload, mut attachment) = (chain(), chain());
            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            put.attachment = crate::bytes::z_bytes_move(&mut attachment);
            let moved = crate::bytes::take_moved_bytes(crate::bytes::z_bytes_move(&mut payload))
                .expect("room for the join")
                .expect("a payload is moved");
            let parts = SendParts::of(core::ptr::from_ref(&put).cast(), &REPLY_SEND);
            let sent = parts.sent_attachment().expect("room for the join");
            let qos = wz_session_core::sample::QosLevel::DEFAULT;
            let (timestamp, source_info) = (parts.timestamp_lent(), parts.source_info());
            let staged = door_answer(
                ReplyKind::Put,
                "a/b",
                moved.as_slice(),
                sent,
                &parts,
                (timestamp, source_info.as_ref(), qos),
                |answer| answer.write_to(&mut tap),
            );
            assert_eq!(staged, Ok(()));
            assert!(!crate::bytes::z_internal_bytes_check(&payload));
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));
        }
        assert_eq!(
            tap.sent,
            vec![(Some(b"abcd".to_vec()), Some(b"abcd".to_vec()))],
            "the payload and the attachment each in one piece"
        );
    }

    /// Each reply door's row reads its own options struct: values written into each field by name
    /// are read back through the one body at that row, and a field the struct has none of is read
    /// as nothing. Turned red by a row whose offset names another field than the struct holds the
    /// value in (`REPLY_SEND`, `REPLY_DEL_SEND`, `REPLY_ERR_SEND`).
    #[test]
    fn every_reply_row_reads_its_own_struct() {
        use crate::encoding::{z_encoding_from_str, z_encoding_move, z_owned_encoding_t};
        let encoding = || {
            let mut owned = z_owned_encoding_t::null_value();
            // SAFETY: `owned` is a live, writable struct and the text NUL-terminated.
            assert_eq!(
                unsafe { z_encoding_from_str(&mut owned, c"text/plain;s".as_ptr()) },
                Z_OK
            );
            owned
        };
        let bytes = |text: &core::ffi::CStr| {
            let mut owned = crate::abi::z_owned_bytes_t::null_value();
            // SAFETY: `owned` is a live, writable struct and the text NUL-terminated.
            assert_eq!(
                unsafe { crate::bytes::z_bytes_copy_from_str(&mut owned, text.as_ptr()) },
                Z_OK
            );
            owned
        };
        let stamp = |time: u64| crate::pubsub::z_timestamp_t {
            valid: true,
            id: crate::zid::z_id_t {
                id: [7; crate::zid::Z_ID_SIZE],
            },
            time,
        };
        #[cfg(feature = "unstable-api")]
        let source = |eid: u32| crate::pubsub::z_source_info_t {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t {
                    id: [0xa1; crate::zid::Z_ID_SIZE],
                },
                eid,
            },
            _source_sn: 1,
        };
        // SAFETY: each options struct is a live local; the values moved into it live in this frame.
        unsafe {
            let (mut attachment, mut coding, mut ts) = (bytes(c"put"), encoding(), stamp(11));
            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            put.attachment = crate::bytes::z_bytes_move(&mut attachment);
            put.encoding = z_encoding_move(&mut coding);
            put.timestamp = &mut ts;
            put.is_express = true;
            #[cfg(feature = "unstable-api")]
            let mut info = source(0x11);
            #[cfg(feature = "unstable-api")]
            {
                put.source_info = &mut info;
            }
            let parts = SendParts::of(core::ptr::from_ref(&put).cast(), &REPLY_SEND);
            assert_eq!(parts.sent_attachment().ok().flatten(), Some(&b"put"[..]));
            assert!(parts.encoding().is_some(), "the Put reply's encoding");
            assert_eq!(parts.timestamp().as_ref().map(|ts| ts.time), Some(11));
            assert!(parts.is_express());
            assert_eq!(parts.levels(), Ok(None), "a reply's levels are the query's");
            #[cfg(feature = "unstable-api")]
            assert_eq!(
                parts.source_info().as_ref().map(|info| info.eid()),
                Some(0x11)
            );
            drop(parts);
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));
            assert!(crate::encoding::spent(&coding));

            let (mut attachment, mut ts) = (bytes(c"del"), stamp(22));
            let mut del: z_query_reply_del_options_t = core::mem::zeroed();
            z_query_reply_del_options_default(&mut del);
            del.attachment = crate::bytes::z_bytes_move(&mut attachment);
            del.timestamp = &mut ts;
            del.is_express = true;
            #[cfg(feature = "unstable-api")]
            let mut info = source(0x22);
            #[cfg(feature = "unstable-api")]
            {
                del.source_info = &mut info;
            }
            let parts = SendParts::of(core::ptr::from_ref(&del).cast(), &REPLY_DEL_SEND);
            assert!(parts.encoding().is_none(), "a Del reply has no encoding");
            assert_eq!(parts.timestamp().as_ref().map(|ts| ts.time), Some(22));
            assert!(parts.is_express());
            #[cfg(feature = "unstable-api")]
            assert_eq!(
                parts.source_info().as_ref().map(|info| info.eid()),
                Some(0x22)
            );
            assert_eq!(parts.sent_attachment().ok().flatten(), Some(&b"del"[..]));
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));

            let mut coding = encoding();
            let mut err: z_query_reply_err_options_t = core::mem::zeroed();
            z_query_reply_err_options_default(&mut err);
            err.encoding = z_encoding_move(&mut coding).cast();
            let parts = SendParts::of(core::ptr::from_ref(&err).cast(), &REPLY_ERR_SEND);
            assert!(parts.encoding().is_some(), "the Err reply's encoding");
            assert!(parts.timestamp().is_none() && parts.source_info().is_none());
            assert!(!parts.is_express());
            drop(parts);
            assert!(crate::encoding::spent(&coding));
        }
    }

    /// Each reply door's and the queryable's default is written by its own row through the one
    /// writer, as pico's defaults by name: a struct that held `0xAA` in every byte holds what a
    /// zeroed struct given pico's defaults field by field holds, the levels a reply ignores among
    /// them (`Z_CONGESTION_CONTROL_BLOCK`, `Z_PRIORITY_DEFAULT`), and a reply's default reads back
    /// as nothing stated. Turned red by a default door that writes its struct itself or by another
    /// door's row, a row whose size leaves a byte unwritten, or a level laid at another field's
    /// offset.
    #[test]
    fn each_reply_default_is_written_by_its_row() {
        use crate::option_defaults::defaulted;
        use crate::option_fields::zeroed_with;
        use crate::qos::{Z_CONGESTION_CONTROL_BLOCK, Z_PRIORITY_DEFAULT};
        // SAFETY: each door fills a struct of its own type; each expected value is a zeroed
        // struct given pico's defaults by name.
        unsafe {
            let put = defaulted(REPLY_DEFAULTS, |at| {
                z_query_reply_options_default(at.cast());
            });
            let want = zeroed_with(|want: &mut z_query_reply_options_t| {
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
            });
            assert_eq!(put, want, "pico's reply defaults");

            let del = defaulted(REPLY_DEL_DEFAULTS, |at| {
                z_query_reply_del_options_default(at.cast());
            });
            let want = zeroed_with(|want: &mut z_query_reply_del_options_t| {
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
            });
            assert_eq!(del, want, "pico's Del reply defaults");

            let err = defaulted(REPLY_ERR_DEFAULTS, |at| {
                z_query_reply_err_options_default(at.cast());
            });
            let want = zeroed_with(|_: &mut z_query_reply_err_options_t| {});
            assert_eq!(err, want, "the Err reply's encoding null");

            let queryable = defaulted(QUERYABLE_DEFAULTS, |at| {
                z_queryable_options_default(at.cast());
            });
            #[allow(unused_variables)]
            let want = zeroed_with(|want: &mut z_queryable_options_t| {
                #[cfg(feature = "locality-options-query")]
                {
                    want.allowed_origin = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(queryable, want, "an incomplete queryable from anywhere");

            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            let parts = SendParts::of(core::ptr::from_ref(&put).cast(), &REPLY_SEND);
            assert!(parts.encoding().is_none() && parts.timestamp().is_none());
            assert!(
                parts.source_info().is_none() && !parts.is_express() && parts.levels() == Ok(None)
            );
            assert!(matches!(parts.sent_attachment(), Ok(None)));
        }
    }

    /// Each reply door hands the one body its own row: the row the body last read after a door's
    /// call is that door's, and what the options moved in is spent through it even when the query
    /// is refused. Turned red by a door that reads its options through a body of its own (the body
    /// would read no row) or hands over another door's row.
    #[test]
    fn each_reply_door_reads_its_options_through_its_row() {
        use crate::pubsub::send_rows::last;
        let row = |facts: &'static SendFacts| core::ptr::from_ref(facts);
        let bytes = |text: &core::ffi::CStr| {
            let mut owned = crate::abi::z_owned_bytes_t::null_value();
            // SAFETY: `owned` is a live, writable struct and the text NUL-terminated.
            assert_eq!(
                unsafe { crate::bytes::z_bytes_copy_from_str(&mut owned, text.as_ptr()) },
                Z_OK
            );
            owned
        };
        // SAFETY: each options struct is a live local; the values moved into it live in this
        // frame; a null query is refused by every door.
        unsafe {
            let (mut payload, mut attachment) = (bytes(c"p"), bytes(c"a"));
            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            put.attachment = crate::bytes::z_bytes_move(&mut attachment);
            assert_eq!(
                z_query_reply(
                    core::ptr::null(),
                    core::ptr::null(),
                    crate::bytes::z_bytes_move(&mut payload),
                    &put
                ),
                crate::result::Z_ERR_NULL
            );
            assert_eq!(last(), row(&REPLY_SEND), "z_query_reply reads by its row");
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));

            let mut attachment = bytes(c"a");
            let mut del: z_query_reply_del_options_t = core::mem::zeroed();
            z_query_reply_del_options_default(&mut del);
            del.attachment = crate::bytes::z_bytes_move(&mut attachment);
            assert_eq!(
                z_query_reply_del(core::ptr::null(), core::ptr::null(), &del),
                crate::result::Z_ERR_NULL
            );
            assert_eq!(
                last(),
                row(&REPLY_DEL_SEND),
                "z_query_reply_del reads by its row"
            );
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));

            let mut payload = bytes(c"e");
            let mut coding = crate::encoding::z_owned_encoding_t::null_value();
            assert_eq!(
                crate::encoding::z_encoding_from_str(&mut coding, c"text/plain;s".as_ptr()),
                Z_OK
            );
            let mut err: z_query_reply_err_options_t = core::mem::zeroed();
            z_query_reply_err_options_default(&mut err);
            err.encoding = crate::encoding::z_encoding_move(&mut coding).cast();
            assert_eq!(
                z_query_reply_err(
                    core::ptr::null(),
                    crate::bytes::z_bytes_move(&mut payload),
                    &err
                ),
                crate::result::Z_ERR_NULL
            );
            assert_eq!(
                last(),
                row(&REPLY_ERR_SEND),
                "z_query_reply_err reads by its row"
            );
            assert!(crate::encoding::spent(&coding));
        }
    }

    /// A query whose value carries an encoding with a schema.
    struct EncodedQuery {
        encoding: wz_session_core::sample::EncodingHint,
    }

    impl EncodedQuery {
        fn record(&self) -> QueryRef<'_> {
            QueryRef {
                payload: Some(b"x"),
                encoding: Some((self.encoding.packed_id, self.encoding.schema.as_deref())),
                ..QueryRef::new(
                    7,
                    "demo/encoded",
                    wz_session_core::sample::QosLevel::DEFAULT,
                )
            }
        }
    }

    /// As the tokio engine's: the cooperative engine's session is a type of its own.
    fn no_session() -> EngineHandle {
        EngineHandle::vacant()
    }

    /// A keep of a query held by a session that is gone.
    fn held_by_no_session() -> Deferred {
        Deferred::kept(Route {
            session: no_session(),
            row: QueryRow {
                generation: 0,
                rid: 7,
            },
        })
    }

    std::thread_local! {
        /// How many keeps of a query this thread's copies let go of: each is the Final the
        /// query's session sends once its last hold is let go.
        pub(super) static KEEPS_RELEASED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// A query names the node at the far end of its link where its engine stated one, and a copy
    /// kept past its callback keeps it; a query its engine stated none for is answered as one of no
    /// link. Turned red by a marshal that does not read it off its view
    /// (`QueryMarshal::showing`) or a kept copy that drops it (`QueryMarshal::write_kept`).
    #[cfg(feature = "link-peer")]
    #[test]
    fn a_query_and_its_kept_copy_name_the_link_peer() {
        use crate::result::{ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_OK};
        let read = |marshal: &QueryMarshal| {
            let mut out = crate::zid::z_id_t { id: [0; 16] };
            let loaned_cell = crate::abi::Cell::lending(marshal);
            let loaned = loaned_cell.as_loaned::<z_loaned_query_t>();
            // SAFETY: a query this crate marshalled, and an out of this frame.
            let code = unsafe { crate::link_peer::zext_query_get_link_peer(loaned, &mut out) };
            (code, out.id)
        };
        let mut id = [0u8; 16];
        id[..4].copy_from_slice(&[0xc1; 4]);
        let (named, none) = if crate::link_peer::CARRIED {
            ((Z_OK, id), ZEXT_ERR_NOT_FOUND)
        } else {
            ((ZEXT_ERR_UNSUPPORTED, [0; 16]), ZEXT_ERR_UNSUPPORTED)
        };
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: b"p".to_vec(),
            attachment: Vec::new(),
        };
        let linked = QueryRef {
            link_peer: wz_session_core::session_zid::SessionZid::new(&[0xc1; 4]).ok(),
            ..view.record()
        };
        // SAFETY: the marshal is dropped before `linked` and `view`.
        let marshal = unsafe { QueryMarshal::new(&linked) };
        assert_eq!(read(&marshal), named);
        let parts = marshal
            .escaped_parts(crate::bytes::LayIn::ARENA)
            .expect("room for the copy");
        let kept = marshal.deep_copy_deferred(held_by_no_session(), parts);
        drop(marshal);
        assert_eq!(read(&kept), named, "the kept copy keeps it");
        // SAFETY: the marshal is dropped before `view`.
        let plain = unsafe { QueryMarshal::new(&view.record()) };
        assert_eq!(read(&plain).0, none, "a query of no link");
    }

    /// A query's payload and attachment are read where the view holds them, with nothing copied
    /// for the callback, and a query kept past it holds copies of its own.
    #[test]
    fn a_query_reads_its_bytes_in_place_and_a_kept_one_copies_them() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: b"in place".to_vec(),
            attachment: b"att".to_vec(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let marshal = unsafe { QueryMarshal::new(&view.record()) };
        // What `marshal_query` never drops owns nothing a drop would let go of.
        assert!(marshal.deferred().is_none());
        let lies_at = |bytes: &crate::bytes::ByteBuf| bytes.as_slice().as_ptr();
        assert_eq!(lies_at(marshal.payload()), view.payload.as_ptr());
        assert_eq!(lies_at(marshal.attachment()), view.attachment.as_ptr());
        let parts = marshal
            .escaped_parts(crate::bytes::LayIn::ARENA)
            .expect("room for the copy");
        let kept = marshal.deep_copy_deferred(held_by_no_session(), parts);
        drop(marshal);
        assert_ne!(lies_at(kept.payload()), view.payload.as_ptr());
        assert_eq!(kept.payload().as_slice(), b"in place");
        assert_eq!(kept.attachment().as_slice(), b"att");
    }

    /// The encoding a query carried is held in its marshal: the loaned encoding
    /// `z_query_encoding` hands out points inside the marshal, so the query's encoding took no
    /// allocation of its own and goes with the marshal, and it reads what the view carried. A
    /// query kept past its callback holds an encoding of its own, which reads the same once the
    /// marshal it was copied from is gone; a query that carried none hands out the default
    /// encoding, never NULL.
    #[test]
    fn a_querys_encoding_is_held_in_its_marshal() {
        let view = EncodedQuery {
            encoding: wz_session_core::sample::EncodingHint {
                packed_id: 7,
                schema: Some(b"utf8".to_vec()),
            },
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        let query_cell = crate::abi::Cell::lending(&marshal);
        let query = query_cell.as_loaned::<z_loaned_query_t>();
        // SAFETY: a query this crate marshalled and bound.
        let loaned = unsafe { z_query_encoding(query) };
        assert!(!loaned.is_null(), "the query carried an encoding");
        // SAFETY: the loaned encoding the accessor handed out, of the live marshal.
        let handle = unsafe { (*loaned).handle } as usize;
        let start = &marshal as *const QueryMarshal as usize;
        assert!(
            (start..start + core::mem::size_of::<QueryMarshal>()).contains(&handle),
            "the encoding lies in the marshal, not in a box of its own"
        );
        // SAFETY: as above.
        let hint = unsafe { crate::encoding::encoding_view(loaned) }.expect("bound");
        assert_eq!((hint.packed_id, hint.schema), (7, Some(&b"utf8"[..])));

        // A copy kept past the callback.
        {
            let held = held_by_no_session();
            let parts = marshal
                .escaped_parts(crate::bytes::LayIn::ARENA)
                .expect("room for the copy");
            let mut kept = marshal.deep_copy_deferred(held, parts);
            drop(marshal);
            kept.bind();
            let kept_query_cell = crate::abi::Cell::lending(&kept);
            let kept_query = kept_query_cell.as_loaned::<z_loaned_query_t>();
            // SAFETY: the kept copy, bound at its final address.
            let kept_loaned = unsafe { z_query_encoding(kept_query) };
            // SAFETY: the loaned encoding of the live copy.
            let kept_hint = unsafe { crate::encoding::encoding_view(kept_loaned) }.expect("kept");
            assert_eq!(
                (kept_hint.packed_id, kept_hint.schema),
                (7, Some(&b"utf8"[..]))
            );
        }

        let plain = FakeQuery {
            keyexpr: "demo/plain".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `plain`.
        let mut none = unsafe { QueryMarshal::new(&plain.record()) };
        none.bind();
        let none_query_cell = crate::abi::Cell::lending(&none);
        let none_query = none_query_cell.as_loaned::<z_loaned_query_t>();
        // SAFETY: a query this crate marshalled and bound.
        let carried = unsafe { z_query_encoding(none_query) };
        assert_eq!(
            carried,
            crate::encoding::z_encoding_loan_default(),
            "no encoding carried, the default handed out"
        );
    }

    /// A loaned query with no route, as one built outside a dispatch, has no responder to answer
    /// through: the reply is refused with a generic failure and nothing is answered, as a query
    /// no call or keep answers by its row is (`reply_code`). Turned red by a reply answered `Z_OK`
    /// with no route to send it on.
    #[test]
    fn a_reply_outside_the_callback_is_refused() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        let query_cell = crate::abi::Cell::lending(&marshal);
        let query = query_cell.as_loaned::<z_loaned_query_t>();
        // SAFETY: a query this crate marshalled and bound, and live keys and payloads.
        unsafe {
            let mut ke: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut ke, c"demo/q".as_ptr()),
                Z_OK
            );
            let mut payload = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"late".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply(
                    query,
                    crate::keyexpr::z_view_keyexpr_loan(&ke),
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                crate::result::Z_ERR_GENERIC
            );
        }
        assert_eq!(
            reply_code(Err(ReplyError::NoQuery)),
            crate::result::Z_ERR_GENERIC,
            "a row no call or keep answers is the same refusal"
        );
    }

    /// A query its session refuses to keep is not cloned, answered as zenoh-pico answers the copy
    /// it cannot make: a closed session as closed, no room for the keep as no memory, a query the
    /// engine finds no call of as a failure; a marshal with no route takes no keep at all. The
    /// CONTROL is the keep the session grants, whose row the escape holds. Turned red by a refusal
    /// mapped to another code, or a keep taken with no route.
    #[test]
    fn a_refused_keep_clones_nothing() {
        let row = QueryRow {
            generation: 1,
            rid: 7,
        };
        assert_eq!(kept_row(Ok(Some(row))), Ok(row), "CONTROL: a keep granted");
        for (answer, expected) in [
            (Err(Refusal::Closed), Z_ERR_SESSION_CLOSED),
            (
                Err(Refusal::TableFull),
                crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
            ),
            (Ok(None), crate::result::Z_ERR_GENERIC),
        ] {
            assert_eq!(kept_row(answer), Err(expected), "{answer:?}");
        }
        let view = FakeQuery {
            keyexpr: "demo/kept/refused".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        // SAFETY: an owned element's null value is all zero bits; the loaned query is live.
        let code = unsafe {
            let mut owned: z_owned_query_t = core::mem::zeroed();
            z_query_clone(&mut owned, crate::abi::Cell::lending(&marshal).as_loaned())
        };
        assert_eq!(code, crate::result::Z_ERR_GENERIC, "no route, nothing kept");
    }

    /// The context the C callback of the row test was last handed, and how many times the
    /// callback and the drop of its closure ran.
    static ROW_CONTEXT: AtomicUsize = AtomicUsize::new(0);
    static ROW_CALLS: AtomicUsize = AtomicUsize::new(0);
    static ROW_DROPS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn row_call(query: *const z_loaned_query_t, context: *mut c_void) {
        if !query.is_null() {
            ROW_CONTEXT.store(context as usize, Ordering::SeqCst);
            ROW_CALLS.fetch_add(1, Ordering::SeqCst);
        }
    }

    unsafe extern "C" fn row_drop(context: *mut c_void) {
        ROW_CONTEXT.store(context as usize, Ordering::SeqCst);
        ROW_DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// The callback a queryable's row keeps hands each query to the C callback with the program's
    /// context, through a shared borrow, and letting it go runs the C drop once. Turned red by a
    /// sink that calls nothing, or one whose drop is not the closure's.
    #[test]
    fn a_queryable_rows_callback_calls_the_c_closure_and_drops_it_once() {
        let context = core::ptr::without_provenance_mut::<c_void>(0x5a);
        let closure = CQueryClosure::uncounted(context, Some(row_call), Some(row_drop));
        let sink = queryable_sink(closure, no_session(), None);
        let view = FakeQuery {
            keyexpr: "demo/row".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        let row = QueryRow {
            generation: 1,
            rid: 7,
        };
        wz_session_core::callbacks::QueryableCallback::ask(&sink, &view.record(), row, 0);
        wz_session_core::callbacks::QueryableCallback::ask(&sink, &view.record(), row, 0);
        assert_eq!(ROW_CALLS.load(Ordering::SeqCst), 2);
        assert_eq!(ROW_CONTEXT.load(Ordering::SeqCst), 0x5a);
        assert_eq!(ROW_DROPS.load(Ordering::SeqCst), 0);
        drop(sink);
        assert_eq!(ROW_DROPS.load(Ordering::SeqCst), 1);
    }

    /// What a C callback read of the query it was handed, through the program's accessors.
    #[derive(Debug, Default, PartialEq)]
    struct ReadQuery {
        calls: usize,
        key: String,
        parameters: Vec<u8>,
        payload: Option<Vec<u8>>,
        attachment: Option<Vec<u8>>,
        /// The packed id and the schema; `None` when the accessor lent the default encoding.
        encoding: Option<(u32, Option<Vec<u8>>)>,
        source: Option<([u8; 16], u32, u32)>,
    }

    unsafe extern "C" fn read_query(query: *const z_loaned_query_t, context: *mut c_void) {
        let read = &mut *context.cast::<ReadQuery>();
        read.calls += 1;
        read.key = keyexpr_str(z_query_keyexpr(query))
            .expect("a key")
            .to_owned();
        let mut parameters: z_view_string_t = core::mem::zeroed();
        z_query_parameters(query, &mut parameters);
        read.parameters = if parameters._start.is_null() {
            Vec::new()
        } else {
            core::slice::from_raw_parts(parameters._start, parameters._len).to_vec()
        };
        read.payload =
            crate::bytes::bytes_ref(z_query_payload(query)).map(|bytes| bytes.as_slice().to_vec());
        read.attachment = crate::bytes::bytes_ref(z_query_attachment(query))
            .map(|bytes| bytes.as_slice().to_vec());
        let encoding = z_query_encoding(query);
        read.encoding = (!core::ptr::eq(encoding, crate::encoding::z_encoding_loan_default()))
            .then(|| {
                let hint = crate::encoding::encoding_view(encoding).expect("an encoding");
                (hint.packed_id, hint.schema.map(<[u8]>::to_vec))
            });
        let info = z_query_source_info(query);
        read.source = (!info.is_null()).then(|| {
            let id = crate::pubsub::z_source_info_id(info);
            (id.zid.id, id.eid, crate::pubsub::z_source_info_sn(info))
        });
    }

    /// A queryable's row hands its C callback a query whose accessors read what the record holds:
    /// its key, parameters, payload, attachment, encoding and source, and, of a record that carries
    /// none of them, empty parameters, an empty payload and attachment, the default encoding and no
    /// source. Turned red by a hand-out that passes the program another pointer or context, or a
    /// query marshal whose views are bound before it lies where the callback reads it.
    #[test]
    fn a_queryable_callback_reads_through_its_accessors_what_the_record_holds() {
        let info = wz_session_core::sample::SourceInfo::new(&[0x31; 16], 5, 6);
        let full = QueryRef {
            parameters: Some(&b"a=1;b=two"[..]),
            payload: Some(&b"value"[..]),
            encoding: Some((7, Some(&b"utf8"[..]))),
            attachment: Some(&b"attachment"[..]),
            source_info: Some(info.view()),
            ..QueryRef::new(
                7,
                "demo/read/full",
                wz_session_core::sample::QosLevel::DEFAULT,
            )
        };
        let bare = QueryRef::new(
            8,
            "demo/read/bare",
            wz_session_core::sample::QosLevel::DEFAULT,
        );
        let mut read = ReadQuery::default();
        let context = (&mut read as *mut ReadQuery).cast::<c_void>();
        let sink = queryable_sink(
            CQueryClosure::uncounted(context, Some(read_query), None),
            no_session(),
            None,
        );
        let row = QueryRow {
            generation: 1,
            rid: 7,
        };
        let ask = |query: &QueryRef<'_>| {
            wz_session_core::callbacks::QueryableCallback::ask(&sink, query, row, 0);
            // SAFETY: the context is `read`, which the callback wrote and returned from.
            unsafe { core::mem::take(&mut *context.cast::<ReadQuery>()) }
        };
        assert_eq!(
            ask(&full),
            ReadQuery {
                calls: 1,
                key: "demo/read/full".to_owned(),
                parameters: b"a=1;b=two".to_vec(),
                payload: Some(b"value".to_vec()),
                attachment: Some(b"attachment".to_vec()),
                encoding: Some((7, Some(b"utf8".to_vec()))),
                source: Some(([0x31; 16], 5, 6)),
            }
        );
        assert_eq!(
            ask(&bare),
            ReadQuery {
                calls: 1,
                key: "demo/read/bare".to_owned(),
                parameters: Vec::new(),
                payload: Some(Vec::new()),
                attachment: Some(Vec::new()),
                encoding: None,
                source: None,
            }
        );
        drop(sink);
    }

    /// A query its callback keeps is kept through the session the queryable's row names, by the
    /// row of the call: the row's weak session reaches the marshal's keep, which finds it gone and
    /// answers the escape as on a closed session. The CONTROL is the same query with no route,
    /// whose escape is refused as one built outside a dispatch. Turned red by a row that hands its
    /// marshal no route (`Z_ERR_GENERIC`), or a call that keeps without its session.
    #[test]
    fn a_queryable_rows_session_reaches_its_callbacks_escape() {
        static CLONED: core::sync::atomic::AtomicI8 = core::sync::atomic::AtomicI8::new(Z_OK);
        unsafe extern "C" fn cloning_call(query: *const z_loaned_query_t, _context: *mut c_void) {
            // SAFETY: an owned element's null value is all zero bits.
            let mut owned: z_owned_query_t = unsafe { core::mem::zeroed() };
            // SAFETY: the callback's own loaned query, and a live destination.
            let code = unsafe { z_query_clone(&mut owned, query) };
            CLONED.store(code, Ordering::SeqCst);
            if code == Z_OK {
                // SAFETY: the copy is live and owned here.
                unsafe { z_query_drop(z_query_move(&mut owned)) };
            }
        }
        let view = FakeQuery {
            keyexpr: "demo/row/kept".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        let row = QueryRow {
            generation: 1,
            rid: 7,
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        // SAFETY: an owned element's null value is all zero bits; the loaned query is live.
        let control = unsafe {
            let mut owned: z_owned_query_t = core::mem::zeroed();
            z_query_clone(&mut owned, crate::abi::Cell::lending(&marshal).as_loaned())
        };
        assert_eq!(
            control,
            crate::result::Z_ERR_GENERIC,
            "CONTROL: a query with no route is not escaped"
        );
        drop(marshal);
        let closure = CQueryClosure::uncounted(core::ptr::null_mut(), Some(cloning_call), None);
        let sink = queryable_sink(closure, no_session(), None);
        wz_session_core::callbacks::QueryableCallback::ask(&sink, &view.record(), row, 0);
        assert_eq!(
            CLONED.load(Ordering::SeqCst),
            Z_ERR_SESSION_CLOSED,
            "the row's session reached the escape, and it is gone"
        );
    }

    /// What `z_queryable_keyexpr` lends is the key the session's record of the queryable keeps:
    /// its bytes, not the caller's, and the declaration of the key's non-wild start, which the
    /// record holds once the door let its own hold go. A key copied from the loan is one more
    /// holder of that declaration, counted at its row and given back with the copy. The record and
    /// its hold of the declaration go with the queryable.
    ///
    /// Turned red by a loan bound to the caller's bytes (the address), a loan that names no
    /// declaration (slot 2, the wire), a tag the loan's readers do not know (the copy's row), a copy
    /// that takes no hold of its own or gives none back (the count), or a record whose hold of the
    /// declaration outlives the undeclaration.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_queryables_lent_key_is_the_sessions_record_and_a_copy_holds_its_declaration() {
        use crate::abi::z_owned_keyexpr_t;
        use crate::keyexpr::{z_keyexpr_clone, z_keyexpr_drop, z_keyexpr_loan, z_keyexpr_move};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_capi_port::KeyHolds;

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let shared = crate::session::EngineHold::as_ref(&engine);
        let key = "demo/lent/qbl/**";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let mut queryable = z_owned_queryable_t::null_value();
        // SAFETY: every pointer is to a live value of this frame; the closure calls nothing.
        unsafe {
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&session),
                    &mut queryable,
                    &caller,
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
        }
        // SAFETY: the loan is live until the queryable is let go of below.
        let lent = unsafe { z_queryable_keyexpr(z_queryable_loan(&queryable)) };
        // SAFETY: as above; the door wrote the loan's owner, so it reads as a key of the session.
        let record = unsafe { crate::keyexpr::declared_of(lent) }
            .expect("the record's key names its session");
        let held = record
            .held_on(shared, wz_session_core::link_restriction::RowLinks::ANY)
            .expect("the record holds the prefix's declaration");
        let (own_row, mapping) = (
            held.declaration.row.expect("the declaration's row"),
            held.declaration.id,
        );
        assert_eq!(
            KeyHolds::declared_prefix(shared, own_row, key),
            Some((mapping, held.prefix_len)),
            "CONTROL: the record's hold keeps the declaration standing"
        );
        assert_eq!(
            held.prefix_len,
            "demo/lent/qbl".len(),
            "the key's non-wild start"
        );
        // SAFETY: the loan is live until the queryable is let go of below, and the row its slot 2
        // names stands while the record holds the declaration.
        unsafe {
            assert_ne!((*lent)._start, key.as_ptr(), "not the caller's");
            assert_eq!(keyexpr_str(lent), Some(key));
            assert_eq!(
                (*lent)._handle,
                record.row_address(),
                "slot 2 names the declaration's row, with no mark of a view's"
            );
            let wire = crate::keyexpr::wire_key_of(&*lent, shared);
            assert_eq!(
                wire.mapping_id, mapping,
                "named on the wire by the declaration the row holds"
            );

            let count = record.facts().expect("its row").count();
            let holds = count.holds();
            let mut copy = z_owned_keyexpr_t::null_value();
            assert_eq!(z_keyexpr_clone(&mut copy, lent), Z_OK);
            assert_eq!(
                Some(count.holds()),
                holds.checked_add(1),
                "the copy holds it"
            );
            assert_eq!(
                (*z_keyexpr_loan(&copy))._handle,
                record.row_address(),
                "at its row"
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&copy)), Some(key));
            z_keyexpr_drop(z_keyexpr_move(&mut copy));
            assert_eq!(count.holds(), holds, "the copy gave its hold back");
        }
        // SAFETY: the queryable made above, let go of once here.
        unsafe { z_queryable_drop(z_queryable_move(&mut queryable)) };
        assert_eq!(
            KeyHolds::declared_prefix(shared, own_row, key),
            None,
            "undeclared, the record and its hold of the key are gone: the declaration went with them"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Declare queryables on `key` with closures that call nothing until the session refuses one,
    /// which is answered with the want of room: the session's queryable rows, all held, handed back
    /// to be let go of.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    fn fill_the_queryable_rows(
        session: &crate::session::z_owned_session_t,
        key: &z_loaned_keyexpr_t,
    ) -> Vec<z_owned_queryable_t> {
        let mut held = Vec::new();
        for _ in 0..4096 {
            let mut queryable = z_owned_queryable_t::null_value();
            // SAFETY: every pointer is to a live value of this frame; the closure calls nothing.
            let code = unsafe {
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                    Z_OK
                );
                z_declare_queryable(
                    crate::session::z_session_loan(session),
                    &mut queryable,
                    key,
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                )
            };
            if code != Z_OK {
                assert_eq!(
                    code,
                    crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
                    "the session refuses a queryable past its rows for want of room"
                );
                return held;
            }
            held.push(queryable);
        }
        panic!("the session's limit bounds its queryables");
    }

    /// Let go of every queryable `held` holds.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    fn let_go_of_queryables(held: Vec<z_owned_queryable_t>) {
        for mut queryable in held {
            // SAFETY: a queryable declared and held by the caller, let go of once here.
            unsafe { z_queryable_drop(z_queryable_move(&mut queryable)) };
        }
    }

    /// A queryable's door reads the session and judges the key before the session takes a row for
    /// it, as every declaration door does: with every queryable row of the session held, no key
    /// answers the key's code and a canon key the want of room; with a row given back the canon
    /// key declares. Turned red by a queryable kind that declares before the door's prologue
    /// judges the key, which answers `Z_ERR_SYSTEM_OUT_OF_MEMORY` for no key.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_queryable_judges_its_key_before_the_session_takes_a_row() {
        use crate::result::{Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY};
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        let text = "demo/qbl/order";
        let canon = z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len());
        let declare = |key: *const z_loaned_keyexpr_t| -> ZResult {
            let mut queryable = z_owned_queryable_t::null_value();
            // SAFETY: every pointer is to a live value of this frame, or null; the closure calls
            // nothing, and a queryable declared is let go of once here.
            unsafe {
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                    Z_OK
                );
                let code = z_declare_queryable(
                    z_session_loan(&session),
                    &mut queryable,
                    key,
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                );
                if code == Z_OK {
                    z_queryable_drop(z_queryable_move(&mut queryable));
                }
                code
            }
        };
        let mut held = fill_the_queryable_rows(&session, &canon);
        assert!(!held.is_empty(), "CONTROL: the session has queryable rows");
        assert_eq!(declare(core::ptr::null()), Z_ERR_NULL);
        assert_eq!(
            declare(core::ptr::from_ref(&canon)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        let_go_of_queryables(held.split_off(held.len() - 1));
        assert_eq!(declare(core::ptr::from_ref(&canon)), Z_OK);
        let_go_of_queryables(held);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A queryable's door consumes its closure once on every path, as pico's does: a key the door
    /// refuses and a session with no queryable row left each run its C drop once, and so does the
    /// undeclaration of one declared. The CONTROL is the count before the first call. Turned red
    /// by a refusal of the declaration (`crate::door::declare`) that leaves the closure with the
    /// caller or drops it twice.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_queryables_door_consumes_its_closure_once_on_every_path() {
        use crate::result::{Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY};
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn count_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::Relaxed);
        }

        let mut session = listening_on_loopback();
        let text = "demo/qbl/drops";
        let canon = z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len());
        let declare = |key: *const z_loaned_keyexpr_t, queryable: &mut z_owned_queryable_t| {
            // SAFETY: every pointer is to a live value of this frame, or null; the closure calls
            // nothing and counts its drop.
            unsafe {
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, Some(count_drop), core::ptr::null_mut()),
                    Z_OK
                );
                z_declare_queryable(
                    z_session_loan(&session),
                    queryable,
                    key,
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                )
            }
        };
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            0,
            "CONTROL: no closure dropped yet"
        );
        let mut queryable = z_owned_queryable_t::null_value();
        assert_eq!(declare(core::ptr::null(), &mut queryable), Z_ERR_NULL);
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            1,
            "a refused key drops the closure"
        );
        let mut held = fill_the_queryable_rows(&session, &canon);
        assert_eq!(
            declare(core::ptr::from_ref(&canon), &mut queryable),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(DROPS.load(Ordering::Relaxed), 2, "no row drops the closure");
        let_go_of_queryables(held.split_off(held.len() - 1));
        assert_eq!(declare(core::ptr::from_ref(&canon), &mut queryable), Z_OK);
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            2,
            "a declared queryable keeps its closure"
        );
        // SAFETY: the queryable declared above, let go of once here.
        unsafe { z_queryable_drop(z_queryable_move(&mut queryable)) };
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            3,
            "its undeclaration drops the closure once"
        );
        let_go_of_queryables(held);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}

/// What a kept copy reads lies in one block of the payload arena of the process pools, in a library
/// that has them.
#[cfg(test)]
mod pooled_text_tests {
    use super::*;

    /// A query of `key` and `parameters` with a payload.
    struct Asked {
        key: String,
        parameters: &'static [u8],
    }

    impl Asked {
        fn record(&self) -> QueryRef<'_> {
            QueryRef {
                parameters: Some(self.parameters),
                payload: Some(b"value"),
                ..QueryRef::new(1, &self.key, wz_session_core::sample::QosLevel::DEFAULT)
            }
        }
    }

    /// The bytes a kept query reads are copied once, one after another, into one block of the
    /// payload arena, which its key, parameters and payload then read; a query whose bytes are
    /// longer than the arena holds is refused, as zenoh-pico refuses a copy it cannot allocate. The CONTROL is the short query, copied. Turned red by a copy that lends the
    /// source's bytes, one that copies each part into a block of its own, or one that falls back
    /// to the heap.
    #[test]
    fn a_kept_querys_bytes_are_one_copy_in_the_pools_and_one_past_them_is_refused() {
        let short = Asked {
            key: String::from("demo/kept/text"),
            parameters: b"a=1;b=two",
        };
        // SAFETY: the marshal is dropped before `short`.
        let marshal = unsafe { QueryMarshal::new(&short.record()) };
        let EscapedParts { block, starts } = marshal
            .escaped_parts(crate::bytes::LayIn::ARENA)
            .expect("CONTROL: room for a short query");
        let [key_at, parameters_at, payload_at, ..] = starts;
        assert_ne!(key_at, short.key.as_ptr(), "a copy of its own");
        assert_eq!(
            (parameters_at, payload_at),
            (
                key_at.wrapping_add(short.key.len()),
                key_at.wrapping_add(short.key.len() + short.parameters.len())
            ),
            "the parts lie one after another in the one block"
        );
        // SAFETY: `escaped_parts` wrote the parts at their starts of `block`, held here.
        unsafe {
            assert_eq!(
                core::slice::from_raw_parts(key_at, short.key.len()),
                b"demo/kept/text"
            );
            assert_eq!(core::slice::from_raw_parts(payload_at, 5), b"value");
        }
        drop(block);

        let long = Asked {
            key: "k".repeat(crate::process_pool::payload_room() + 1),
            parameters: b"",
        };
        // SAFETY: the marshal is dropped before `long`.
        let marshal = unsafe { QueryMarshal::new(&long.record()) };
        assert!(
            marshal.escaped_parts(crate::bytes::LayIn::ARENA).is_err(),
            "a query past the payload arena is refused"
        );
    }
}

/// A query a program keeps past its callback on the cooperative engine, asked by a second session
/// over the loopback: the copy owns its key and parameters, holds its session weakly, and takes
/// no memory of the heap.
#[cfg(all(
    test,
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod kept_query_tests {
    use super::*;
    use crate::abi::z_view_string_t;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::ffi::CString;
    use std::sync::Mutex;

    use crate::session::{engine_held, session_handle};
    use crate::sim_world::World;
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_reply, z_closure_reply_move, z_get,
        z_get_options_default, z_get_options_t, z_loaned_reply_t, z_owned_bytes_t,
        z_owned_closure_reply_t, z_reply_is_ok, z_session_loan, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t,
    };

    use crate::test_heap::allocations;

    /// The key the queryable answers and the get asks, and the parameters the get carries.
    const KEY: &core::ffi::CStr = c"demo/kept/q";
    const PARAMETERS: &core::ffi::CStr = c"a=1;b=two";

    /// What the queryable's callback and the get's replies hand back across the sessions' threads.
    #[derive(Default)]
    struct Seen {
        /// The copy the callback made of the first query it was handed.
        kept: Mutex<Option<z_owned_query_t>>,
        /// What that `z_query_clone` answered, and how many allocations it made.
        cloned: Mutex<Option<(ZResult, usize)>>,
        /// The replies the asking session heard.
        replies: AtomicUsize,
    }

    /// The queryable's callback: the first query it is handed is cloned and kept, unanswered.
    unsafe extern "C" fn keep_first(query: *const z_loaned_query_t, context: *mut c_void) {
        // SAFETY: the context is the test's `Seen`, which outlives the queryable.
        let seen = unsafe { &*context.cast::<Seen>() };
        let mut kept = seen.kept.lock().expect("an unpoisoned lock");
        if kept.is_some() {
            return;
        }
        // SAFETY: an owned element's null value is all zero bits.
        let mut copy: z_owned_query_t = unsafe { core::mem::zeroed() };
        let mut code = Z_OK;
        let cloning = allocations(|| {
            // SAFETY: the query is the callback's own, and the copy a place of this frame.
            code = unsafe { z_query_clone(&mut copy, query) };
        });
        *seen.cloned.lock().expect("an unpoisoned lock") = Some((code, cloning));
        if code == Z_OK {
            *kept = Some(copy);
        }
    }

    /// The get's callback: each data reply is counted.
    unsafe extern "C" fn heard(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        // SAFETY: the context is the test's `Seen`, which outlives the get.
        let seen = unsafe { &*context.cast::<Seen>() };
        // SAFETY: the reply is the callback's own.
        if unsafe { z_reply_is_ok(reply) } {
            seen.replies.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// One get of the asking session: the data replies it heard before its end and after it, which
    /// is none of them, the errors it heard, and whether it ended.
    #[derive(Default)]
    struct Asking {
        replies: AtomicUsize,
        late: AtomicUsize,
        errors: AtomicUsize,
        ended: core::sync::atomic::AtomicBool,
    }

    /// A get's callback: each reply is counted on its own `Asking`.
    unsafe extern "C" fn asking_heard(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        // SAFETY: the context is the test's `Asking` of this get, which outlives it.
        let asking = unsafe { &*context.cast::<Asking>() };
        // SAFETY: the reply is the callback's own.
        let data = unsafe { z_reply_is_ok(reply) };
        let counted = if asking.ended.load(Ordering::SeqCst) {
            &asking.late
        } else if data {
            &asking.replies
        } else {
            &asking.errors
        };
        counted.fetch_add(1, Ordering::SeqCst);
    }

    /// A get's drop: its end.
    unsafe extern "C" fn asking_ended(context: *mut c_void) {
        // SAFETY: as `asking_heard`'s.
        let asking = unsafe { &*context.cast::<Asking>() };
        asking.ended.store(true, Ordering::SeqCst);
    }

    /// A payload of `text`.
    fn payload(text: &core::ffi::CStr) -> z_owned_bytes_t {
        // SAFETY: a zeroed payload is the null one, which the constructor overwrites.
        let mut bytes: z_owned_bytes_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local payload and a C string.
        assert_eq!(
            unsafe { z_bytes_copy_from_str(&mut bytes, text.as_ptr()) },
            Z_OK
        );
        bytes
    }

    /// A query cloned inside its callback is answered while its session is open, and outlives the
    /// session: the close leaves the copy's reach of its session reaching nothing at once; once
    /// the session is let go of, the test's own hold of the engine is the last, so the engine,
    /// with the arena it lies in, goes with it though the copy is still held; the copy still reads
    /// its key and its parameters, and a reply on it is refused as on a closed session. Cloning,
    /// replying and letting the copy go allocate nothing in any form. The CONTROL is the reply that
    /// reaches the asking session while the listener is open. Turned red by a copy that holds its
    /// session strongly (a second holder stays), a close that leaves the session reached, a copy
    /// that reads its texts where the session kept them, or a door that allocates.
    #[test]
    fn a_kept_query_owns_its_texts_and_holds_none_of_its_session() {
        let seen = Seen::default();
        let context = core::ptr::from_ref(&seen).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live owned value of this frame, and `seen` outlives both
        // sessions, whose callbacks read it.
        unsafe {
            let world = World::new();
            let mut listener = world.listening();
            let engine = engine_held(
                session_handle(z_session_loan(&*listener)).expect("an open session has its handle"),
            )
            .clone();
            let session = crate::session::EngineHold::downgrade(&engine);

            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(keep_first), None, context),
                Z_OK
            );
            let mut options: z_queryable_options_t = core::mem::zeroed();
            z_queryable_options_default(&mut options);
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    &options,
                ),
                Z_OK
            );

            // The world rests after the dialler's open: the queryable's declaration has reached
            // the dialler, so its first get reaches the queryable.
            let mut dialler = world.dialling();
            world.turns_to_rest();

            // The dialler's get asks for no consolidation, so a reply is handed on as it arrives:
            // the default, latest, holds it to the get's end, which the kept query's Final holds
            // back past the control. Its deadline lies past the control's wait, so a reply handed
            // on only when its get ends fails the control.
            {
                let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(&mut reply, Some(heard), None, context),
                    Z_OK
                );
                let mut get: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut get);
                get.consolidation = crate::get::z_query_consolidation_none();
                get.timeout_ms = 60_000;
                let _ = z_get(
                    z_session_loan(&*dialler),
                    z_view_keyexpr_loan(&key),
                    PARAMETERS.as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                );
            }
            world.turns_until("a query to reach the queryable", || {
                seen.kept.lock().expect("an unpoisoned lock").is_some()
            });
            let cloned = *seen.cloned.lock().expect("an unpoisoned lock");
            let (code, cloning) = cloned.expect("the callback cloned the query");
            assert_eq!(code, Z_OK);
            let mut copy = seen
                .kept
                .lock()
                .expect("an unpoisoned lock")
                .take()
                .expect("the copy");
            let query = z_query_loan(&copy);

            let mut answer = payload(c"kept");
            let mut answered = crate::result::Z_ERR_GENERIC;
            let replying = allocations(|| {
                answered = z_query_reply(
                    query,
                    z_query_keyexpr(query),
                    z_bytes_move(&mut answer),
                    core::ptr::null(),
                );
            });
            assert_eq!(answered, Z_OK, "CONTROL: the open session takes the reply");
            assert!(
                world.turn_until(|| seen.replies.load(Ordering::SeqCst) >= 1),
                "CONTROL: the reply reaches the asking session"
            );

            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            assert_eq!(world.close(&mut listener), Z_OK);
            assert!(
                session.upgrade().is_none(),
                "closed, the session is reached by nothing"
            );
            world.let_go(listener);
            assert!(
                world.turn_until(|| crate::session::EngineHold::holders(&engine) == 1),
                "the copy holds nothing of its session"
            );
            drop(engine);

            assert_eq!(
                keyexpr_str(z_query_keyexpr(query)),
                Some("demo/kept/q"),
                "the copy reads its own key"
            );
            let mut parameters: z_view_string_t = core::mem::zeroed();
            z_query_parameters(query, &mut parameters);
            assert_eq!(
                core::slice::from_raw_parts(parameters._start, parameters._len),
                PARAMETERS.to_bytes(),
                "the copy reads its own parameters"
            );

            // As a door comes to it that read the session open before the close took its row.
            let marshal = query_marshal(query).expect("the copy's marshal");
            let parts = wz_session_core::query_sink::AnswerParts::keyed("demo/kept/q", b"late");
            assert_eq!(
                marshal.reply(&(&parts).into()),
                Z_ERR_SESSION_CLOSED,
                "a reply past the door's look at the session is told of the close"
            );

            let mut late = payload(c"late");
            let mut refused = Z_OK;
            let refusing = allocations(|| {
                refused = z_query_reply(
                    query,
                    z_query_keyexpr(query),
                    z_bytes_move(&mut late),
                    core::ptr::null(),
                );
            });
            assert_eq!(
                refused, Z_ERR_SESSION_CLOSED,
                "a closed session refuses the reply"
            );
            assert!(
                !crate::bytes::z_internal_bytes_check(&late),
                "the refused reply's payload is consumed"
            );
            let dropping = allocations(|| z_query_drop(z_query_move(&mut copy)));
            assert_eq!(
                (cloning, replying, refusing, dropping),
                (0, 0, 0, 0),
                "a kept query takes no memory of the heap"
            );

            assert_eq!(world.close(&mut dialler), Z_OK);
            world.end([dialler]);
        }
    }

    /// A clone of a kept query is the same query on a live session: the original let go of, the
    /// clone still reads its key and its parameters and its reply reaches the get that asked it;
    /// that get stays open while the clone holds the query, and ends once its last clone is let go
    /// of, which is when its Final leaves. Each get names itself in its parameters, so the one
    /// whose query was kept is told from the others the dialler asked, and each hands its replies
    /// as they come, so a reply heard is no sign of its end. The CONTROL is the reply heard. Turned red by a clone whose texts went with the original, a drop of the original
    /// that sends the Final, or a last drop that sends none.
    #[test]
    fn a_clone_outlives_the_original_and_the_final_leaves_with_the_last() {
        let seen = Seen::default();
        let context = core::ptr::from_ref(&seen).cast_mut().cast::<c_void>();
        let mut asked: Vec<std::rc::Rc<Asking>> = Vec::new();
        // SAFETY: every pointer is to a live owned value of this frame, and `seen` and `asked`
        // outlive both sessions, whose callbacks read them.
        unsafe {
            let world = World::new();
            let mut listener = world.listening();

            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(keep_first), None, context),
                Z_OK
            );
            let mut options: z_queryable_options_t = core::mem::zeroed();
            z_queryable_options_default(&mut options);
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    &options,
                ),
                Z_OK
            );

            // The world rests after the dialler's open: the queryable's declaration has reached
            // the dialler, so its first get reaches the queryable.
            let mut dialler = world.dialling();
            world.turns_to_rest();

            // The dialler asks once, under parameters that name the get.
            {
                let asking = std::rc::Rc::new(Asking::default());
                let get_context = std::rc::Rc::as_ptr(&asking).cast_mut().cast::<c_void>();
                let named = CString::new(format!("n={}", asked.len())).expect("parameters");
                asked.push(asking);
                let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(
                        &mut reply,
                        Some(asking_heard),
                        Some(asking_ended),
                        get_context
                    ),
                    Z_OK
                );
                // Replies handed as they come, and no timeout inside the test's waits, so only the
                // Final ends the get.
                let mut get: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut get);
                get.consolidation = crate::get::z_query_consolidation_none();
                get.timeout_ms = 120_000;
                let _ = z_get(
                    z_session_loan(&*dialler),
                    z_view_keyexpr_loan(&key),
                    named.as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                );
            }
            world.turns_until("a query to reach the queryable", || {
                seen.kept.lock().expect("an unpoisoned lock").is_some()
            });
            let mut first = seen
                .kept
                .lock()
                .expect("an unpoisoned lock")
                .take()
                .expect("the copy");
            let mut clone: z_owned_query_t = core::mem::zeroed();
            assert_eq!(z_query_clone(&mut clone, z_query_loan(&first)), Z_OK);
            z_query_drop(z_query_move(&mut first));

            let query = z_query_loan(&clone);
            assert_eq!(
                keyexpr_str(z_query_keyexpr(query)),
                Some("demo/kept/q"),
                "the clone reads its key after the original was let go of"
            );
            let mut parameters: z_view_string_t = core::mem::zeroed();
            z_query_parameters(query, &mut parameters);
            let named = core::slice::from_raw_parts(parameters._start, parameters._len);
            let get: usize = core::str::from_utf8(named)
                .ok()
                .and_then(|named| named.strip_prefix("n="))
                .and_then(|index| index.parse().ok())
                .expect("the clone reads its parameters after the original was let go of");
            let asking = &asked[get];
            let mut answer = payload(c"cloned");
            assert_eq!(
                z_query_reply(
                    query,
                    z_query_keyexpr(query),
                    z_bytes_move(&mut answer),
                    core::ptr::null(),
                ),
                Z_OK
            );
            assert!(
                world.turn_until(|| asking.replies.load(Ordering::SeqCst) >= 1),
                "CONTROL: the clone's reply reaches the get that asked"
            );
            world.turns_to_rest();
            assert!(
                !asking.ended.load(Ordering::SeqCst),
                "the get stays open while the clone holds the query"
            );
            z_query_drop(z_query_move(&mut clone));
            assert!(
                world.turn_until(|| asking.ended.load(Ordering::SeqCst)),
                "the last clone let go of, the Final ends the get"
            );

            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            for session in [&mut listener, &mut dialler] {
                assert_eq!(world.close(session), Z_OK);
            }
            world.end([listener, dialler]);
        }
    }

    /// A get that asked for the latest reply of each key, ended by its deadline while a kept query
    /// holds its Final, hands the one reply it held, then says its deadline by one error reply, and
    /// ends: zenoh-pico lets go of what it held unread and says nothing. The CONTROL is a get of the
    /// same kind ended by its Final, which hands its reply, and the reply of the timed-out get sent
    /// while it stood.
    /// Turned red by an engine that lets go of what a get held at its deadline
    /// (`SessionTables::take_get`), one that ends the get before it handed that, one that ends it with
    /// no word of the deadline, or by one that keeps no reply of a get its Final ends.
    #[test]
    fn a_latest_get_its_deadline_ends_hands_what_it_held_and_then_ends() {
        let seen = Seen::default();
        let context = core::ptr::from_ref(&seen).cast_mut().cast::<c_void>();
        let mut asked: Vec<std::rc::Rc<Asking>> = Vec::new();
        // SAFETY: every pointer is to a live owned value of this frame, and `seen` and `asked`
        // outlive both sessions, whose callbacks read them.
        unsafe {
            let world = World::new();
            let mut listener = world.listening();

            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(keep_first), None, context),
                Z_OK
            );
            let mut options: z_queryable_options_t = core::mem::zeroed();
            z_queryable_options_default(&mut options);
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    &options,
                ),
                Z_OK
            );

            // The world rests after the dialler's open: the queryable's declaration has reached
            // the dialler, so its first get reaches the queryable.
            let mut dialler = world.dialling();
            world.turns_to_rest();

            // A latest get under parameters that name it, ended by its Final or by `timeout_ms`.
            let ask = |asked: &mut Vec<std::rc::Rc<Asking>>, timeout_ms: u64| {
                let asking = std::rc::Rc::new(Asking::default());
                let get_context = std::rc::Rc::as_ptr(&asking).cast_mut().cast::<c_void>();
                let named = CString::new(format!("n={}", asked.len())).expect("parameters");
                asked.push(asking);
                let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(
                        &mut reply,
                        Some(asking_heard),
                        Some(asking_ended),
                        get_context
                    ),
                    Z_OK
                );
                let mut get: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut get);
                get.consolidation = crate::get::z_query_consolidation_latest();
                get.timeout_ms = timeout_ms;
                let _ = z_get(
                    z_session_loan(&*dialler),
                    z_view_keyexpr_loan(&key),
                    named.as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                );
            };
            // The query kept, the get whose parameters it reads, after it was replied to.
            let take_replied = |asked: &[std::rc::Rc<Asking>]| -> (z_owned_query_t, usize) {
                let copy = seen
                    .kept
                    .lock()
                    .expect("an unpoisoned lock")
                    .take()
                    .expect("the copy");
                let query = z_query_loan(&copy);
                let mut parameters: z_view_string_t = core::mem::zeroed();
                z_query_parameters(query, &mut parameters);
                let named = core::slice::from_raw_parts(parameters._start, parameters._len);
                let get: usize = core::str::from_utf8(named)
                    .ok()
                    .and_then(|named| named.strip_prefix("n="))
                    .and_then(|index| index.parse().ok())
                    .expect("the kept query reads its parameters");
                assert!(
                    !asked[get].ended.load(Ordering::SeqCst),
                    "CONTROL: the get stands when its reply is sent"
                );
                let mut answer = payload(c"held");
                assert_eq!(
                    z_query_reply(
                        query,
                        z_query_keyexpr(query),
                        z_bytes_move(&mut answer),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                (copy, get)
            };

            // The dialler asks once, with a deadline past every turn the test waits: its Final,
            // sent as the kept query is let go of, ends it.
            ask(&mut asked, 120_000);
            world.turns_until("a query to reach the queryable", || {
                seen.kept.lock().expect("an unpoisoned lock").is_some()
            });
            let (mut answered, get) = take_replied(&asked);
            z_query_drop(z_query_move(&mut answered));
            assert!(
                world.turn_until(|| asked[get].ended.load(Ordering::SeqCst)),
                "CONTROL: the Final ends the get"
            );
            assert_eq!(
                asked[get].replies.load(Ordering::SeqCst),
                1,
                "CONTROL: a get its Final ends hands what it held"
            );

            // One get more, whose deadline passes while its query is kept. A query of a get asked
            // before the first was kept may reach the queryable first: let go of, its Final ends
            // that get.
            ask(&mut asked, 2_000);
            let get = asked.len() - 1;
            let mut timed = loop {
                assert!(
                    world.turn_until(|| seen.kept.lock().expect("an unpoisoned lock").is_some()),
                    "the get's query reaches the queryable"
                );
                let (mut copy, of) = take_replied(&asked);
                if of == get {
                    break copy;
                }
                z_query_drop(z_query_move(&mut copy));
            };
            assert!(
                world.turn_until(|| asked[get].ended.load(Ordering::SeqCst)),
                "the deadline ends the get"
            );
            let heard = [&asked[get].replies, &asked[get].errors, &asked[get].late];
            assert_eq!(
                heard.map(|count| count.load(Ordering::SeqCst)),
                [1, 1, 0],
                "the reply it held, the one error that says its deadline, and nothing after its end"
            );
            z_query_drop(z_query_move(&mut timed));

            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            for session in [&mut listener, &mut dialler] {
                assert_eq!(world.close(session), Z_OK);
            }
            world.end([listener, dialler]);
        }
    }

    /// A querier's undeclaration ends every get it asked that is still pending, one the program
    /// gave a token of its own among them, as zenoh-pico's undeclaration ends its querier's pending
    /// queries by the querier's id (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_unregister_pending_queries_from_querier(_Z_RC_IN_VAL(&s), querier->_id);`), and returns
    /// after their drops ran: a get a kept query holds open past its Final ends with it. The
    /// CONTROL is that get, open before the undeclaration. Turned red by a querier's get asked for
    /// no owner (`Asked::owner` left null, so the engine ends none by the querier), or by a
    /// release that ends none (`release_querier`).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_queriers_undeclaration_ends_its_pending_gets_a_token_of_their_own_among_them() {
        #[cfg(feature = "object-pool")]
        let _held = crate::cancellation::pool_of_tokens_held();
        use crate::cancellation::{
            z_cancellation_token_move, z_cancellation_token_new, z_owned_cancellation_token_t,
        };
        use crate::querier::{
            z_declare_querier, z_owned_querier_t, z_querier_get, z_querier_get_options_default,
            z_querier_get_options_t, z_querier_loan, z_querier_move, z_querier_options_default,
            z_querier_options_t, z_undeclare_querier,
        };

        let seen = Seen::default();
        let context = core::ptr::from_ref(&seen).cast_mut().cast::<c_void>();
        let mut asked: Vec<std::rc::Rc<Asking>> = Vec::new();
        // SAFETY: every pointer is to a live owned value of this frame, and `seen` and `asked`
        // outlive both sessions, whose callbacks read them.
        unsafe {
            let world = World::new();
            let mut listener = world.listening();

            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(keep_first), None, context),
                Z_OK
            );
            let mut options: z_queryable_options_t = core::mem::zeroed();
            z_queryable_options_default(&mut options);
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    &options,
                ),
                Z_OK
            );

            // The world rests after the dialler's open: the queryable's declaration has reached
            // the dialler, so its first get reaches the queryable.
            let mut dialler = world.dialling();
            world.turns_to_rest();
            // No deadline inside the test's waits, so only a Final or the undeclaration ends a get.
            let mut declared: z_querier_options_t = core::mem::zeroed();
            z_querier_options_default(&mut declared);
            declared.timeout_ms = 120_000;
            let mut querier: z_owned_querier_t = core::mem::zeroed();
            assert_eq!(
                z_declare_querier(
                    z_session_loan(&*dialler),
                    &mut querier,
                    z_view_keyexpr_loan(&key),
                    &mut declared,
                ),
                Z_OK
            );

            // The querier asks once, under parameters that name the get and with a token of its
            // own, which the program never cancels.
            {
                let asking = std::rc::Rc::new(Asking::default());
                let get_context = std::rc::Rc::as_ptr(&asking).cast_mut().cast::<c_void>();
                let named = CString::new(format!("n={}", asked.len())).expect("parameters");
                asked.push(asking);
                let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(
                        &mut reply,
                        Some(asking_heard),
                        Some(asking_ended),
                        get_context
                    ),
                    Z_OK
                );
                let mut token: z_owned_cancellation_token_t = core::mem::zeroed();
                assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
                let mut get: z_querier_get_options_t = core::mem::zeroed();
                z_querier_get_options_default(&mut get);
                get.cancellation_token = z_cancellation_token_move(&mut token);
                let _ = z_querier_get(
                    z_querier_loan(&querier),
                    named.as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                );
            }
            world.turns_until("a query to reach the queryable", || {
                seen.kept.lock().expect("an unpoisoned lock").is_some()
            });
            let mut kept = seen
                .kept
                .lock()
                .expect("an unpoisoned lock")
                .take()
                .expect("the copy");
            let query = z_query_loan(&kept);
            let mut parameters: z_view_string_t = core::mem::zeroed();
            z_query_parameters(query, &mut parameters);
            let named = core::slice::from_raw_parts(parameters._start, parameters._len);
            let get: usize = core::str::from_utf8(named)
                .ok()
                .and_then(|named| named.strip_prefix("n="))
                .and_then(|index| index.parse().ok())
                .expect("the kept query names its get");
            world.turns_to_rest();
            assert!(
                !asked[get].ended.load(Ordering::SeqCst),
                "CONTROL: the kept query holds its get open"
            );

            assert_eq!(z_undeclare_querier(z_querier_move(&mut querier)), Z_OK);
            let open: Vec<usize> = (0..asked.len())
                .filter(|at| !asked[*at].ended.load(Ordering::SeqCst))
                .collect();
            assert!(
                open.is_empty(),
                "every get of the querier ended before its undeclaration returned: {open:?} open"
            );

            z_query_drop(z_query_move(&mut kept));
            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            for session in [&mut listener, &mut dialler] {
                assert_eq!(world.close(session), Z_OK);
            }
            world.end([listener, dialler]);
        }
    }

    /// What a callback was handed: by which door it was sent, its payload and its attachment.
    type Handed = Mutex<Vec<(&'static str, Vec<u8>, Vec<u8>)>>;

    /// What the two sessions' callbacks of [`a_table_of_one_piece_reaches_the_peer_from_every_door`]
    /// write: what each was handed, the codes the reply doors answered, and the get's end.
    #[derive(Default)]
    struct Doors {
        handed: Handed,
        answered: Mutex<Vec<ZResult>>,
        ended: core::sync::atomic::AtomicBool,
    }

    impl Doors {
        /// Keep what `door` handed.
        ///
        /// # Safety
        /// Both are null or payloads lent to the caller.
        unsafe fn hand(
            &self,
            door: &'static str,
            payload: *const crate::z_loaned_bytes_t,
            attachment: *const crate::z_loaned_bytes_t,
        ) {
            let [payload, attachment] = [payload, attachment].map(|lent| {
                // SAFETY: the caller's.
                unsafe { crate::bytes::bytes_ref(lent) }
                    .map_or_else(Vec::new, |bytes| bytes.as_slice().to_vec())
            });
            self.handed
                .lock()
                .expect("an unpoisoned lock")
                .push((door, payload, attachment));
        }
    }

    /// A payload of `text` appended to an empty writer: a table of that one piece.
    fn one_piece_table(text: &core::ffi::CStr) -> z_owned_bytes_t {
        let mut piece = payload(text);
        // SAFETY: zeroed values are the null ones, which the doors write, all of this frame.
        unsafe {
            let mut writer: crate::z_owned_bytes_writer_t = core::mem::zeroed();
            let mut table: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(crate::z_bytes_writer_empty(&mut writer), Z_OK);
            assert_eq!(
                crate::z_bytes_writer_append(
                    crate::z_bytes_writer_loan_mut(&mut writer),
                    z_bytes_move(&mut piece)
                ),
                Z_OK
            );
            crate::z_bytes_writer_finish(crate::z_bytes_writer_move(&mut writer), &mut table);
            table
        }
    }

    unsafe extern "C" fn doors_sample(
        sample: *const crate::z_loaned_sample_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context is the test's `Doors`, which outlives the subscriber.
        unsafe {
            (*context.cast::<Doors>()).hand(
                "sample",
                crate::z_sample_payload(sample),
                crate::z_sample_attachment(sample),
            );
        }
    }

    /// Answers the query with a reply and an error, each a table of one piece.
    unsafe extern "C" fn doors_query(query: *const z_loaned_query_t, context: *mut c_void) {
        // SAFETY: the context is the test's `Doors`, which outlives the queryable, and the query
        // is the callback's own.
        unsafe {
            let doors = &*context.cast::<Doors>();
            doors.hand(
                "query",
                crate::z_query_payload(query),
                crate::z_query_attachment(query),
            );
            let (mut reply, mut attachment) = (one_piece_table(c"reply"), one_piece_table(c"r-at"));
            let mut options: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut options);
            options.attachment = z_bytes_move(&mut attachment);
            let replied = z_query_reply(
                query,
                z_query_keyexpr(query),
                z_bytes_move(&mut reply),
                &options,
            );
            let mut error = one_piece_table(c"error");
            let refused = z_query_reply_err(query, z_bytes_move(&mut error), core::ptr::null());
            doors
                .answered
                .lock()
                .expect("an unpoisoned lock")
                .extend([replied, refused]);
        }
    }

    unsafe extern "C" fn doors_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        // SAFETY: the context is the test's `Doors`, which outlives the get, and the reply is the
        // callback's own.
        unsafe {
            let doors = &*context.cast::<Doors>();
            if z_reply_is_ok(reply) {
                let sample = crate::z_reply_ok(reply);
                doors.hand(
                    "reply",
                    crate::z_sample_payload(sample),
                    crate::z_sample_attachment(sample),
                );
            } else {
                let error = crate::z_reply_err_payload(crate::z_reply_err(reply));
                doors.hand("error", error, core::ptr::null());
            }
        }
    }

    unsafe extern "C" fn doors_ended(context: *mut c_void) {
        // SAFETY: as `doors_reply`'s.
        let doors = unsafe { &*context.cast::<Doors>() };
        doors.ended.store(true, Ordering::SeqCst);
    }

    /// A payload and an attachment that are each a table of one piece reach the peer as that
    /// piece's bytes from every door that sends one: a put, a publisher's put, a get, a reply and
    /// an error. Turned red by a door that reads the table's own start, which is no byte's.
    #[test]
    fn a_table_of_one_piece_reaches_the_peer_from_every_door() {
        let doors = Doors::default();
        let context = core::ptr::from_ref(&doors).cast_mut().cast::<c_void>();
        let handed = || doors.handed.lock().expect("an unpoisoned lock").len();
        // SAFETY: every pointer is to a live owned value of this frame, and `doors` outlives both
        // sessions, whose callbacks write it.
        unsafe {
            let world = World::new();
            let mut listener = world.listening();
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let key = z_view_keyexpr_loan(&key);

            let mut closure: crate::z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                crate::z_closure_sample(&mut closure, Some(doors_sample), None, context),
                Z_OK
            );
            let mut subscriber: crate::z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                crate::z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    key,
                    crate::z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(doors_query), None, context),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*listener),
                    &mut queryable,
                    key,
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let mut dialler = world.dialling();
            world.turns_to_rest();

            let (mut value, mut attachment) = (one_piece_table(c"put"), one_piece_table(c"p-at"));
            let mut put: crate::z_put_options_t = core::mem::zeroed();
            crate::z_put_options_default(&mut put);
            put.attachment = z_bytes_move(&mut attachment);
            assert_eq!(
                crate::z_put(
                    z_session_loan(&*dialler),
                    key,
                    z_bytes_move(&mut value),
                    &put
                ),
                Z_OK
            );
            world.turns_until("the put's sample", || handed() >= 1);

            let mut publisher: crate::z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                crate::z_declare_publisher(
                    z_session_loan(&*dialler),
                    &mut publisher,
                    key,
                    core::ptr::null()
                ),
                Z_OK
            );
            let (mut value, mut attachment) = (one_piece_table(c"pub"), one_piece_table(c"b-at"));
            let mut put: crate::z_publisher_put_options_t = core::mem::zeroed();
            crate::z_publisher_put_options_default(&mut put);
            put.attachment = z_bytes_move(&mut attachment);
            assert_eq!(
                crate::z_publisher_put(
                    crate::z_publisher_loan(&publisher),
                    z_bytes_move(&mut value),
                    &put
                ),
                Z_OK
            );
            world.turns_until("the publisher's sample", || handed() >= 2);

            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut closure, Some(doors_reply), Some(doors_ended), context),
                Z_OK
            );
            let (mut value, mut attachment) = (one_piece_table(c"get"), one_piece_table(c"g-at"));
            let mut get: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut get);
            get.consolidation = crate::get::z_query_consolidation_none();
            get.payload = z_bytes_move(&mut value);
            get.attachment = z_bytes_move(&mut attachment);
            assert_eq!(
                z_get(
                    z_session_loan(&*dialler),
                    key,
                    core::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    &mut get,
                ),
                Z_OK
            );
            world.turns_until("the get's end", || doors.ended.load(Ordering::SeqCst));

            crate::z_publisher_drop(crate::z_publisher_move(&mut publisher));
            crate::z_subscriber_drop(crate::z_subscriber_move(&mut subscriber));
            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            for session in [&mut listener, &mut dialler] {
                assert_eq!(world.close(session), Z_OK);
            }
            world.end([listener, dialler]);
        }
        assert_eq!(
            *doors.answered.lock().expect("an unpoisoned lock"),
            [Z_OK, Z_OK]
        );
        let sent =
            |door, payload: &[u8], attachment: &[u8]| (door, payload.to_vec(), attachment.to_vec());
        assert_eq!(
            *doors.handed.lock().expect("an unpoisoned lock"),
            [
                sent("sample", b"put", b"p-at"),
                sent("sample", b"pub", b"b-at"),
                sent("query", b"get", b"g-at"),
                sent("reply", b"reply", b"r-at"),
                sent("error", b"error", b""),
            ]
        );
    }
}

// The reply doors met through a session of the simulated world that a second one asks.
#[cfg(all(
    test,
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod door_tests;
