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
//! the process pools' payload blocks, or on the heap in a library without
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
//! query (`wz_capi_port::SessionApi::answer_query`), read where the caller holds it: no
//! copy of the caller's key and no list of replies is kept for later. While the
//! C callback runs, the row is the call's, and the engine writes the reply into
//! the responder of the dispatch the query arrived in, whose `Response`s leave
//! the session after the handler returns; a kept query's row answers on the
//! query's own route. The session is reached as zenoh-pico's `z_query_reply`
//! reaches it, by upgrading the weak session the query holds, once per reply
//! (`vendor/zenoh-pico/src/api/api.c` @ `_z_session_weak_upgrade_if_open`).

use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};

use wz_capi_port::{QueryRow, Refusal};
use wz_session_core::keyexpr_canon::CanonKey;
use wz_session_core::query_sink::{
    AnswerParts, ErrParts, QueryAnswer, QueryRef, ReplyError, ReplyMeta, ReplyOut,
};

use crate::abi::{
    impl_handle_ownership7, z_loaned_bytes_t, z_loaned_keyexpr_t, z_moved_bytes_t, z_view_string_t,
};
use crate::ffi::{guarded, CClosure as FfiClosure};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{preset, write_defaults, Defaults};
use crate::option_fields::field_at;
use crate::pubsub::{SendFacts, SendParts};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_KEYEXPR_NOT_MATCH, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
    Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::session::{z_loaned_session_t, EngineHandle};

// The enum-typed option fields (`z_congestion_control_t`, `z_priority_t`) are in
// `crate::qos`. Both are documented "Deprecated: ignored, taken from query" on the
// reply options (`~/zenoh-pico/include/zenoh-pico/api/types.h:318-321`), so the reply
// options below carry them for layout only.
use crate::qos::{z_congestion_control_t, z_priority_t};
use crate::reply_keyexpr::{
    parameters_has_anyke, z_reply_keyexpr_t, Z_REPLY_KEYEXPR_ANY, Z_REPLY_KEYEXPR_MATCHING_QUERY,
};

// --- opaque loaned query ---------------------------------------------------

/// Opaque loaned query (pico `z_loaned_query_t`). The C callback only holds a
/// pointer to it and passes it back to the accessors / `z_query_reply`, so this
/// stays opaque rather than reproducing pico's concrete `_z_query_t` layout —
/// the same model `z_loaned_sample_t` uses.
#[repr(C)]
pub struct z_loaned_query_t {
    _opaque: [u8; 0],
}

/// R311y562 — the value metadata a staged reply carries, in the wz hint types
/// the [`ReplyOut`] seam takes.
///
/// Read off the caller's options struct at `z_query_reply` / `z_query_reply_del`
/// time, because the options are BORROWED for the duration of that call only:
/// the `z_timestamp_t*` and `z_source_info_t*` a C program passes routinely
/// point at its own stack. Projecting to owned hints at read time keeps them
/// whatever the responder does with the reply after the call.
#[derive(Default)]
struct ReplyMetaOwned {
    /// The encoding the options moved in, sent from where it lies for as long as the reply is.
    encoding: Option<crate::encoding::OwnedEncoding>,
    timestamp: Option<wz_session_core::sample::TimestampHint>,
    source_info: Option<wz_session_core::sample::SourceInfo>,
    /// The `is_express` its options carried, `false` when there were none. pico
    /// builds every reply's QoS from THIS flag and the query's own congestion
    /// control and priority (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_n_qos_create(is_express, _z_n_qos_get_congestion_control(query->_qos), _z_n_qos_get_priority(query->_qos));`),
    /// so it replaces the query's express bit rather than inheriting it.
    express: bool,
}

impl ReplyMetaOwned {
    /// Borrow the owned hints back into the seam's borrowed view, with the QoS
    /// pico gives the reply: the query's `query_qos` and this reply's express bit.
    fn view<'a>(
        &'a self,
        attachment: Option<&'a [u8]>,
        query_qos: wz_session_core::sample::QosLevel,
    ) -> ReplyMeta<'a> {
        ReplyMeta::new()
            .with_encoding(
                self.encoding
                    .as_ref()
                    .map(crate::encoding::OwnedEncoding::view),
            )
            .with_timestamp(self.timestamp.as_ref())
            .with_source_info(self.source_info.as_ref())
            .with_attachment(attachment)
            .with_qos(Some(query_qos.with_express(self.express)))
    }
}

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

/// One reply the C callback asked for, on its way to the query's engine by the query's row: the
/// call's, while the callback runs, or the keep's, for a query kept past it ([`QueryMarshal::reply`]).
/// The key a sample is sent under is judged by the doors' one body ([`send_reply`]) and handed
/// beside it, read where the caller holds it for the one call.
struct PendingReply {
    kind: ReplyKind,
    /// The value of a Put or an Err; empty for a Del.
    payload: crate::bytes::ByteBuf,
    /// A Put's attachment; none for a Del, whose body encodes none, or an Err.
    attachment: Option<crate::bytes::ByteBuf>,
    /// What the options carried: a Put's or an Err's encoding, a sample's timestamp, source
    /// identity and express bit.
    meta: ReplyMetaOwned,
}

/// Name the session whose zid is `zid` as the responder of each reply `out` stages from now on,
/// in the Response's responder extension, as zenoh-pico names itself on every reply it sends, a
/// sample, a delete and an error alike: its own zid with entity id 0
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_n_msg_make_reply_ok_put(&z_msg, &zn->_local_zid,`). A querier reads it back as the
/// reply's replier (`z_reply_replier_id`). Upstream zenoh's own queryable names its entity id
/// there instead (`zenoh/src/api/queryable.rs` @ `eid: self.eid,`); the pico ABI answers as
/// the library it stands in for.
fn name_the_responder(out: &mut dyn ReplyOut, zid: &wz_session_core::session_zid::SessionZid) {
    out.with_responder(zid.as_slice(), 0);
}

/// Answer the query `row` names, whose key is `query_key`, on the engine of `session`, through
/// `write` ([`wz_capi_port::SessionApi::answer_query`]): the one route of every reply, in
/// the callback and after a keep, each reply naming the session as its responder
/// ([`name_the_responder`]). A session gone answers nothing.
fn answer_by_row(
    session: &EngineHandle,
    row: QueryRow,
    query_key: &str,
    write: &mut dyn FnMut(&mut dyn ReplyOut),
) -> Result<(), ReplyError> {
    let Some(engine) = session.upgrade() else {
        return Ok(());
    };
    let zid = wz_capi_port::SessionApi::session_zid(&*engine);
    wz_capi_port::SessionApi::answer_query(
        &*engine,
        row,
        query_key,
        &mut |out: &mut dyn ReplyOut| {
            name_the_responder(out, &zid);
            write(out);
        },
    )
}

/// ONE reply as the answer the engine writes ([`QueryAnswer`]), a sample under `keyexpr`; an Err
/// names no key, the responder sends it under the query's own, with only its encoding read of
/// its metadata. Every reply is written by the answer's one body ([`QueryAnswer::write_to`]),
/// whichever route the engine takes it on ([`QueryMarshal::reply`]), so no two answer
/// differently.
///
/// `query_qos` is the QoS of the query being answered: a reply takes its
/// congestion control and priority from it and its express bit from its own
/// options ([`ReplyMetaOwned::express`]).
fn answer_of<'a>(
    keyexpr: &'a str,
    reply: &'a PendingReply,
    query_qos: wz_session_core::sample::QosLevel,
) -> QueryAnswer<'a> {
    if reply.kind == ReplyKind::Err {
        // UNPACKED. `EncodingHint::packed_id` is the wire word `(id << 1) | has_schema`, while
        // `ErrParts::new` takes the content-type prefix and packs it itself, so the packed word
        // would be shifted twice and put a different content type on the wire. The zenoh-c ABI's
        // Err arm does the same projection.
        let (id, schema) = match reply
            .meta
            .encoding
            .as_ref()
            .map(crate::encoding::OwnedEncoding::view)
        {
            Some(encoding) => (Some(encoding.packed_id >> 1), encoding.schema),
            None => (None, None),
        };
        return ErrParts::new(id, schema, reply.payload.as_slice()).into();
    }
    // One seam carries every metadata arm of a sample ([`ReplyMeta`]), a Put's and a Del's, read
    // in one place with the kind beside it. A Del's attachment is none: its door took and dropped
    // the caller's ([`send_reply`]).
    let meta = reply
        .meta
        .view(reply.attachment.as_ref().map(|a| a.as_slice()), query_qos);
    if reply.kind == ReplyKind::Put {
        AnswerParts::keyed_meta(keyexpr, reply.payload.as_slice(), meta).into()
    } else {
        AnswerParts::keyed_del_meta(keyexpr, meta).into()
    }
}

/// The code `z_query_reply` / `z_query_reply_del` answer for a reply the session's responder
/// staged or refused: `_Z_ERR_KEYEXPR_NOT_MATCH` for a reply keyed outside the query, which the
/// responder judges in the dialect the pico ABI opens its sessions in, zenoh-pico's
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_Z_ERR_KEYEXPR_NOT_MATCH`), so the door judges no
/// key itself. The responder's other refusals are a bound it holds the reply to, which pico's
/// `_z_send_reply` has no answer of its own for: a debug build stops on one rather than
/// answering `Z_OK` for a reply nobody receives.
fn reply_code(staged: Result<(), wz_session_core::query_sink::ReplyError>) -> ZResult {
    match staged {
        Ok(()) => Z_OK,
        Err(wz_session_core::query_sink::ReplyError::KeyExprNotMatch) => Z_ERR_KEYEXPR_NOT_MATCH,
        // A reply the thread that reads the links made with no room on the query's link, which it
        // may not wait for, past the replies the session holds for that link: told as pico's put
        // tells a send its held transmit lock dropped.
        Err(wz_session_core::query_sink::ReplyError::NoRoom) => Z_ERR_TRANSPORT_TX_FAILED,
        Err(refused) => {
            debug_assert!(false, "the session's responder refused a reply: {refused}");
            Z_OK
        }
    }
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
struct Deferred {
    engine: EngineHandle,
    row: QueryRow,
    /// The owned queries that hold this one, one at its escape.
    copies: AtomicU32,
}

impl Deferred {
    /// The keep of the query on `engine` whose row is `row`, held by its one escaped copy.
    fn kept(engine: &EngineHandle, row: QueryRow) -> Self {
        Self {
            engine: *engine,
            row,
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

    /// Answer the query, whose key is `query_key`, now, on its own route, by the row of the keep
    /// ([`answer_by_row`]).
    fn reply(
        &self,
        query_key: &str,
        answer: &mut dyn FnMut(&mut dyn ReplyOut),
    ) -> Result<(), ReplyError> {
        answer_by_row(&self.engine, self.row, query_key, answer)
    }

    /// Whether the session the query came in on has been closed, or is gone.
    fn session_closed(&self) -> bool {
        <crate::session::EngineHold as wz_capi_port::EngineHolder>::handle_closed(&self.engine)
    }
}

impl Drop for Deferred {
    fn drop(&mut self) {
        #[cfg(test)]
        tests::KEEPS_RELEASED.with(|released| released.set(released.get() + 1));
        // A session gone took its keep of the query with its memory.
        if let Some(engine) = self.engine.upgrade() {
            wz_capi_port::SessionApi::release_query(&*engine, self.row);
        }
    }
}

/// What the canon check found of a query's own key ([`QueryMarshal::own_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyVerdict {
    /// Not judged yet.
    Unread,
    /// In canon form.
    Canon,
    /// Refused, with the code the check answered.
    Refused(ZResult),
}

/// How the query a callback is handed is answered and kept while the callback runs, lent to its
/// marshal by the dispatch for the call ([`QueryMarshal::set_call`]): through the session's
/// engine, by the row the engine handed the call ([`RowCall`]).
trait QueryCall {
    /// Write a reply of the query, whose key is `query_key`, through `write`: refused with
    /// [`ReplyError::NoQuery`] where the engine runs no call of the query on this thread.
    fn answer(
        &self,
        query_key: &str,
        write: &mut dyn FnMut(&mut dyn ReplyOut),
    ) -> Result<(), ReplyError>;

    /// Keep the query past the call, its Final held until the keep is released: the row of the
    /// keep, or `None` where the engine finds no query of the call to keep.
    fn keep(&self) -> Result<Option<QueryRow>, Refusal>;

    /// Whether the session the query arrived on has been closed, or is gone.
    fn session_closed(&self) -> bool;
}

/// A callback's query as its engine handed it: the row of the call, on the session the
/// queryable's row keeps weakly, upgraded for each reply and each keep, as zenoh-pico's
/// `z_query_reply` upgrades its query's weak session.
struct RowCall<'a> {
    row: QueryRow,
    session: &'a EngineHandle,
}

impl QueryCall for RowCall<'_> {
    fn answer(
        &self,
        query_key: &str,
        write: &mut dyn FnMut(&mut dyn ReplyOut),
    ) -> Result<(), ReplyError> {
        answer_by_row(self.session, self.row, query_key, write)
    }

    fn keep(&self) -> Result<Option<QueryRow>, Refusal> {
        match self.session.upgrade() {
            Some(engine) => wz_capi_port::SessionApi::keep_query(&*engine, self.row),
            None => Err(Refusal::Closed),
        }
    }

    fn session_closed(&self) -> bool {
        <crate::session::EngineHold as wz_capi_port::EngineHolder>::handle_closed(self.session)
    }
}

/// `call` as a marshal holds it, its lifetime erased.
///
/// # Safety
/// The pointer is not read once the borrow of `call` ends.
unsafe fn lend_call<'a>(call: &'a (dyn QueryCall + 'a)) -> NonNull<dyn QueryCall> {
    let lent = NonNull::from(call);
    // SAFETY: only the lifetime is erased; the caller keeps the pointer inside the borrow.
    unsafe { core::mem::transmute::<NonNull<dyn QueryCall + 'a>, NonNull<dyn QueryCall>>(lent) }
}

/// The owned marshal behind a borrowed `z_loaned_query_t` during one callback.
///
/// Reads the query's keyexpr, parameters and value where the wz [`QueryRef`] holds them for the
/// call, caches the loaned views the accessors hand back, and hands each reply the callback asks
/// for to the query's engine as it is asked for, by the call's row ([`Self::set_call`]).
pub(crate) struct QueryMarshal {
    /// The query's key, where the view holds it for the callback's call, or in the block of a
    /// query kept past it ([`Self::block`]).
    keyexpr: *const str,
    /// The query's parameters, where its key lies.
    parameters: *const [u8],
    /// R311y559 — the query's `(zid, eid, sn)` source triple, in the pico ABI
    /// shape `z_query_source_info` hands back a POINTER to. Stored rather than
    /// synthesised per call for the same reason every cached view here is: the
    /// accessor returns a pointer, and a stack temporary would dangle.
    source_info: Option<crate::pubsub::z_source_info_t>,
    /// The query's ENCODING, if it carried one. A query that carried none lends
    /// the default encoding's constant view rather than a view of its own
    /// (`z_query_encoding`). Held in the marshal and pointed at by
    /// `loaned_encoding` once [`Self::bind`] runs, so it is let go of with the
    /// marshal and costs no allocation of its own.
    encoding: Option<crate::encoding::EncodingState>,
    /// The query's value payload, EMPTY when the query carried no value ext.
    ///
    /// There is deliberately no `has_payload` companion. pico's
    /// `z_query_payload` is `return &..->_value.payload` — it hands back a
    /// pointer unconditionally and lets an empty payload speak for itself
    /// (`vendor/zenoh-pico/src/api/api.c:476`), and the same is true of
    /// `z_query_attachment` (:472). Carrying a presence flag here invites the
    /// accessor to return NULL for absence, which is the one thing a pico
    /// program cannot survive; see the accessors' own docstrings.
    payload: crate::bytes::ByteBuf,
    /// The query's attachment, EMPTY when absent. Same no-presence-flag rule as
    /// [`Self::payload`].
    attachment: crate::bytes::ByteBuf,
    loaned_keyexpr: z_loaned_keyexpr_t,
    loaned_payload: z_loaned_bytes_t,
    loaned_attachment: z_loaned_bytes_t,
    loaned_encoding: crate::encoding::z_loaned_encoding_t,
    /// The request id this query answers — the correlator a DEFERRED reply and
    /// the terminator both need, and the one piece of the query that is not
    /// reachable through any accessor.
    rid: wz_session_core::wire_id::RequestId,
    /// R2594 — the query's QoS, which a DEFERRED reply inherits. Like `rid` it
    /// has no pico accessor; it is carried only so the escaped responder can
    /// seed its replies from it.
    qos: wz_session_core::sample::QosLevel,
    /// How the query is answered and kept while the callback runs ([`QueryCall`]), lent by the
    /// dispatch for the length of the callback this marshal is handed to ([`Self::set_call`]).
    /// `None` on an escaped copy, which asks its held query instead, and on one built outside a
    /// dispatch (a test fixture), which is exactly the case that can neither answer nor be
    /// escaped — see [`clone_query_marshal`].
    ///
    /// It also says whether the session has been closed: a reply on a query whose
    /// session has been closed answers `_Z_ERR_SESSION_CLOSED`, as pico's
    /// `z_query_reply*` do before anything else (`vendor/zenoh-pico/src/api/api.c`,
    /// `_z_session_weak_upgrade_if_open`). Only an ESCAPED query can meet a closed
    /// session: a callback's own query cannot outlive the session it runs on.
    call: Option<NonNull<dyn QueryCall>>,
    /// The session a query is kept on, lent with [`Self::call`] for the callback's call by the
    /// queryable's row, which keeps it weakly ([`queryable_sink`]), as an escape keeps it
    /// ([`Deferred`]).
    session: Option<NonNull<EngineHandle>>,
    /// R2953 — whether the session asked this query of itself: the half of
    /// the query's route the rid alone does not name.
    is_local: bool,
    /// The node at the far end of the link the query came over, when its engine named one
    /// ([`zext_query_get_link_peer`](crate::link_peer::zext_query_get_link_peer)).
    #[cfg(feature = "link-peer")]
    link_peer: Option<wz_session_core::session_zid::SessionZid>,
    /// Present only on an ESCAPED marshal: the query held past its dispatch,
    /// which a reply issued long after it goes through. `None` means this
    /// marshal is the ordinary borrowed one, whose replies go by the call's row
    /// while the callback runs ([`Self::set_call`]). Each escape from a callback
    /// is its own hold (pushing the same query into two channels is legal); a clone of an escaped
    /// marshal is one count more of it ([`Deferred::hold_once_more`]), and the hold is released
    /// with the last of them.
    deferred: Option<Deferred>,
    /// What the canon check found of the query's own key, from the first reply that names it with
    /// the loan [`z_query_keyexpr`] hands out ([`Self::own_key`]): a query is answered with its own
    /// key more often than with any other, and the key does not change while the marshal holds it,
    /// so it is judged once however many replies name it. A `Cell` because the accessors receive
    /// `*const z_loaned_query_t`.
    own_verdict: Cell<KeyVerdict>,
    /// Held for its drop alone: the one block a query kept past its callback copied the bytes
    /// it reads into ([`EscapedParts`]), which its key, parameters, payload, attachment and
    /// schema read; none for a callback's own query, whose bytes are its view's.
    block: Option<crate::bytes::Block>,
}

impl QueryMarshal {
    /// Build the marshal for one inbound query, with its cached views still
    /// UNBOUND — [`Self::bind`] must run once the value has reached its final
    /// address. Splitting the two is load-bearing; see `bind`. Its payload and attachment are
    /// read where the view holds them, as a subscriber's sample's are; an escaped copy copies them
    /// ([`clone_query_marshal`]).
    ///
    /// # Safety
    /// The marshal is dropped before the borrow of `view` ends.
    unsafe fn new(view: &QueryRef<'_>) -> Self {
        // Read where the view holds them, as the payload is: the marshal is dropped before the
        // view's borrow ends, and an escaped copy keeps copies of its own.
        let parameters = view.parameters.unwrap_or_default();
        Self {
            keyexpr: view.keyexpr as *const str,
            parameters: parameters as *const [u8],
            // Absence collapses to EMPTY here, not to a flag: the accessors
            // must hand C a pointer either way (see the field docs).
            payload: view
                .payload
                .map(|payload| crate::bytes::ByteBuf::lent(payload))
                .unwrap_or_default(),
            attachment: view
                .attachment
                .map(|attachment| crate::bytes::ByteBuf::lent(attachment))
                .unwrap_or_default(),
            // Read where the view holds it, as the payload is: the marshal is dropped before the
            // view's borrow ends, and an escaped copy keeps a copy of its own.
            encoding: view
                .encoding
                .map(|(packed_id, schema)| crate::encoding::EncodingState::lent(packed_id, schema)),
            // R311y559 — carried through the SAME projection the sample plane
            // uses, so a `(zid, eid, sn)` read off a query and one read off a
            // sample cannot render differently.
            source_info: view.source_info.map(crate::pubsub::source_info_of),
            loaned_keyexpr: z_loaned_keyexpr_t::borrowed(core::ptr::null(), 0),
            loaned_payload: z_loaned_bytes_t {
                handle: core::ptr::null_mut(),
                _pad: [core::ptr::null_mut(); 3],
            },
            loaned_attachment: z_loaned_bytes_t {
                handle: core::ptr::null_mut(),
                _pad: [core::ptr::null_mut(); 3],
            },
            loaned_encoding: crate::encoding::z_loaned_encoding_t::unbound(),
            rid: view.rid,
            qos: view.qos,
            call: None,
            session: None,
            is_local: view.is_local,
            #[cfg(feature = "link-peer")]
            link_peer: view.link_peer,
            deferred: None,
            own_verdict: Cell::new(KeyVerdict::Unread),
            block: None,
        }
    }

    /// The query's key.
    fn key_text(&self) -> &str {
        // SAFETY: the key lies where the view holds it for as long as the marshal lives
        // (`Self::new`), or in the block the marshal holds (`Self::write_deferred_copy`).
        unsafe { &*self.keyexpr }
    }

    /// The query's parameters.
    fn parameter_bytes(&self) -> &[u8] {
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
        (!self.is_local).then_some(self.rid)
    }

    /// Lend how the query is answered and kept while the callback runs, so this marshal can answer
    /// and be escaped. Called only by the dispatch; a marshal without it does neither, by
    /// construction.
    ///
    /// # Safety
    /// The marshal is dropped before the borrow of `call` ends, as it is before the borrow of the
    /// view it was built from ([`Self::new`]).
    unsafe fn set_call<'a>(&mut self, call: &'a (dyn QueryCall + 'a)) {
        // SAFETY: the caller's contract keeps the pointer inside the borrow, and an escaped copy
        // does not take it (`Self::write_deferred_copy`).
        self.call = Some(unsafe { lend_call(call) });
    }

    /// Lend the session the face's queries are kept on, which an escape holds while the program
    /// holds the query. Called only by the dispatch, with [`Self::set_call`].
    ///
    /// # Safety
    /// The marshal is dropped before the borrow of `session` ends.
    unsafe fn set_session(&mut self, session: &EngineHandle) {
        self.session = Some(NonNull::from(session));
    }

    /// The session the face's queries are kept on, while the dispatch lends it.
    fn session(&self) -> Option<&EngineHandle> {
        // SAFETY: `Self::set_session`'s contract: the pointer is live for as long as this marshal.
        self.session.map(|session| unsafe { &*session.as_ptr() })
    }

    /// How the query is answered and kept, while the dispatch lends it.
    fn call(&self) -> Option<&dyn QueryCall> {
        // SAFETY: `Self::set_call`'s contract: the pointer is live for as long as this marshal.
        self.call.map(|call| unsafe { &*call.as_ptr() })
    }

    /// Whether the session this query arrived on has been closed: the held query's answer for an
    /// escaped copy, the call's while the callback runs.
    fn session_closed(&self) -> bool {
        match self.deferred.as_ref() {
            Some(held) => held.session_closed(),
            None => self.call().is_some_and(|call| call.session_closed()),
        }
    }

    /// What a copy kept past the dispatch copies of this query: the bytes it reads that no row of
    /// the engine lends (its key, its parameters, its payload, its attachment and its encoding's
    /// schema), copied once into one block, as a kept sample's are
    /// ([`crate::pubsub::SampleParts::write_kept`]). Made before the hold is taken, so that no room for
    /// them holds nothing open; refused as zenoh-pico refuses a copy it cannot allocate.
    fn escaped_parts(&self) -> Result<EscapedParts, crate::bytes::NoRoom> {
        let lent = [
            self.key_text().as_bytes(),
            self.parameter_bytes(),
            self.payload.as_slice(),
            self.attachment.as_slice(),
            self.encoding
                .as_ref()
                .and_then(|encoding| encoding.view().schema)
                .unwrap_or_default(),
        ]
        .map(wz_session_core::byte_run::RunRef::of);
        let mut starts = [core::ptr::null::<u8>(); 5];
        let block =
            crate::bytes::Block::kept_parts(&lent, &mut starts).ok_or(crate::bytes::NoRoom)?;
        Ok(EscapedParts { block, starts })
    }

    /// An INDEPENDENT copy answered by its keep — what `z_query_take_from_loaned` hands back — as
    /// a value, for the tests.
    #[cfg(test)]
    fn deep_copy_deferred(&self, held: Deferred, parts: EscapedParts) -> Self {
        let mut copy = core::mem::MaybeUninit::<Self>::uninit();
        // SAFETY: the place is a `Self`'s and holds none, and the copy writes it whole.
        unsafe {
            self.write_deferred_copy(copy.as_mut_ptr(), held, parts);
            copy.assume_init()
        }
    }

    /// An INDEPENDENT copy answered by its keep, as `z_query_take_from_loaned` hands it back,
    /// written at `at`, where it stays, so no frame moves it there: each field written once in
    /// place. It reads what it shows in the block of `parts` ([`Self::escaped_parts`]), which it
    /// holds; its views stay UNBOUND until [`Self::bind`] runs, and it holds nothing the dispatch
    /// lent, its replies going through `held`.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for one and holds none.
    unsafe fn write_deferred_copy(&self, at: *mut Self, held: Deferred, parts: EscapedParts) {
        // The copy is one object every clone of it reads, from any thread: its key is judged
        // here, once, so no reply on it writes the verdict it keeps.
        let _ = self.own_key();
        let EscapedParts { block, starts } = parts;
        let [key_at, parameters_at, payload_at, attachment_at, schema_at] = starts;
        // SAFETY: `kept_parts` wrote each part's bytes at its start of `block`, the key's valid
        // UTF-8 as they were; the copy holds the block, so what it reads there lives as long as it.
        let at_block = |start: *const u8, len: usize| -> &'static [u8] {
            unsafe { core::slice::from_raw_parts(start, len) }
        };
        let key = self.key_text();
        // SAFETY: as `at_block`'s: a copy of the key's bytes.
        let keyexpr =
            unsafe { core::str::from_utf8_unchecked(at_block(key_at, key.len())) } as *const str;
        let parameters = at_block(parameters_at, self.parameter_bytes().len()) as *const [u8];
        // SAFETY (each): the bytes lie in the block the copy holds, unchanged until it is dropped.
        let payload = unsafe {
            crate::bytes::ByteBuf::lent(at_block(payload_at, self.payload.as_slice().len()))
        };
        let attachment = unsafe {
            crate::bytes::ByteBuf::lent(at_block(attachment_at, self.attachment.as_slice().len()))
        };
        let encoding = self.encoding.as_ref().map(|encoding| {
            let view = encoding.view();
            let schema = view.schema.map(|schema| at_block(schema_at, schema.len()));
            // SAFETY: as the payload's.
            unsafe { crate::encoding::EncodingState::lent(view.packed_id, schema) }
        });
        // SAFETY: the caller's: each field is written once through a pointer to it.
        unsafe {
            core::ptr::addr_of_mut!((*at).keyexpr).write(keyexpr);
            core::ptr::addr_of_mut!((*at).parameters).write(parameters);
            core::ptr::addr_of_mut!((*at).encoding).write(encoding);
            core::ptr::addr_of_mut!((*at).source_info).write(self.source_info);
            core::ptr::addr_of_mut!((*at).payload).write(payload);
            core::ptr::addr_of_mut!((*at).attachment).write(attachment);
            core::ptr::addr_of_mut!((*at).loaned_keyexpr)
                .write(z_loaned_keyexpr_t::borrowed(core::ptr::null(), 0));
            core::ptr::addr_of_mut!((*at).loaned_payload).write(z_loaned_bytes_t {
                handle: core::ptr::null_mut(),
                _pad: [core::ptr::null_mut(); 3],
            });
            core::ptr::addr_of_mut!((*at).loaned_attachment).write(z_loaned_bytes_t {
                handle: core::ptr::null_mut(),
                _pad: [core::ptr::null_mut(); 3],
            });
            core::ptr::addr_of_mut!((*at).loaned_encoding)
                .write(crate::encoding::z_loaned_encoding_t::unbound());
            core::ptr::addr_of_mut!((*at).rid).write(self.rid);
            core::ptr::addr_of_mut!((*at).qos).write(self.qos);
            // The COPY carries the held query, which its clones count ([`clone_query_marshal`]) and
            // which says whether its session has since been closed; the call was lent for the
            // callback alone.
            core::ptr::addr_of_mut!((*at).call).write(None);
            core::ptr::addr_of_mut!((*at).session).write(None);
            core::ptr::addr_of_mut!((*at).is_local).write(self.is_local);
            #[cfg(feature = "link-peer")]
            core::ptr::addr_of_mut!((*at).link_peer).write(self.link_peer);
            core::ptr::addr_of_mut!((*at).deferred).write(Some(held));
            // The copy's key holds the bytes this verdict was found of.
            core::ptr::addr_of_mut!((*at).own_verdict).write(Cell::new(self.own_verdict.get()));
            core::ptr::addr_of_mut!((*at).block).write(Some(block));
        }
    }

    /// Point the cached views at this marshal's own fields.
    ///
    /// MUST run only once the marshal sits at its FINAL address, and must not
    /// be folded back into [`Self::new`]. `loaned_payload` / `loaned_attachment` are
    /// borrowed copies of the payloads' words, which hold where their bytes lie, and
    /// `loaned_keyexpr` and `loaned_encoding` point into this marshal, whose
    /// address moves with the struct. `new` returns `Self` by
    /// value, so binding inside it would record `new`'s frame and hand C a
    /// pointer into a dead frame the moment the value is moved out — return-
    /// value optimisation is not a language guarantee and does not save it.
    ///
    /// `loaned_keyexpr._start` would in fact survive (`String::as_ptr` is the
    /// HEAP buffer, which a move does not relocate — the same distinction
    /// [`crate::bytes`] documents), and that asymmetry is exactly what made an
    /// earlier binding-inside-`new` pass its test: the test read only the
    /// keyexpr. Both are bound here so the rule is uniform rather than
    /// per-field reasoning.
    ///
    /// Sibling shapes in this crate, for orientation: `SampleMarshal`
    /// (`pubsub.rs`) is built in the callback frame and never moved; a
    /// queryable's loan is written once in its row, which does not move
    /// (`crate::keyexpr::write_row_loan`). Both reach the same invariant:
    /// bind at the final address.
    fn bind(&mut self) {
        let key = self.key_text();
        self.loaned_keyexpr = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        self.loaned_payload = z_loaned_bytes_t::borrowed(&self.payload);
        self.loaned_attachment = z_loaned_bytes_t::borrowed(&self.attachment);
        if let Some(encoding) = self.encoding.as_ref() {
            self.loaned_encoding.handle =
                encoding as *const crate::encoding::EncodingState as *mut c_void;
        }
    }

    /// The query's own key as a reply names it with the loan [`z_query_keyexpr`] hands out: judged
    /// as [`crate::keyexpr::canon_key`] judges the key of every reply, the first time, and read
    /// from the verdict kept after.
    fn own_key(&self) -> Result<CanonKey<'_>, ZResult> {
        let text = self.key_text();
        match self.own_verdict.get() {
            // SAFETY: the verdict is the canon check's of this text, which the marshal keeps
            // unchanged, or of the bytes a copy's text holds the same of.
            KeyVerdict::Canon => Ok(unsafe { CanonKey::judged_before(text) }),
            KeyVerdict::Refused(code) => Err(code),
            KeyVerdict::Unread => {
                let judged = crate::keyexpr::canon_key(text);
                self.own_verdict.set(match judged {
                    Ok(_) => KeyVerdict::Canon,
                    Err(code) => KeyVerdict::Refused(code),
                });
                judged
            }
        }
    }

    /// The key a reply names, judged: the query's own loan from the verdict [`Self::own_key`]
    /// keeps, any other read where the caller holds it and judged as every door judges a key.
    ///
    /// pico dereferences the key unconditionally (`_z_send_reply` passes it straight into
    /// `_z_declared_keyexpr_intersects`), so a null there is a caller bug that crashes pico; it is
    /// answered `Z_ERR_NULL`, as a key that is not UTF-8 is, rather than replaced by the query's
    /// own key, which would hide the bug.
    ///
    /// # Safety
    /// `keyexpr` is null or a live loaned keyexpr.
    unsafe fn reply_key(
        &self,
        keyexpr: *const z_loaned_keyexpr_t,
    ) -> Result<CanonKey<'_>, ZResult> {
        if core::ptr::eq(keyexpr, &self.loaned_keyexpr) {
            return self.own_key();
        }
        // SAFETY: the caller's.
        let text = unsafe { keyexpr_str(keyexpr) }.ok_or(Z_ERR_NULL)?;
        crate::keyexpr::canon_key(text)
    }

    /// Hand a reply the C callback asked for to the query's engine, by the query's row: the keep's
    /// for an ESCAPED query, whose callback returned long ago, and the call's while the callback
    /// runs. A marshal that has neither, built outside a dispatch, has no route to answer, and a
    /// row the engine runs no call of on this thread (a loaned query answered from another
    /// thread) is refused the same way.
    fn reply(&self, keyexpr: &str, reply: &PendingReply) -> ZResult {
        let answer = answer_of(keyexpr, reply, self.qos);
        // A session gone answers nothing, and the reply is told `Z_OK` as before it was kept.
        let mut staged = Ok(());
        let mut write = |out: &mut dyn ReplyOut| staged = answer.write_to(out);
        // A query kept past its callback is answered now, on its own route, with the Final held
        // until the last of its clones is let go of (`Deferred`).
        let answered = match (self.deferred.as_ref(), self.call()) {
            (Some(held), _) => held.reply(self.key_text(), &mut write),
            (None, Some(call)) => call.answer(self.key_text(), &mut write),
            (None, None) => return crate::result::Z_ERR_GENERIC,
        };
        match answered {
            Ok(()) => reply_code(staged),
            Err(_) => crate::result::Z_ERR_GENERIC,
        }
    }
}

/// Read the marshal behind a loaned query, or `None` if the pointer is null or
/// the marshal is spent (its callback already returned).
///
/// # Safety
/// `query` must be null or a pointer this crate handed to a query callback.
pub(crate) unsafe fn query_marshal<'a>(query: *const z_loaned_query_t) -> Option<&'a QueryMarshal> {
    if query.is_null() {
        return None;
    }
    Some(&*(query as *const QueryMarshal))
}

// --- C closure types -------------------------------------------------------

/// pico `z_closure_query_callback_t`: `void call(z_loaned_query_t*, void*)`.
pub type z_closure_query_callback_t =
    Option<unsafe extern "C" fn(*const z_loaned_query_t, *mut c_void)>;

/// Owned query closure (pico `z_owned_closure_query_t`, 24 B:
/// `{ context, call, drop }` in that field order —
/// `~/zenoh-pico/include/zenoh-pico/api/types.h:730-740`).
#[repr(C)]
pub struct z_owned_closure_query_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_query_callback_t,
    pub(crate) drop: crate::pubsub::z_closure_drop_callback_t,
}

/// Loaned query closure (pico `z_loaned_closure_query_t`), same layout.
#[repr(C)]
pub struct z_loaned_closure_query_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_query_callback_t,
    pub(crate) drop: crate::pubsub::z_closure_drop_callback_t,
}

/// Moved query closure (pico `z_moved_closure_query_t`).
#[repr(C)]
pub struct z_moved_closure_query_t {
    pub(crate) _this: z_owned_closure_query_t,
}

impl z_owned_closure_query_t {
    #[inline]
    fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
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

/// Hand `view` with `row` to a C queryable's closure: the function its row holds, erased, called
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
    view: &QueryRef<'_>,
    row: QueryRow,
    session: &EngineHandle,
) {
    let answering = RowCall { row, session };
    // Never dropped: every part of a borrowed marshal is lent, so its drop would let go of nothing
    // (`QueryMarshal::new`).
    // SAFETY: the marshal is read no later than this call's end, inside the borrows of `view`,
    // `answering` and `session`.
    let mut marshal = core::mem::ManuallyDrop::new(unsafe { QueryMarshal::new(view) });
    // Lent where the marshal lies, so it is not moved again before it is bound.
    // SAFETY: as above.
    unsafe {
        marshal.set_call(&answering);
        marshal.set_session(session);
    }
    // Bind AFTER the move out of `new` — the marshal is at its final
    // address only here. See `QueryMarshal::bind`.
    marshal.bind();
    // SAFETY: the caller's; the marshal outlives the call, and the borrowed query is valid only
    // for its length (pico's contract).
    unsafe {
        crate::ffi::InCallback::call(
            call,
            core::ptr::from_ref::<QueryMarshal>(&marshal).cast::<c_void>(),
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
    if let Some(deferred) = (*marshal).deferred.as_ref() {
        if !deferred.let_go_once() {
            return;
        }
    }
    crate::object_slot::release(marshal);
}

/// Escape a borrowed query into an owned one bound to a deferred responder.
///
/// # Safety
/// `src` must be null or a pointer this crate handed to a query callback.
unsafe fn clone_query_marshal(src: *const z_loaned_query_t) -> Result<*mut c_void, ZResult> {
    let Some(marshal) = query_marshal(src) else {
        return Err(crate::result::Z_ERR_GENERIC);
    };
    // A query kept already is the one object every clone of it holds: one count more of it.
    if let Some(deferred) = marshal.deferred.as_ref() {
        deferred.hold_once_more()?;
        return Ok(src.cast_mut().cast::<c_void>());
    }
    // Only a marshal the DISPATCH built is escaped by a copy: the session it must reply through,
    // held weakly by the copy, and the call the keep is taken through both come from there. A
    // marshal with neither is one this crate built outside a dispatch (a unit-test fixture), and
    // escaping it would produce an owned query with no way to answer, reported as a failure rather
    // than silently handed back.
    let (Some(call), Some(engine)) = (marshal.call(), marshal.session()) else {
        return Err(crate::result::Z_ERR_GENERIC);
    };
    // The place is taken before the copies and the hold, so a full pool refuses the escape and
    // holds nothing open.
    let Some(slot) = crate::object_slot::Slot::take(crate::object_slot::Kind::Query) else {
        return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    };
    // The copies are made before the hold, so no room for them holds nothing open; a refused hold
    // lets the copies go with the place, at the one refusal below.
    let escaped = match marshal.escaped_parts() {
        Ok(parts) => keep_escaped(call, engine).map(|held| (held, parts)),
        Err(no_room) => Err(no_room.code()),
    };
    let (held, parts) = escaped?;
    // SAFETY: the copy writes a whole `QueryMarshal` at the slot's place.
    let owned = unsafe { slot.fill_in_place(|at| marshal.write_deferred_copy(at, held, parts)) };
    (*owned).bind();
    Ok(owned.cast::<c_void>())
}

/// The hold of the call's query an escaped copy keeps, taken through `call` inside the C
/// callback, the copy holding `engine` weakly. R2953: the hold is taken HERE, inside the callback,
/// the handler job every terminator job of its drain batch runs after, which is what makes the hold
/// visible to the job it must suppress; one hold per escape. A keep the session has no row for is
/// pico's failed allocation of the copy, and a query the engine cannot keep is not escaped.
fn keep_escaped(call: &dyn QueryCall, engine: &EngineHandle) -> Result<Deferred, ZResult> {
    match call.keep() {
        Ok(Some(row)) => Ok(Deferred::kept(engine, row)),
        Ok(None) => Err(crate::result::Z_ERR_GENERIC),
        Err(Refusal::Closed) => Err(Z_ERR_SESSION_CLOSED),
        Err(_) => Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY),
    }
}

crate::abi::impl_boxed_element!(
    z_owned_query_t,
    z_moved_query_t,
    z_loaned_query_t,
    16,
    free_query_marshal,
    clone_query_marshal,
    z_internal_query_null,
    z_internal_query_check,
    z_query_loan,
    z_query_loan_mut,
    z_query_move,
    z_query_take,
    z_query_drop,
    z_query_take_from_loaned
);

// --- closure_query exports -------------------------------------------------

crate::abi::impl_closure_doors!(
    z_owned_closure_query_t,
    z_loaned_closure_query_t,
    z_moved_closure_query_t,
    z_closure_query_callback_t,
    *mut z_loaned_query_t,
    z_closure_query,
    z_closure_query_call,
    z_internal_closure_query_null,
    z_internal_closure_query_check,
    z_closure_query_loan,
    z_closure_query_move
);

/// Take an owned query closure out of `src` into `dst` (pico
/// `z_closure_query_take`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_take(
    dst: *mut z_owned_closure_query_t,
    src: *mut z_moved_closure_query_t,
) {
    crate::abi::obj_move(dst.cast(), src.cast(), &crate::abi::CLOSURE);
}

/// Drop an owned query closure that was never declared (pico
/// `z_closure_query_drop`): run the C `drop(context)` and null the struct.
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_drop(closure: *mut z_moved_closure_query_t) {
    crate::abi::closure_drop(closure.cast());
}

// --- queryable options -----------------------------------------------------

/// Queryable options (pico `z_queryable_options_t`).
///
/// `{ bool complete; }` — the `allowed_origin` field exists only under
/// `Z_FEATURE_LOCAL_QUERYABLE`, which pico defaults to **0**
/// (`~/zenoh-pico/CMakeLists.txt:353`), so the default-config layout is this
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
static QUERYABLE_DEFAULTS: Defaults =
    Defaults::of::<z_queryable_options_t>(crate::option_defaults::image!(&[
        #[cfg(feature = "locality-options-query")]
        preset!(
            z_queryable_options_t,
            allowed_origin: crate::locality::z_locality_t = crate::locality::Z_LOCALITY_ANY
        ),
    ]));

/// Fill default queryable options (pico `z_queryable_options_default`):
/// `complete = false`, the incomplete default, and with `locality-options-query` an
/// `allowed_origin` of `Z_LOCALITY_ANY`.
#[no_mangle]
pub unsafe extern "C" fn z_queryable_options_default(options: *mut z_queryable_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &QUERYABLE_DEFAULTS) };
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
static REPLY_DEFAULTS: Defaults =
    Defaults::of::<z_query_reply_options_t>(crate::option_defaults::image!(&[
        preset!(z_query_reply_options_t, priority: z_priority_t = crate::qos::Z_PRIORITY_DEFAULT),
        preset!(
            z_query_reply_options_t,
            congestion_control: z_congestion_control_t = crate::qos::Z_CONGESTION_CONTROL_BLOCK
        ),
    ]));

/// Fill default reply options (pico `z_query_reply_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_options_default(options: *mut z_query_reply_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &REPLY_DEFAULTS) };
}

/// Del-reply options (pico `z_query_reply_del_options_t`,
/// `api/types.h:352-361`) — the reply options without the encoding (a Del
/// carries no payload to encode).
///
/// The `attachment` is accepted and dropped, and that is UPSTREAM PARITY rather
/// than a wz gap: `_z_push_body_encode` computes `has_attachment` as
/// `pshb->_is_put && _z_bytes_check(..)` (`src/protocol/codec/message.c:263`),
/// so pico's own `z_query_reply_del` — which passes `opts.attachment` into
/// `_z_send_reply` with `Z_SAMPLE_KIND_DELETE` (`src/api/api.c:2208-2212`) —
/// encodes a Del body that carries no attachment ext either. Both libraries
/// take the value, free it, and put nothing on the wire.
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

/// What `z_query_reply_del_options_t` sends beside a Del reply ([`SendFacts`]): its attachment is
/// read so that it is spent, and the Del body carries none.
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
static REPLY_DEL_DEFAULTS: Defaults = Defaults::of::<z_query_reply_del_options_t>(
    crate::option_defaults::image!(&[
        preset!(z_query_reply_del_options_t, priority: z_priority_t = crate::qos::Z_PRIORITY_DEFAULT),
        preset!(
            z_query_reply_del_options_t,
            congestion_control: z_congestion_control_t = crate::qos::Z_CONGESTION_CONTROL_BLOCK
        ),
    ]),
);

/// Fill default del-reply options (pico `z_query_reply_del_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_del_options_default(
    options: *mut z_query_reply_del_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &REPLY_DEL_DEFAULTS) };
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
static REPLY_ERR_DEFAULTS: Defaults = Defaults::of::<z_query_reply_err_options_t>(&[]);

/// Fill default err-reply options (pico `z_query_reply_err_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_err_options_default(
    options: *mut z_query_reply_err_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &REPLY_ERR_DEFAULTS) };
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
unsafe fn queryable_order(
    callback: *mut c_void,
    options: *const c_void,
    engine: &crate::session::EngineHold,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Order {
    // SAFETY: the caller's: a valid moved query closure, nulled once adopted, as pico nulls it.
    let closure = unsafe {
        let owned = &mut (*callback.cast::<z_moved_closure_query_t>())._this;
        let closure = CQueryClosure::uncounted(owned.context, owned.call, owned.drop);
        *owned = z_owned_closure_query_t::null_value();
        closure
    };
    // SAFETY: the caller's: null or a queryable's options.
    let (complete, allowed_origin) = unsafe { queryable_asks(options.cast()) };
    wz_capi_port::EntityOrder::queryable(
        allowed_origin,
        complete,
        false,
        queryable_sink(closure, crate::session::EngineHold::downgrade(engine), then),
    )
}

/// What a queryable's options ask for: whether it answers completely, and whose queries it
/// answers. NULL options ask for what `z_queryable_options_default` writes. Typed, so the reads
/// are of the options type and not of the type-erased order's pointer.
///
/// # Safety
/// `options` null or a queryable's options.
unsafe fn queryable_asks(
    options: *const z_queryable_options_t,
) -> (bool, wz_session_core::locality::Locality) {
    if options.is_null() {
        (false, crate::locality::default_locality!("local-queryable"))
    } else {
        ((*options).complete, (*options).allowed_origin())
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
pub(crate) static QUERYABLE_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    own: wz_capi_port::OwnPrefix::NonWild,
    on_callers_key: false,
    retraction: crate::door::Retraction::ByRole,
    lends_key: true,
    door: crate::refusal::Door::Entity,
    order: queryable_order,
};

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
        existing: Option<&crate::keyexpr::DeclaredKeyexpr>,
        complete: bool,
        sink: crate::session::Queryable,
        links: wz_session_core::link_restriction::LinkRestriction,
    ) -> Result<Self, ZResult> {
        Self::declare_as(session, keyexpr, existing, complete, false, sink, links)
    }

    /// Declare the queryable of a history cache on `keyexpr`, answered by `sink` and incomplete,
    /// on the links of `links`: it takes a row the session's open kept for caches while the
    /// session's share of them has one (`MAX_HISTORY_QUERYABLES`).
    #[cfg(feature = "advanced")]
    pub(crate) fn declare_cache(
        session: crate::write_filter::PicoSession<'_>,
        keyexpr: &str,
        sink: crate::session::Queryable,
        links: wz_session_core::link_restriction::LinkRestriction,
    ) -> Result<Self, ZResult> {
        Self::declare_as(session, keyexpr, None, false, true, sink, links)
    }

    /// Declare a queryable on `keyexpr` answered by `sink` on the links of `links`, a history
    /// cache's with `history`.
    fn declare_as(
        session: crate::write_filter::PicoSession<'_>,
        keyexpr: &str,
        existing: Option<&crate::keyexpr::DeclaredKeyexpr>,
        complete: bool,
        history: bool,
        sink: crate::session::Queryable,
        links: wz_session_core::link_restriction::LinkRestriction,
    ) -> Result<Self, ZResult> {
        // Declared as pico declares its own (`z_declare_queryable` with NULL options):
        // the default origin.
        let row = crate::door::declare_by(
            &QUERYABLE_FACTS,
            session.engine,
            Some(session.mode),
            keyexpr,
            existing,
            None,
            wz_capi_port::EntityOrder::queryable(
                crate::locality::default_locality!("local-queryable"),
                complete,
                history,
                sink,
            ),
            wz_session_core::link_restriction::EntityLinks::of(links),
        )?
        .id;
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
            feature = "connectivity",
            feature = "time-base"
        )
    ))]
    pub(crate) fn row(&self) -> wz_capi_port::EntityRow {
        self.row
    }

    /// Retract the queryable from `engine`, the session it was declared on: once, by its owner,
    /// which lets go of it with this.
    pub(crate) fn retract(self, engine: &crate::session::EngineHold) {
        wz_capi_port::SessionApi::undeclare_entity(
            crate::session::EngineHold::as_ref(engine),
            self.row,
        );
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
    crate::door::declare(
        &QUERYABLE,
        zs,
        queryable.cast(),
        keyexpr,
        callback.cast(),
        options.cast(),
    )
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
    crate::door::declare(
        &BACKGROUND_QUERYABLE,
        zs,
        core::ptr::null_mut(),
        keyexpr,
        callback.cast(),
        options.cast(),
    )
}

/// The queryable door's row.
pub(crate) static QUERYABLE: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_queryable_t>(),
    declare: crate::door::Declare::Entity(&QUERYABLE_FACTS),
    background: false,
};

/// A history cache's queryable declared through the queryable door (a replay publisher's): the
/// door's facts, its order marked a cache's, so it takes a row the session's open kept for caches
/// while the session's share of them has one (`MAX_HISTORY_QUERYABLES`).
#[cfg(feature = "replay-cache")]
pub(crate) static HISTORY_QUERYABLE_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    own: wz_capi_port::OwnPrefix::NonWild,
    on_callers_key: false,
    retraction: crate::door::Retraction::ByRole,
    lends_key: true,
    door: crate::refusal::Door::Entity,
    order: history_queryable_order,
};

/// [`queryable_order`] of a history cache's queryable.
///
/// # Safety
/// [`queryable_order`]'s.
#[cfg(feature = "replay-cache")]
unsafe fn history_queryable_order(
    callback: *mut c_void,
    options: *const c_void,
    engine: &crate::session::EngineHold,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Order {
    // SAFETY: the caller's, which are `queryable_order`'s.
    unsafe { queryable_order(callback, options, engine, then) }.history_cache()
}

/// The row of the door a history cache's queryable is declared by.
#[cfg(feature = "replay-cache")]
pub(crate) static HISTORY_QUERYABLE: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_queryable_t>(),
    declare: crate::door::Declare::Entity(&HISTORY_QUERYABLE_FACTS),
    background: false,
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
        zs,
        queryable.cast(),
        keyexpr,
        callback.cast(),
        options.cast(),
    )
}

/// The background queryable door's row.
pub(crate) static BACKGROUND_QUERYABLE: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_queryable_t>(),
    // No handle will undeclare it: the row keeps the closure until the session's close lets it go.
    declare: crate::door::Declare::Entity(&QUERYABLE_FACTS),
    background: true,
};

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

// --- loaned-query accessors ------------------------------------------------

/// Borrow the query's keyexpr (pico `z_query_keyexpr`).
#[no_mangle]
pub unsafe extern "C" fn z_query_keyexpr(
    query: *const z_loaned_query_t,
) -> *const z_loaned_keyexpr_t {
    match query_marshal(query) {
        Some(marshal) => &marshal.loaned_keyexpr as *const z_loaned_keyexpr_t,
        None => core::ptr::null(),
    }
}

/// Write the query's selector parameters into `parameters` as a view string
/// (pico `z_query_parameters`). A query with no parameters segment yields an
/// empty (not null) view, matching pico.
#[no_mangle]
pub unsafe extern "C" fn z_query_parameters(
    query: *const z_loaned_query_t,
    parameters: *mut z_view_string_t,
) {
    let _ = guarded(|| {
        if parameters.is_null() {
            return Z_OK;
        }
        let (start, len) = match query_marshal(query) {
            Some(marshal) => (
                marshal.parameter_bytes().as_ptr(),
                marshal.parameter_bytes().len(),
            ),
            None => (core::ptr::null(), 0),
        };
        (*parameters) = z_view_string_t {
            _start: start,
            _len: len,
            _pad: [0; 2],
        };
        Z_OK
    });
}

/// Borrow the query's value payload (pico `z_query_payload`). A payload-less
/// query yields a valid pointer to an EMPTY payload, never null; null is
/// reserved for an invalid `query` pointer.
///
/// This is pico's contract, read off its implementation:
/// `z_query_payload` is `return &_Z_RC_IN_VAL(query)->_value.payload`
/// (`vendor/zenoh-pico/src/api/api.c:476`) — an unconditional address-of, with
/// no presence check anywhere. The neighbouring `z_query_source_info` (:478-481)
/// DOES do `_z_source_info_check(info) ? info : NULL`, so pico's own getters are
/// asymmetric on purpose, and reading the shape off the wrong sibling is how
/// this diverged.
///
/// The divergence was not cosmetic. Real pico programs call this getter
/// unconditionally — `examples/unix/c11/z_queryable.c` does
/// `z_bytes_to_string(z_query_payload(query), &payload_string)` and only THEN
/// tests `z_string_len(...) > 0`. Returning null made `z_bytes_to_string` fail,
/// which leaves the caller's stack-allocated `z_owned_string_t` UNINITIALIZED,
/// and the very next line loans it: the upstream queryable example aborted on
/// a garbage handle the moment a real `z_get` reached it. An absent payload is
/// an empty payload, and the C side must be able to say so without a crash.
#[no_mangle]
pub unsafe extern "C" fn z_query_payload(
    query: *const z_loaned_query_t,
) -> *const z_loaned_bytes_t {
    match query_marshal(query) {
        Some(marshal) => &marshal.loaned_payload as *const z_loaned_bytes_t,
        None => core::ptr::null(),
    }
}

/// Which replies this query accepts (pico `z_query_accepts_replies`,
/// `vendor/zenoh-pico/src/api/api.c` @ `_anyke ? Z_REPLY_KEYEXPR_ANY`): read from the
/// parameters as zenoh-pico reads them, the reading the session's responder judges a reply by
/// before [`z_query_reply`] answers [`Z_ERR_KEYEXPR_NOT_MATCH`]. Read on each call rather than
/// kept: a C queryable asks it seldom, and a kept flag is one more fact every copy of the query
/// carries. A null / spent query reports `MATCHING_QUERY`, the conservative answer (pico would
/// dereference and crash).
#[no_mangle]
pub unsafe extern "C" fn z_query_accepts_replies(
    query: *const z_loaned_query_t,
) -> z_reply_keyexpr_t {
    crate::ffi::guard_val(|| match query_marshal(query) {
        Some(marshal) if parameters_has_anyke(marshal.parameter_bytes()) => Z_REPLY_KEYEXPR_ANY,
        _ => Z_REPLY_KEYEXPR_MATCHING_QUERY,
    })
}

/// Borrow the query's attachment (pico `z_query_attachment`). An attachment-less
/// query yields a valid pointer to an EMPTY attachment, never null; null is
/// reserved for an invalid `query` pointer.
///
/// Same contract and same reasoning as [`z_query_payload`]: pico's getter is
/// `return &_Z_RC_IN_VAL(query)->_attachment` with no presence check
/// (`vendor/zenoh-pico/src/api/api.c:472`). Fixed together with its sibling
/// rather than only the one a running example happened to crash on — the two
/// had the identical shape, so a caller that reads the attachment
/// unconditionally would have hit the identical uninitialized-owned-struct
/// abort.
#[no_mangle]
pub unsafe extern "C" fn z_query_attachment(
    query: *const z_loaned_query_t,
) -> *const z_loaned_bytes_t {
    match query_marshal(query) {
        Some(marshal) => &marshal.loaned_attachment as *const z_loaned_bytes_t,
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
/// until it left are read and kept, each handed once the link owes nothing. The session holds at most `MAX_PENDING_REPLIES` such replies, together the
/// bytes of one reply of `MAX_REPLY_PAYLOAD_BYTES`: one past them is not sent and is answered
/// `_Z_ERR_TRANSPORT_TX_FAILED`. To answer more than that from the reader's context, keep the
/// query (`z_query_clone`) and reply outside the callback, where a reply waits for its link's room.
///
/// R311y562 — of `options`, `attachment`, `encoding`, `timestamp` AND
/// `source_info` are all honoured now. `congestion_control` / `priority` are
/// documented ignored by pico itself: a reply takes both from the query.
/// `is_express` is READ, and it is the reply's express bit: pico builds the
/// reply's QoS from it and the query's congestion control and priority
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_n_qos_create(is_express,`).
/// It stood here as a NAMED DIVERGENCE ("wz's [`ReplyOut`] has no express arm on
/// any reply form"), which stopped being true when [`ReplyMeta::with_qos`] landed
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

/// The reply of `kind` a door was moved: its payload and what its options moved in, each consumed
/// whatever this answers (pico's "z_move consumes on all paths"), read with the options' stamps
/// and express bit through the door's row of [`SendFacts`] ([`SendParts::of`]). Refused for a Put or
/// an Err with no payload, and for one moved out of a callback's sample with no room for its copy.
/// Out of line: the options' parts lie in this frame, given back before the reply is sent.
///
/// # Safety
/// As [`send_reply`]'s, of `payload`, `options` and `facts`.
#[inline(never)]
unsafe fn take_reply(
    kind: ReplyKind,
    payload: *mut z_moved_bytes_t,
    options: *const c_void,
    facts: &'static SendFacts,
) -> Result<PendingReply, ZResult> {
    let payload = crate::pubsub::take_moved_bytes(payload);
    let mut parts = SendParts::of(options, facts);
    // A Del's attachment is let go with the parts: its body carries none.
    let attachment = if kind == ReplyKind::Put {
        parts.take_attachment()
    } else {
        Ok(None)
    };
    // A payload or an attachment moved out of a callback's sample is copied; with no room for
    // the copy the reply is refused, every moved argument consumed all the same.
    let payload = match payload {
        Ok(Some(payload)) => payload,
        Ok(None) if kind == ReplyKind::Del => crate::bytes::ByteBuf::new(),
        Ok(None) => return Err(Z_ERR_NULL),
        Err(no_room) => return Err(no_room.code()),
    };
    let attachment = attachment.map_err(|no_room| no_room.code())?;
    Ok(PendingReply {
        kind,
        payload,
        attachment,
        meta: ReplyMetaOwned {
            encoding: parts.take_encoding(),
            timestamp: parts.timestamp.take(),
            source_info: parts.source_info.take(),
            express: parts.is_express,
        },
    })
}

/// The one body of the three reply doors, zenoh-pico's `_z_send_reply` and `_z_send_reply_err`,
/// over the reply's `kind`: what the door was moved is consumed first ([`take_reply`]); then the
/// query the reply answers, refused on a closed session, the key a sample names judged in canon
/// form and against the query's, and the reply handed to the query's responder. An Err names no
/// key (`keyexpr` is not read) and goes out under the query's own. A Del carries no attachment,
/// as a Del body encodes
/// none (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `has_attachment`): the caller's is
/// taken and dropped, as pico's is. Out of line so that no door holds a copy of it.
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
        let reply = match take_reply(kind, payload, options, facts) {
            Ok(reply) => reply,
            Err(code) => return code,
        };
        let Some(marshal) = query_marshal(query) else {
            return Z_EINVAL;
        };
        // pico refuses a reply on a closed session before reading anything else; what the door was
        // moved is consumed all the same, so none of it leaks.
        if marshal.session_closed() {
            return Z_ERR_SESSION_CLOSED;
        }
        let query_key = marshal.key_text();
        if kind == ReplyKind::Err {
            return marshal.reply(query_key, &reply);
        }
        // A reply's key not in canon form is refused as every door refuses one, before it is
        // judged against the query.
        let key = match marshal.reply_key(keyexpr) {
            Ok(key) => key,
            Err(code) => return code,
        };
        // Whether the key is one the query accepts is the session's responder's to say, in the
        // dialect the pico ABI opens its sessions in ([`reply_code`]).
        marshal.reply(key.as_str(), &reply)
    })
}

/// The query's ENCODING (pico `z_query_encoding`): the DEFAULT encoding when the
/// query carried none.
///
/// pico's `_z_query_t` holds the encoding of the query's VALUE by value, the null
/// encoding when the query carried none, and its accessor answers that value's
/// address, never NULL (`vendor/zenoh-pico/src/api/api.c` @
/// `return &_Z_RC_IN_VAL(query)->_value.encoding;`).
#[no_mangle]
pub unsafe extern "C" fn z_query_encoding(
    query: *const z_loaned_query_t,
) -> *const crate::encoding::z_loaned_encoding_t {
    if query.is_null() {
        return core::ptr::null();
    }
    let marshal = &*(query as *const QueryMarshal);
    if marshal.encoding.is_none() {
        return crate::encoding::z_encoding_loan_default();
    }
    &marshal.loaned_encoding as *const crate::encoding::z_loaned_encoding_t
}

/// Borrow a query's source info, or NULL when it carried none (pico
/// `z_query_source_info`).
///
/// R311y559 — a symbol the census found missing. NULL for absent is the
/// contract, not an error path, exactly as on
/// [`crate::pubsub::z_sample_source_info`].
///
/// # Safety
/// `query` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_source_info(
    query: *const z_loaned_query_t,
) -> *const crate::pubsub::z_source_info_t {
    crate::ffi::guard_val(|| match query_marshal(query) {
        Some(marshal) => match marshal.source_info.as_ref() {
            Some(info) => info as *const crate::pubsub::z_source_info_t,
            None => core::ptr::null(),
        },
        None => core::ptr::null(),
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
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a live loaned
/// query.
#[no_mangle]
pub unsafe extern "C" fn z_query_clone(
    dst: *mut z_owned_query_t,
    this_: *const z_loaned_query_t,
) -> ZResult {
    crate::abi::element_copy_into(
        dst.cast(),
        this_.cast(),
        <z_owned_query_t>::facts(),
        <z_owned_query_t>::keep_copy,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// A reply the thread that reads the links made with no room on the query's link answers
    /// pico's transmit failure, and one keyed outside the query its key refusal. Turned red by a
    /// reply with no room answered `Z_OK`, which tells the program of a reply nobody receives.
    #[test]
    fn a_reply_with_no_room_answers_the_transmit_failure() {
        use wz_session_core::query_sink::ReplyError;
        assert_eq!(
            reply_code(Err(ReplyError::NoRoom)),
            Z_ERR_TRANSPORT_TX_FAILED
        );
        assert_eq!(
            reply_code(Err(ReplyError::KeyExprNotMatch)),
            Z_ERR_KEYEXPR_NOT_MATCH
        );
        assert_eq!(reply_code(Ok(())), Z_OK);
    }

    /// A call that writes each reply into the responder it lends, as the engine writes a reply
    /// by a call's row into the dispatch's, and keeps nothing.
    struct Tapped<'a>(core::cell::RefCell<&'a mut dyn ReplyOut>);

    impl QueryCall for Tapped<'_> {
        fn answer(
            &self,
            _query_key: &str,
            write: &mut dyn FnMut(&mut dyn ReplyOut),
        ) -> Result<(), ReplyError> {
            write(&mut **self.0.borrow_mut());
            Ok(())
        }
        fn keep(&self) -> Result<Option<QueryRow>, Refusal> {
            Ok(None)
        }
        fn session_closed(&self) -> bool {
            false
        }
    }

    /// Run `call` with `marshal` answering into `out`, as the dispatch lends a callback's query
    /// how it is answered for the call, and with nothing lent after.
    fn answer_with(
        marshal: &mut QueryMarshal,
        out: &mut dyn ReplyOut,
        call: impl FnOnce(&QueryMarshal),
    ) {
        let tapped = Tapped(core::cell::RefCell::new(out));
        // SAFETY: the call is taken back below, before `tapped` goes.
        marshal.call = Some(unsafe { lend_call(&tapped) });
        call(marshal);
        marshal.call = None;
    }

    /// A queryable's options are read for what they ask: NULL asks for the default (incomplete,
    /// the build's default origin), and a filled struct's `complete` and, with
    /// `locality-options-query`, its `allowed_origin` reach the order. Turned red by a
    /// `queryable_asks` that answers `false` for `complete` or ignores `allowed_origin`.
    #[test]
    fn a_queryables_options_are_read_for_what_they_ask() {
        // SAFETY: null options.
        let (complete, origin) = unsafe { queryable_asks(core::ptr::null()) };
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
        let (complete, origin) = unsafe { queryable_asks(&options) };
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

    /// The cached views must point at THIS marshal's own fields — the address
    /// invariant `bind` exists to establish.
    ///
    /// Regression gate for the bug an earlier cut shipped: `QueryMarshal::new`
    /// bound `loaned_payload.handle` to `&self.payload` — the address of the
    /// `Vec` STRUCT — and then returned `Self` BY VALUE, so the handle pointed
    /// into `new`'s dead frame and `z_query_payload` handed C a `Vec`
    /// reconstructed from freed stack. `loaned_keyexpr` hid it (`String::as_ptr`
    /// is the heap buffer, which a move does not relocate) and the wire test
    /// reads only the keyexpr, so the suite stayed green over UB.
    ///
    /// This asserts the ADDRESS, not the bytes, and that distinction is the
    /// whole point: reading a dangling handle is UB that routinely *appears* to
    /// work — a read-back assertion was tried first and passed even with the bug
    /// deliberately restored, because the dead frame still held the old `Vec`.
    /// The address invariant is deterministic and fails the instant `bind` runs
    /// anywhere but the final location.
    /// pico's `_anyke` is a SELECTOR PARAMETER, not a wire field, and the
    /// boundary rules are what make it a parse rather than a substring search.
    /// Ported from `~/zenoh-pico/src/utils/query_params.c:46-70`.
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

    /// A query whose only content is its selector parameters.
    struct ParamsQuery {
        parameters: Vec<u8>,
    }

    impl ParamsQuery {
        fn record(&self) -> QueryRef<'_> {
            QueryRef {
                parameters: Some(&self.parameters),
                ..QueryRef::new(7, "a/b", wz_session_core::sample::QosLevel::DEFAULT)
            }
        }
    }

    /// zenoh-pico's reading of a bare `_anyke` as its source spells it
    /// (`vendor/zenoh-pico/src/utils/query_params.c` @ `bool _z_parameters_has_anyke(`): every
    /// occurrence of the token whose left is the list's start or a `;` and whose right is its end
    /// or a `;`, the search going on past the token and one byte more. The oracle the door's
    /// answers are held to.
    fn pico_has_anyke(parameters: &[u8]) -> bool {
        const TOKEN: &[u8] = b"_anyke";
        let mut start = 0usize;
        while let Some(found) = parameters[start..]
            .windows(TOKEN.len())
            .position(|window| window == TOKEN)
        {
            let at = start + found;
            let left = at == 0 || parameters[at - 1] == b';';
            let right =
                at + TOKEN.len() == parameters.len() || parameters[at + TOKEN.len()] == b';';
            if left && right {
                return true;
            }
            start = at + TOKEN.len() + 1;
            if start > parameters.len() {
                break;
            }
        }
        false
    }

    /// A [`StagesReplies`](wz_session_core::reply_stage::StagesReplies) that takes every reply and
    /// counts it.
    #[derive(Default)]
    struct CountStaged(usize);

    impl wz_session_core::reply_stage::StagesReplies for CountStaged {
        fn stage_reply(
            &mut self,
            _parts: wz_session_core::reply_stage::ReplyParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.0 += 1;
            Ok(())
        }
    }

    /// The door judges no reply key: the session's responder, reading the query's parameters in
    /// zenoh-pico's dialect, does, and the door answers its verdict. Over every list of one to
    /// three segments drawn from the shapes on which zenoh-pico's byte scan and zenoh's key split
    /// part (a valued flag, a prefix, a suffix, an `&` list, an empty segment), with and without a
    /// trailing `;`, and a list that is not UTF-8: a reply under the query's key is staged, one off
    /// it is staged where zenoh-pico finds a bare `_anyke` and answered `Z_ERR_KEYEXPR_NOT_MATCH`,
    /// staging nothing, where it does not, and `z_query_accepts_replies` answers the same reading.
    /// Turned red by the responder reading zenoh's dialect (`\xff;_anyke`, `_anyke=true`), or by
    /// `reply_code` answering `Z_OK` for a refusal.
    #[test]
    fn the_door_answers_the_responders_verdict_as_pico_does() {
        use wz_session_core::reply_acceptance::{ReplyKeyDialect, ReplyKeyExpr};
        let segments: [&[u8]; 10] = [
            b"_anyke",
            b"_anyke=",
            b"_anyke=true",
            b"x_anyke",
            b"_anykex",
            b"a=1",
            b"",
            b"_anyke&b=2",
            b"b=2&_anyke",
            b"_max=5",
        ];
        let mut lists: Vec<Vec<u8>> = Vec::new();
        for a in segments {
            lists.push(a.to_vec());
            for b in segments {
                lists.push([a, b].join(&b';'));
                for c in segments {
                    lists.push([a, b, c].join(&b';'));
                }
            }
        }
        let trailing: Vec<Vec<u8>> = lists
            .iter()
            .map(|l| [l.as_slice(), b";".as_slice()].concat())
            .collect();
        lists.extend(trailing);
        lists.push(b"\xff;_anyke".to_vec());
        lists.push(b"\xff;_anyke=1".to_vec());

        let mut flagged = 0usize;
        for list in &lists {
            let shown = String::from_utf8_lossy(list);
            let anyke = pico_has_anyke(list);
            flagged += usize::from(anyke);
            let asked = ParamsQuery {
                parameters: list.clone(),
            };
            let query = asked.record();
            // SAFETY: the marshal is dropped before `asked`.
            let mut marshal = unsafe { QueryMarshal::new(&query) };
            marshal.bind();
            let mut staged = CountStaged::default();
            let mut responder = wz_session_core::query::QueryResponder::borrowing(
                query.rid,
                query.keyexpr,
                ReplyKeyExpr::from_parameter_bytes_in(ReplyKeyDialect::Pico, Some(list)),
                query.qos,
                &mut staged,
            );
            answer_with(&mut marshal, &mut responder, |marshal| unsafe {
                let query = marshal as *const QueryMarshal as *const z_loaned_query_t;
                let mut own: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    crate::keyexpr::z_view_keyexpr_from_str(&mut own, c"a/b".as_ptr()),
                    Z_OK
                );
                let mut other: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    crate::keyexpr::z_view_keyexpr_from_str(&mut other, c"z/k".as_ptr()),
                    Z_OK
                );
                assert_eq!(
                    z_query_accepts_replies(query),
                    if anyke {
                        Z_REPLY_KEYEXPR_ANY
                    } else {
                        Z_REPLY_KEYEXPR_MATCHING_QUERY
                    },
                    "{shown:?}"
                );
                let own = crate::keyexpr::z_view_keyexpr_loan(&own);
                assert_eq!(z_query_reply_del(query, own, core::ptr::null()), Z_OK);
                let other = crate::keyexpr::z_view_keyexpr_loan(&other);
                assert_eq!(
                    z_query_reply_del(query, other, core::ptr::null()),
                    if anyke { Z_OK } else { Z_ERR_KEYEXPR_NOT_MATCH },
                    "{shown:?}"
                );
            });
            drop(responder);
            assert_eq!(staged.0, 1 + usize::from(anyke), "{shown:?}");
        }
        assert!(
            flagged > 0 && flagged < lists.len(),
            "the corpus holds both answers: {flagged} of {}",
            lists.len()
        );
        assert!(pico_has_anyke(b"\xff;_anyke") && !pico_has_anyke(b"_anyke=true"));
    }
    #[test]
    fn bind_points_the_cached_views_at_this_marshals_own_fields() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: b"value-payload".to_vec(),
            attachment: b"att".to_vec(),
        };
        // Exactly the shape `marshal_query` uses: construct, move out
        // of `new`, then bind at the final address.
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();

        assert_eq!(
            marshal.loaned_payload.handle as usize,
            marshal.payload.as_slice().as_ptr() as usize,
            "the cached payload view must read THIS marshal's payload"
        );
        assert_eq!(
            marshal.loaned_attachment.handle as usize,
            marshal.attachment.as_slice().as_ptr() as usize,
            "the cached attachment view must read THIS marshal's attachment"
        );
        assert_eq!(
            marshal.loaned_keyexpr._start as usize,
            view.keyexpr.as_ptr() as usize,
            "the cached keyexpr view must address the key where the view holds it, uncopied"
        );

        // The accessors built on those views resolve to the query's bytes.
        let query = &marshal as *const QueryMarshal as *const z_loaned_query_t;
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

    /// A [`ReplyOut`] that keeps the responder it was last named, as the session's responder does.
    #[derive(Default)]
    struct ResponderTap {
        named: Option<(Vec<u8>, u32)>,
    }

    impl ReplyOut for ResponderTap {
        fn send(
            &mut self,
            _parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            Ok(())
        }
        fn send_err(
            &mut self,
            _parts: wz_session_core::query_sink::ErrParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, zid: &[u8], eid: u32) {
            self.named = Some((zid.to_vec(), eid));
        }
        fn clear_responder(&mut self) {
            self.named = None;
        }
        fn responder(&self) -> Option<(&[u8], u32)> {
            self.named.as_ref().map(|(zid, eid)| (zid.as_slice(), *eid))
        }
    }

    /// A reply names its session as zenoh-pico's does: the zid as long as the session's handshake
    /// carries it, not padded to 16 bytes, and entity id 0 whatever queryable answered. Turned red
    /// by `name_the_responder` naming another entity id or the padded zid.
    #[test]
    fn a_reply_names_its_session_with_entity_id_zero() {
        let zid = wz_session_core::session_zid::SessionZid::new(&[0x5a, 0x01, 0x7f])
            .expect("a zid of three bytes");
        let mut out = ResponderTap::default();
        name_the_responder(&mut out, &zid);
        assert_eq!(out.responder(), Some((&[0x5a, 0x01, 0x7f][..], 0)));
    }

    /// A [`ReplyOut`] that records the QoS each staged reply was given.
    #[derive(Default)]
    struct QosTap {
        seen: Vec<Option<wz_session_core::sample::QosLevel>>,
    }

    impl ReplyOut for QosTap {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            // The ABI's answers are keyed; a QoS is what each was sent at.
            if parts.key.is_some() {
                self.seen.push(parts.qos);
            }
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

    /// A reply's QoS is the query's congestion control and priority with the
    /// express bit of the reply's OWN options, and the options' bit REPLACES the
    /// query's: a reply made with default options is not express even when the
    /// query was (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_n_qos_create(is_express,`). Both reply forms, both directions of the
    /// bit.
    #[test]
    fn a_reply_takes_the_express_bit_of_its_options_and_the_rest_of_the_queries_qos() {
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::sample::QosLevel;
        let query_qos = QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, false);
        let put = |express| PendingReply {
            kind: ReplyKind::Put,
            payload: crate::bytes::ByteBuf::copy_of(&[1u8]).expect("room for a byte"),
            attachment: None,
            meta: ReplyMetaOwned {
                express,
                ..ReplyMetaOwned::default()
            },
        };
        let del = |express| PendingReply {
            kind: ReplyKind::Del,
            payload: crate::bytes::ByteBuf::new(),
            attachment: None,
            meta: ReplyMetaOwned {
                express,
                ..ReplyMetaOwned::default()
            },
        };
        let mut tap = QosTap::default();
        for (reply, qos) in [
            (put(true), query_qos),
            (del(true), query_qos),
            (put(false), query_qos.with_express(true)),
            (del(false), query_qos.with_express(true)),
        ] {
            assert_eq!(answer_of("a/b", &reply, qos).write_to(&mut tap), Ok(()));
        }
        let expressed = query_qos.with_express(true);
        assert_eq!(
            tap.seen,
            vec![
                Some(expressed),
                Some(expressed),
                Some(query_qos),
                Some(query_qos)
            ],
            "the express bit is the options', over the query's priority and congestion control"
        );
    }

    /// The C entry points READ `is_express`: the same three replies, made through
    /// `z_query_reply` and `z_query_reply_del` with real options structs (and one
    /// with none), reach the responder with the QoS pico gives them. The test
    /// above holds the flush; this one holds the two functions that feed it.
    #[test]
    fn the_reply_entry_points_read_is_express_from_their_options() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        let mut tap = QosTap::default();
        answer_with(&mut marshal, &mut tap, |marshal| unsafe {
            let query = marshal as *const QueryMarshal as *const z_loaned_query_t;
            let mut ke: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut ke, c"demo/q".as_ptr()),
                Z_OK
            );
            let ke = crate::keyexpr::z_view_keyexpr_loan(&ke);
            let mut payload = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"p".as_ptr()),
                Z_OK
            );
            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            put.is_express = true;
            assert_eq!(
                z_query_reply(query, ke, crate::bytes::z_bytes_move(&mut payload), &put),
                Z_OK
            );
            let mut del: z_query_reply_del_options_t = core::mem::zeroed();
            z_query_reply_del_options_default(&mut del);
            del.is_express = true;
            assert_eq!(z_query_reply_del(query, ke, &del), Z_OK);
            // And one made with NO options at all.
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"q".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply(
                    query,
                    ke,
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                Z_OK
            );
        });
        let plain = wz_session_core::sample::QosLevel::DEFAULT;
        assert_eq!(
            tap.seen,
            vec![
                Some(plain.with_express(true)),
                Some(plain.with_express(true)),
                Some(plain)
            ],
            "a reply made with is_express set is express, and one made with no options is not"
        );
    }

    /// A [`ReplyOut`] that records the key of each staged reply.
    #[derive(Default)]
    struct KeyTap {
        keys: Vec<String>,
    }

    impl ReplyOut for KeyTap {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            if let Some(keyexpr) = parts.key {
                self.keys.push(keyexpr.to_owned());
            }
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

    /// A Put reply of one byte to `query` under `key`, with no options.
    ///
    /// # Safety
    /// `query` is a bound marshal inside its callback, `key` null or a live loaned keyexpr.
    unsafe fn put_reply(query: *const z_loaned_query_t, key: *const z_loaned_keyexpr_t) -> ZResult {
        let mut payload = core::mem::zeroed();
        assert_eq!(
            crate::bytes::z_bytes_copy_from_str(&mut payload, c"p".as_ptr()),
            Z_OK
        );
        z_query_reply(
            query,
            key,
            crate::bytes::z_bytes_move(&mut payload),
            core::ptr::null(),
        )
    }

    /// A reply named with the loan `z_query_keyexpr` hands out is judged once, from the first
    /// reply, and every later one reads the verdict kept: a canon key is staged under the query's
    /// key, one not in canon form is refused with the code the check gives any key. A key lent
    /// any other way is judged where it lies whatever the query's verdict, and one with the
    /// query's own text is covered. Turned red by a verdict that is not kept, one that takes a
    /// refused key as canon, or a loan of the query's text read as the query's own.
    #[test]
    fn a_reply_with_the_querys_own_key_is_judged_once() {
        for (key, first) in [("demo/q", Z_OK), ("demo//q", crate::result::Z_EINVAL)] {
            let view = FakeQuery {
                keyexpr: key.to_owned(),
                payload: Vec::new(),
                attachment: Vec::new(),
            };
            // SAFETY: the marshal is dropped before `view`.
            let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
            marshal.bind();
            assert_eq!(marshal.own_verdict.get(), KeyVerdict::Unread);
            let mut tap = KeyTap::default();
            answer_with(&mut marshal, &mut tap, |marshal| unsafe {
                let query = marshal as *const QueryMarshal as *const z_loaned_query_t;
                let own = z_query_keyexpr(query);
                assert_eq!(put_reply(query, own), first, "{key}");
                let found = if first == Z_OK {
                    KeyVerdict::Canon
                } else {
                    KeyVerdict::Refused(first)
                };
                assert_eq!(marshal.own_verdict.get(), found, "{key}");
                assert_eq!(z_query_reply_del(query, own, core::ptr::null()), first);
                // What the next reply reads is the verdict kept, not the text judged again.
                marshal
                    .own_verdict
                    .set(KeyVerdict::Refused(crate::result::Z_ERR_GENERIC));
                assert_eq!(put_reply(query, own), crate::result::Z_ERR_GENERIC);
                if first == Z_OK {
                    let mut view_key: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
                    assert_eq!(
                        crate::keyexpr::z_view_keyexpr_from_str(&mut view_key, c"demo/q".as_ptr()),
                        Z_OK
                    );
                    let same_text = crate::keyexpr::z_view_keyexpr_loan(&view_key);
                    assert_eq!(put_reply(query, same_text), Z_OK);
                }
            });
            let staged: Vec<String> = if first == Z_OK {
                vec![key.to_owned(); 3]
            } else {
                Vec::new()
            };
            assert_eq!(tap.keys, staged, "{key}");
        }
    }

    /// A [`ReplyOut`] that records the form of each staged reply and the key of a sample.
    #[derive(Default)]
    struct FormTap {
        seen: Vec<(&'static str, String)>,
    }

    impl ReplyOut for FormTap {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            let Some(keyexpr) = parts.key else {
                return Ok(());
            };
            if parts.body.bytes().is_some() {
                self.seen.push(("put", keyexpr.to_owned()));
                return Ok(());
            }
            // The responder's own judgement of the key, as the session's refuses one outside the
            // query it answers.
            if keyexpr != "demo/q" {
                return Err(wz_session_core::query_sink::ReplyError::KeyExprNotMatch);
            }
            self.seen.push(("del", keyexpr.to_owned()));
            Ok(())
        }
        fn send_err(
            &mut self,
            _parts: wz_session_core::query_sink::ErrParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.seen.push(("err", String::new()));
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    /// The three reply doors answer through one body: a Put and a Del under a key the query
    /// covers are staged as their kinds, a Del the responder refuses for its key is answered
    /// `Z_ERR_KEYEXPR_NOT_MATCH` and a null key `Z_ERR_NULL`, an Err names no key and is staged,
    /// and a null query is `Z_EINVAL` with its moved payload consumed. Turned red by a body
    /// that judges an Err's key (the Err with a null key refused), one that answers `Z_OK` for a
    /// reply the responder refused, or a Del staged as a Put (the payload's absence not read).
    #[test]
    fn each_reply_door_answers_through_one_body() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        let mut tap = FormTap::default();
        answer_with(&mut marshal, &mut tap, |marshal| unsafe {
            let query = marshal as *const QueryMarshal as *const z_loaned_query_t;
            let mut own: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut own, c"demo/q".as_ptr()),
                Z_OK
            );
            let own = crate::keyexpr::z_view_keyexpr_loan(&own);
            let mut other: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut other, c"other/k".as_ptr()),
                Z_OK
            );
            let other = crate::keyexpr::z_view_keyexpr_loan(&other);
            assert_eq!(put_reply(query, own), Z_OK);
            assert_eq!(z_query_reply_del(query, own, core::ptr::null()), Z_OK);
            assert_eq!(
                z_query_reply_del(query, other, core::ptr::null()),
                Z_ERR_KEYEXPR_NOT_MATCH
            );
            assert_eq!(
                z_query_reply_del(query, core::ptr::null(), core::ptr::null()),
                Z_ERR_NULL
            );
            let mut payload = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"e".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply_err(
                    query,
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                Z_OK
            );
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"lost".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply_err(
                    core::ptr::null(),
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                Z_EINVAL
            );
            assert!(
                !crate::bytes::z_internal_bytes_check(&payload),
                "the refused reply's payload is consumed"
            );
        });
        assert_eq!(
            tap.seen,
            vec![
                ("put", "demo/q".to_owned()),
                ("del", "demo/q".to_owned()),
                ("err", String::new()),
            ]
        );
    }

    /// What a reply door was moved is consumed whatever it answers: refused for a null query, a
    /// null key, a key not in canon form, a key outside the query or no payload, a Put has spent its
    /// payload, its attachment and its encoding, a Del its attachment and an Err its encoding,
    /// each a value that frees once. The CONTROL is each door's reply answered, which spends the
    /// same. Turned red by a refusal read before what the door was moved is taken (`send_reply`),
    /// as a split of the two may leave it.
    #[test]
    fn a_refused_reply_consumes_everything_it_was_moved() {
        use crate::encoding::{z_internal_encoding_check, z_owned_encoding_t};
        let bytes = |text: &core::ffi::CStr| {
            let mut owned = crate::abi::z_owned_bytes_t::null_value();
            // SAFETY: `owned` is a live, writable struct and the text NUL-terminated.
            assert_eq!(
                unsafe { crate::bytes::z_bytes_copy_from_str(&mut owned, text.as_ptr()) },
                Z_OK
            );
            owned
        };
        let encoding = || {
            let mut owned = z_owned_encoding_t::null_value();
            // SAFETY: `owned` is a live, writable struct and the text NUL-terminated.
            assert_eq!(
                unsafe { crate::encoding::z_encoding_from_str(&mut owned, c"text/x;s".as_ptr()) },
                Z_OK
            );
            owned
        };
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        let mut tap = FormTap::default();
        answer_with(&mut marshal, &mut tap, |marshal| unsafe {
            let query = marshal as *const QueryMarshal as *const z_loaned_query_t;
            let mut keys: [crate::abi::z_view_keyexpr_t; 3] = core::mem::zeroed();
            for (key, text) in keys.iter_mut().zip([c"demo/q", c"demo//q", c"other/k"]) {
                crate::keyexpr::z_view_keyexpr_from_str_unchecked(key, text.as_ptr());
            }
            let [own, crooked, other] = &keys;
            let [own, crooked, other] =
                [own, crooked, other].map(|key| crate::keyexpr::z_view_keyexpr_loan(key));
            let null = core::ptr::null();
            // A query, a key, whether a payload is moved, and what the door answers.
            for (query, key, paid, want) in [
                (query, own, true, Z_OK),
                (null, own, true, Z_EINVAL),
                (query, core::ptr::null(), true, Z_ERR_NULL),
                (query, crooked, true, Z_EINVAL),
                (query, own, false, Z_ERR_NULL),
            ] {
                let (mut payload, mut attachment, mut coding) =
                    (bytes(c"p"), bytes(c"a"), encoding());
                let mut put: z_query_reply_options_t = core::mem::zeroed();
                z_query_reply_options_default(&mut put);
                put.attachment = crate::bytes::z_bytes_move(&mut attachment);
                put.encoding = crate::encoding::z_encoding_move(&mut coding);
                let moved = if paid {
                    crate::bytes::z_bytes_move(&mut payload)
                } else {
                    core::ptr::null_mut()
                };
                assert_eq!(z_query_reply(query, key, moved, &put), want);
                assert_eq!(crate::bytes::z_internal_bytes_check(&payload), !paid);
                assert!(!crate::bytes::z_internal_bytes_check(&attachment), "{want}");
                assert!(!z_internal_encoding_check(&coding), "{want}");
                crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut payload));
            }
            for (query, key, want) in [
                (query, own, Z_OK),
                (null, own, Z_EINVAL),
                (query, core::ptr::null(), Z_ERR_NULL),
                (query, crooked, Z_EINVAL),
                (query, other, Z_ERR_KEYEXPR_NOT_MATCH),
            ] {
                let mut attachment = bytes(c"a");
                let mut del: z_query_reply_del_options_t = core::mem::zeroed();
                z_query_reply_del_options_default(&mut del);
                del.attachment = crate::bytes::z_bytes_move(&mut attachment);
                assert_eq!(z_query_reply_del(query, key, &del), want);
                assert!(!crate::bytes::z_internal_bytes_check(&attachment), "{want}");
            }
            for (query, paid, want) in [
                (query, true, Z_OK),
                (null, true, Z_EINVAL),
                (query, false, Z_ERR_NULL),
            ] {
                let (mut payload, mut coding) = (bytes(c"e"), encoding());
                let mut err: z_query_reply_err_options_t = core::mem::zeroed();
                z_query_reply_err_options_default(&mut err);
                err.encoding = crate::encoding::z_encoding_move(&mut coding).cast();
                let moved = if paid {
                    crate::bytes::z_bytes_move(&mut payload)
                } else {
                    core::ptr::null_mut()
                };
                assert_eq!(z_query_reply_err(query, moved, &err), want);
                assert_eq!(crate::bytes::z_internal_bytes_check(&payload), !paid);
                assert!(!z_internal_encoding_check(&coding), "{want}");
                crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut payload));
            }
        });
        assert_eq!(tap.seen.len(), 3, "the three replies answered");
    }

    /// A [`ReplyOut`] that records the kind and the attachment of each staged sample.
    #[derive(Default)]
    struct AttachmentTap {
        seen: Vec<(&'static str, Option<Vec<u8>>)>,
    }

    impl ReplyOut for AttachmentTap {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            if parts.key.is_some() {
                let arm = if parts.body.bytes().is_some() {
                    "put"
                } else {
                    "del"
                };
                self.seen
                    .push((arm, parts.attachment.map(|attachment| attachment.to_vec())));
            }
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

    /// Each reply door reads its options through its own row: a Put's attachment is moved into its
    /// reply, and a Del's is consumed and carried by none, as a Del body encodes none. Turned red
    /// by a Put's options read at another offset than its own (its attachment lost) or a Del that
    /// carries or leaks the caller's attachment.
    #[test]
    fn a_puts_attachment_rides_its_reply_and_a_dels_is_consumed() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        marshal.bind();
        let mut tap = AttachmentTap::default();
        answer_with(&mut marshal, &mut tap, |marshal| unsafe {
            let query = marshal as *const QueryMarshal as *const z_loaned_query_t;
            let own = z_query_keyexpr(query);
            let mut payload = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"p".as_ptr()),
                Z_OK
            );
            let mut attachment = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut attachment, c"att".as_ptr()),
                Z_OK
            );
            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            put.attachment = crate::bytes::z_bytes_move(&mut attachment);
            assert_eq!(
                z_query_reply(query, own, crate::bytes::z_bytes_move(&mut payload), &put),
                Z_OK
            );
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut attachment, c"gone".as_ptr()),
                Z_OK
            );
            let mut del: z_query_reply_del_options_t = core::mem::zeroed();
            z_query_reply_del_options_default(&mut del);
            del.attachment = crate::bytes::z_bytes_move(&mut attachment);
            assert_eq!(z_query_reply_del(query, own, &del), Z_OK);
            assert!(
                !crate::bytes::z_internal_bytes_check(&attachment),
                "a Del's attachment is consumed"
            );
        });
        assert_eq!(
            tap.seen,
            vec![("put", Some(b"att".to_vec())), ("del", None)]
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
                unsafe { z_encoding_from_str(&mut owned, c"text/plain".as_ptr()) },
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
            let mut parts = SendParts::of(core::ptr::from_ref(&put).cast(), &REPLY_SEND);
            let kept = parts.take_attachment().ok().flatten();
            assert_eq!(kept.as_ref().map(|b| b.as_slice()), Some(&b"put"[..]));
            assert!(parts.take_encoding().is_some(), "the Put reply's encoding");
            assert_eq!(parts.timestamp.as_ref().map(|ts| ts.time), Some(11));
            assert!(parts.is_express);
            assert!(parts.levels.is_none(), "a reply's levels are the query's");
            #[cfg(feature = "unstable-api")]
            assert_eq!(parts.source_info.as_ref().map(|info| info.eid), Some(0x11));
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));
            assert!(!crate::encoding::z_internal_encoding_check(&coding));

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
            let mut parts = SendParts::of(core::ptr::from_ref(&del).cast(), &REPLY_DEL_SEND);
            assert!(
                parts.take_encoding().is_none(),
                "a Del reply has no encoding"
            );
            assert_eq!(parts.timestamp.as_ref().map(|ts| ts.time), Some(22));
            assert!(parts.is_express);
            #[cfg(feature = "unstable-api")]
            assert_eq!(parts.source_info.as_ref().map(|info| info.eid), Some(0x22));
            let kept = parts.take_attachment().ok().flatten();
            assert_eq!(kept.as_ref().map(|b| b.as_slice()), Some(&b"del"[..]));
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));

            let mut coding = encoding();
            let mut err: z_query_reply_err_options_t = core::mem::zeroed();
            z_query_reply_err_options_default(&mut err);
            err.encoding = z_encoding_move(&mut coding).cast();
            let mut parts = SendParts::of(core::ptr::from_ref(&err).cast(), &REPLY_ERR_SEND);
            assert!(parts.take_encoding().is_some(), "the Err reply's encoding");
            assert!(parts.timestamp.is_none() && parts.source_info.is_none());
            assert!(!parts.is_express);
            assert!(!crate::encoding::z_internal_encoding_check(&coding));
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
            let put = defaulted(&REPLY_DEFAULTS, |at| {
                z_query_reply_options_default(at.cast());
            });
            let want = zeroed_with(|want: &mut z_query_reply_options_t| {
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
            });
            assert_eq!(put, want, "pico's reply defaults");

            let del = defaulted(&REPLY_DEL_DEFAULTS, |at| {
                z_query_reply_del_options_default(at.cast());
            });
            let want = zeroed_with(|want: &mut z_query_reply_del_options_t| {
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
            });
            assert_eq!(del, want, "pico's Del reply defaults");

            let err = defaulted(&REPLY_ERR_DEFAULTS, |at| {
                z_query_reply_err_options_default(at.cast());
            });
            let want = zeroed_with(|_: &mut z_query_reply_err_options_t| {});
            assert_eq!(err, want, "the Err reply's encoding null");

            let queryable = defaulted(&QUERYABLE_DEFAULTS, |at| {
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
            let mut parts = SendParts::of(core::ptr::from_ref(&put).cast(), &REPLY_SEND);
            assert!(parts.take_encoding().is_none() && parts.timestamp.is_none());
            assert!(parts.source_info.is_none() && !parts.is_express && parts.levels.is_none());
            assert!(matches!(parts.take_attachment(), Ok(None)));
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
                Z_EINVAL
            );
            assert_eq!(last(), row(&REPLY_SEND), "z_query_reply reads by its row");
            assert!(!crate::bytes::z_internal_bytes_check(&attachment));

            let mut attachment = bytes(c"a");
            let mut del: z_query_reply_del_options_t = core::mem::zeroed();
            z_query_reply_del_options_default(&mut del);
            del.attachment = crate::bytes::z_bytes_move(&mut attachment);
            assert_eq!(
                z_query_reply_del(core::ptr::null(), core::ptr::null(), &del),
                Z_EINVAL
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
                crate::encoding::z_encoding_from_str(&mut coding, c"text/plain".as_ptr()),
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
                Z_EINVAL
            );
            assert_eq!(
                last(),
                row(&REPLY_ERR_SEND),
                "z_query_reply_err reads by its row"
            );
            assert!(!crate::encoding::z_internal_encoding_check(&coding));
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
        Deferred::kept(
            &no_session(),
            QueryRow {
                generation: 0,
                rid: 7,
            },
        )
    }

    std::thread_local! {
        /// How many keeps of a query this thread's copies let go of: each is the Final the
        /// query's session sends once its last hold is let go.
        pub(super) static KEEPS_RELEASED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// A clone of a kept query is one count more of the same object, not a copy: it reads the same
    /// key where the kept query lies, a drop of either lets go of nothing while the other holds it,
    /// and the last one let go of releases the keep once, which is when the query's Final leaves.
    /// The clone outlives the query it was cloned from, reads its key and replies on its route (a
    /// session gone answers as closed, as the first would). The CONTROL is the escape, kept once.
    /// Turned red by a clone that copies, one refused, a drop that releases the keep while a clone
    /// holds it, or a keep released twice.
    #[test]
    fn a_cloned_querys_keep_is_released_once_after_its_last_clone() {
        let view = FakeQuery {
            keyexpr: "demo/kept/clones".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        let holder = Keeping::answering(KEPT);
        let session = no_session();
        let (code, mut first) = clone_in_callback(&view, &holder, Some(&session));
        assert_eq!(code, Z_OK, "CONTROL: the query is kept");
        drop(view);
        let released = || KEEPS_RELEASED.with(core::cell::Cell::get);
        let before = released();
        // SAFETY: an owned element's null value is all zero bits; the queries are live and owned
        // here, and each is dropped once.
        unsafe {
            let mut second: z_owned_query_t = core::mem::zeroed();
            assert_eq!(z_query_clone(&mut second, z_query_loan(&first)), Z_OK);
            let mut third: z_owned_query_t = core::mem::zeroed();
            assert_eq!(
                z_query_clone(&mut third, z_query_loan(&second)),
                Z_OK,
                "a clone of a clone is a clone"
            );
            assert_eq!(holder.asked.load(Ordering::SeqCst), 1, "kept once");
            assert!(
                core::ptr::eq(z_query_loan(&first), z_query_loan(&third)),
                "every clone is the one kept query"
            );
            z_query_drop(z_query_move(&mut first));
            z_query_drop(z_query_move(&mut second));
            assert_eq!(released(), before, "the third clone holds the keep");
            let query = z_query_loan(&third);
            assert_eq!(
                keyexpr_str(z_query_keyexpr(query)),
                Some("demo/kept/clones"),
                "the clone reads its key after the first was let go"
            );
            let mut payload = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"late".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply(
                    query,
                    z_query_keyexpr(query),
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                Z_ERR_SESSION_CLOSED,
                "the clone replies on the kept query's route"
            );
            z_query_drop(z_query_move(&mut third));
        }
        assert_eq!(
            released(),
            before + 1,
            "the last clone released the keep once"
        );
    }

    /// A clone of a kept query whose count is at the most it holds is refused, answered
    /// `Z_ERR_OVERFLOW` with the destination left null, and the count stays where it was rather
    /// than wrap to nothing. The CONTROL is the clone one under the most, taken. Turned red by a
    /// count that wraps, which would let the next drop release the keep under its clones.
    #[test]
    fn a_clone_past_the_most_a_count_holds_is_refused() {
        let view = FakeQuery {
            keyexpr: "demo/kept/most".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        let holder = Keeping::answering(KEPT);
        let session = no_session();
        let (code, mut first) = clone_in_callback(&view, &holder, Some(&session));
        assert_eq!(code, Z_OK);
        // SAFETY: the kept query is live and owned here; its count is restored before its drop.
        unsafe {
            let marshal = &*z_query_loan(&first).cast::<QueryMarshal>();
            let copies = &marshal.deferred.as_ref().expect("a kept query").copies;
            copies.store(u32::MAX - 1, Ordering::SeqCst);
            let mut taken: z_owned_query_t = core::mem::zeroed();
            assert_eq!(
                z_query_clone(&mut taken, z_query_loan(&first)),
                Z_OK,
                "CONTROL"
            );
            let mut refused: z_owned_query_t = core::mem::zeroed();
            assert_eq!(
                z_query_clone(&mut refused, z_query_loan(&first)),
                crate::result::Z_ERR_OVERFLOW
            );
            assert!(!z_internal_query_check(&refused), "nothing was handed out");
            assert_eq!(copies.load(Ordering::SeqCst), u32::MAX);
            copies.store(2, Ordering::SeqCst);
            z_query_drop(z_query_move(&mut taken));
            z_query_drop(z_query_move(&mut first));
        }
    }

    /// A query names the node at the far end of its link where its engine stated one, and a copy
    /// kept past its callback keeps it; a query its engine stated none for is answered as one of no
    /// link. Turned red by a marshal that does not read it off its view (`QueryMarshal::new`) or a
    /// kept copy that drops it (`QueryMarshal::write_deferred_copy`).
    #[cfg(feature = "link-peer")]
    #[test]
    fn a_query_and_its_kept_copy_name_the_link_peer() {
        use crate::result::{ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_OK};
        let read = |marshal: &QueryMarshal| {
            let mut out = crate::zid::z_id_t { id: [0; 16] };
            let loaned = marshal as *const QueryMarshal as *const z_loaned_query_t;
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
        let parts = marshal.escaped_parts().expect("room for the copy");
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
        assert!(marshal.deferred.is_none() && marshal.block.is_none());
        assert_eq!(marshal.payload.as_slice().as_ptr(), view.payload.as_ptr());
        assert_eq!(
            marshal.attachment.as_slice().as_ptr(),
            view.attachment.as_ptr()
        );
        let parts = marshal.escaped_parts().expect("room for the copy");
        let kept = marshal.deep_copy_deferred(held_by_no_session(), parts);
        drop(marshal);
        assert_ne!(kept.payload.as_slice().as_ptr(), view.payload.as_ptr());
        assert_eq!(kept.payload.as_slice(), b"in place");
        assert_eq!(kept.attachment.as_slice(), b"att");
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
        let query = &marshal as *const QueryMarshal as *const z_loaned_query_t;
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
            let parts = marshal.escaped_parts().expect("room for the copy");
            let mut kept = marshal.deep_copy_deferred(held, parts);
            drop(marshal);
            kept.bind();
            let kept_query = &kept as *const QueryMarshal as *const z_loaned_query_t;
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
        let none_query = &none as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: a query this crate marshalled and bound.
        let carried = unsafe { z_query_encoding(none_query) };
        assert_eq!(
            carried,
            crate::encoding::z_encoding_loan_default(),
            "no encoding carried, the default handed out"
        );
    }

    /// A loaned query answered outside the callback it was handed to has no responder: the reply
    /// is refused with a generic failure and nothing is answered. Turned red by a responder left
    /// lent past the callback.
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
        let mut tap = QosTap::default();
        answer_with(&mut marshal, &mut tap, |_| {});
        let query = &marshal as *const QueryMarshal as *const z_loaned_query_t;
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
        assert!(tap.seen.is_empty(), "nothing reached the responder");
    }

    /// A call whose keep answers `answer`, counting the keeps and the replies it is asked for.
    struct Keeping {
        answer: Result<Option<QueryRow>, Refusal>,
        asked: AtomicUsize,
        replies: AtomicUsize,
    }

    impl Keeping {
        fn answering(answer: Result<Option<QueryRow>, Refusal>) -> Self {
            Self {
                answer,
                asked: AtomicUsize::new(0),
                replies: AtomicUsize::new(0),
            }
        }
    }

    impl QueryCall for Keeping {
        fn answer(
            &self,
            _query_key: &str,
            _write: &mut dyn FnMut(&mut dyn ReplyOut),
        ) -> Result<(), ReplyError> {
            self.replies.fetch_add(1, Ordering::SeqCst);
            Err(ReplyError::NoQuery)
        }
        fn keep(&self) -> Result<Option<QueryRow>, Refusal> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.answer
        }
        fn session_closed(&self) -> bool {
            false
        }
    }

    /// A keep the call answers, by its row.
    const KEPT: Result<Option<QueryRow>, Refusal> = Ok(Some(QueryRow {
        generation: 1,
        rid: 7,
    }));

    /// Clone the query `view` describes inside its callback, kept through `call` on `session`
    /// (none lent when `None`): what `z_query_clone` answered, and the copy.
    fn clone_in_callback(
        view: &FakeQuery,
        call: &Keeping,
        session: Option<&EngineHandle>,
    ) -> (ZResult, z_owned_query_t) {
        // SAFETY: the marshal is dropped before `view`, `call` and `session`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        // SAFETY: as above.
        unsafe { marshal.set_call(call) };
        if let Some(session) = session {
            // SAFETY: as above.
            unsafe { marshal.set_session(session) };
        }
        marshal.bind();
        // SAFETY: an owned element's null value is all zero bits.
        let mut owned: z_owned_query_t = unsafe { core::mem::zeroed() };
        let query = &marshal as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: the callback's own loaned query, and a live destination.
        let code = unsafe { z_query_clone(&mut owned, query) };
        assert_eq!(
            call.replies.load(Ordering::SeqCst),
            0,
            "a clone answers nothing"
        );
        (code, owned)
    }

    /// A query cloned inside its callback keeps its own key, holds its session weakly and asks it,
    /// not the call (lent for the callback alone, and saying the session is open), whether the
    /// session is closed: a session gone refuses the copy's reply as a closed one. The CONTROL is
    /// the clone, kept once. Turned red by a copy that reads the call, or that lends its key from
    /// the dispatch.
    #[test]
    fn a_kept_copy_asks_its_session_whether_it_closed() {
        let view = FakeQuery {
            keyexpr: "demo/kept/closed".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        let holder = Keeping::answering(KEPT);
        let session = no_session();
        let (code, mut owned) = clone_in_callback(&view, &holder, Some(&session));
        assert_eq!(code, Z_OK, "CONTROL: the query is cloned");
        assert_eq!(holder.asked.load(Ordering::SeqCst), 1, "kept once");
        drop(view);
        // SAFETY: the kept query is live, and the keys and payloads are this frame's.
        unsafe {
            let query = z_query_loan(&owned);
            assert_eq!(
                keyexpr_str(z_query_keyexpr(query)),
                Some("demo/kept/closed"),
                "the copy reads its own key"
            );
            let mut payload = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"late".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply(
                    query,
                    z_query_keyexpr(query),
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                Z_ERR_SESSION_CLOSED
            );
            z_query_drop(z_query_move(&mut owned));
        }
    }

    /// A query its session refuses to keep is not cloned, answered as zenoh-pico answers the copy
    /// it cannot make: a closed session as closed, no room for the keep as no memory, a query the
    /// engine finds no call of as a failure; a dispatch that lent no session takes no keep at all.
    /// The CONTROL is the keep the call grants. Turned red by a refusal mapped to another code,
    /// or a keep taken before the session is known.
    #[test]
    fn a_refused_keep_clones_nothing() {
        let view = FakeQuery {
            keyexpr: "demo/kept/refused".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        let session = no_session();
        let (granted, mut owned) =
            clone_in_callback(&view, &Keeping::answering(KEPT), Some(&session));
        assert_eq!(granted, Z_OK, "CONTROL: a keep granted clones the query");
        // SAFETY: the copy is live and owned here.
        unsafe { z_query_drop(z_query_move(&mut owned)) };
        for (answer, expected) in [
            (Err(wz_capi_port::Refusal::Closed), Z_ERR_SESSION_CLOSED),
            (
                Err(wz_capi_port::Refusal::TableFull),
                crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
            ),
            (Ok(None), crate::result::Z_ERR_GENERIC),
        ] {
            let holder = Keeping::answering(answer);
            let (code, _) = clone_in_callback(&view, &holder, Some(&session));
            assert_eq!(code, expected, "{answer:?}");
            assert_eq!(holder.asked.load(Ordering::SeqCst), 1);
        }
        let holder = Keeping::answering(KEPT);
        let (code, _) = clone_in_callback(&view, &holder, None);
        assert_eq!(code, crate::result::Z_ERR_GENERIC, "no session lent");
        assert_eq!(holder.asked.load(Ordering::SeqCst), 0, "and nothing kept");
    }

    /// A refused escape gives back what it took: the query's place and its copies go back at the
    /// refusal, so refusals past any pool's size leave the next escape its place and its room.
    /// The CONTROL is the escape granted after them. Turned red by a refusal of
    /// `clone_query_marshal` that keeps the place or a copy.
    #[test]
    fn refused_escapes_leave_the_next_one_its_place() {
        let view = FakeQuery {
            keyexpr: "demo/kept/again".to_owned(),
            payload: b"p".to_vec(),
            attachment: b"a".to_vec(),
        };
        let session = no_session();
        for _ in 0..256 {
            let holder = Keeping::answering(Err(wz_capi_port::Refusal::TableFull));
            let (code, _) = clone_in_callback(&view, &holder, Some(&session));
            assert_eq!(code, crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
        }
        let (code, mut owned) = clone_in_callback(&view, &Keeping::answering(KEPT), Some(&session));
        assert_eq!(
            code, Z_OK,
            "each refusal gave its place and its copies back"
        );
        // SAFETY: the copy is live and owned here.
        unsafe { z_query_drop(z_query_move(&mut owned)) };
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
        let context = 0x5a_usize as *mut c_void;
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
            source_info: Some(&info),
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
    /// answers the escape as on a closed session. The CONTROL is the same row's call with no session
    /// lent, whose escape is refused as one built outside a dispatch. Turned red by a row that hands
    /// its marshal no session (`Z_ERR_GENERIC`), or a call that keeps without its session.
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
        let session = no_session();
        let unlent = RowCall {
            row,
            session: &session,
        };
        // SAFETY: the marshal is dropped before `view` and `unlent`.
        let mut marshal = unsafe { QueryMarshal::new(&view.record()) };
        // SAFETY: as above.
        unsafe { marshal.set_call(&unlent) };
        marshal.bind();
        // SAFETY: an owned element's null value is all zero bits; the loaned query is live.
        let control = unsafe {
            let mut owned: z_owned_query_t = core::mem::zeroed();
            z_query_clone(
                &mut owned,
                &marshal as *const QueryMarshal as *const z_loaned_query_t,
            )
        };
        assert_eq!(
            control,
            crate::result::Z_ERR_GENERIC,
            "CONTROL: a call with no session lent is not escaped"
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
    #[cfg(feature = "link-tcp")]
    fn a_queryables_lent_key_is_the_sessions_record_and_a_copy_holds_its_declaration() {
        use crate::abi::z_owned_keyexpr_t;
        use crate::keyexpr::{z_keyexpr_clone, z_keyexpr_drop, z_keyexpr_loan, z_keyexpr_move};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_capi_port::KeyHolds;
        use wz_session_core::session_tables::KeyexprCount;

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
        // SAFETY: the block holds the queryable's handle until it is let go of below.
        let row = unsafe { crate::entity_handle::entity_of(z_queryable_loan(&queryable).cast()) }
            .expect("the block holds its handle")
            .row();
        let own = wz_capi_port::SessionApi::entity_key(shared, row)
            .own
            .expect("the record holds the prefix's declaration");
        assert_eq!(
            KeyHolds::declared_prefix(shared, own.row, key),
            Some((own.mapping, own.prefix_len)),
            "CONTROL: the record's hold keeps the declaration standing"
        );
        assert_eq!(
            own.prefix_len,
            "demo/lent/qbl".len(),
            "the key's non-wild start"
        );
        // SAFETY: the loan is live until the queryable is let go of below, and the row its slot 2
        // names stands while the record holds the declaration.
        unsafe {
            let lent = z_queryable_keyexpr(z_queryable_loan(&queryable));
            assert_ne!((*lent)._start, key.as_ptr(), "not the caller's");
            assert_eq!(keyexpr_str(lent), Some(key));
            assert_eq!((*lent)._handle, 0, "slot 2 holds no mark of a view's");
            let wire = crate::keyexpr::wire_key_of(lent, shared);
            assert_eq!(
                wire.mapping_id, own.mapping,
                "named on the wire by the declaration the row holds"
            );

            let count = &*(own.row_address() as *const KeyexprCount);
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
                own.row_address(),
                "at its row"
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&copy)), Some(key));
            z_keyexpr_drop(z_keyexpr_move(&mut copy));
            assert_eq!(count.holds(), holds, "the copy gave its hold back");
        }
        // SAFETY: the queryable made above, let go of once here.
        unsafe { z_queryable_drop(z_queryable_move(&mut queryable)) };
        assert_eq!(
            KeyHolds::declared_prefix(shared, own.row, key),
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
    #[cfg(feature = "link-tcp")]
    fn a_queryable_judges_its_key_before_the_session_takes_a_row() {
        use crate::result::{Z_EINVAL, Z_ERR_SYSTEM_OUT_OF_MEMORY};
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
        assert_eq!(declare(core::ptr::null()), Z_EINVAL);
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
    #[cfg(feature = "link-tcp")]
    fn a_queryables_door_consumes_its_closure_once_on_every_path() {
        use crate::result::{Z_EINVAL, Z_ERR_SYSTEM_OUT_OF_MEMORY};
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
        assert_eq!(declare(core::ptr::null(), &mut queryable), Z_EINVAL);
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

/// What a kept copy reads lies in one block of the pools of payload blocks of the process pools, in
/// a library that has them.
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
    /// pools, which its key, parameters and payload then read; a query whose bytes are longer than
    /// the largest payload block holds is refused, as zenoh-pico refuses a copy it cannot
    /// allocate. The CONTROL is the short query, copied. Turned red by a copy that lends the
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
            .escaped_parts()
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
            key: "k".repeat(crate::process_pool::LARGEST_BLOCK + 1),
            parameters: b"",
        };
        // SAFETY: the marshal is dropped before `long`.
        let marshal = unsafe { QueryMarshal::new(&long.record()) };
        assert!(
            marshal.escaped_parts().is_err(),
            "a query past the largest payload block is refused"
        );
    }
}

/// A query a program keeps past its callback on the cooperative engine, asked by a second session
/// over the loopback: the copy owns its key and parameters, holds its session weakly, and takes
/// no memory of the heap past what the session's first keep takes in the build's form
/// ([`FIRST_KEEP_TAKES`]).
#[cfg(all(
    test,
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
mod kept_query_tests {
    use super::*;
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

    /// What the session's first keep of a query takes of the heap where the open laid its tables
    /// out (the release's form): nothing, the kept answers' rows lent at the open.
    #[cfg(not(feature = "tables-on-use"))]
    const FIRST_KEEP_TAKES: usize = 0;
    /// Where the tables take their memory at their first row (`tables-on-use`, zenoh-pico's own
    /// form): the rows of the kept answers' column, all of them in one block, which no later keep
    /// takes again.
    #[cfg(feature = "tables-on-use")]
    const FIRST_KEEP_TAKES: usize = 1;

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

    /// One get of the asking session: the data replies it heard, and whether it ended.
    #[derive(Default)]
    struct Asking {
        replies: AtomicUsize,
        ended: core::sync::atomic::AtomicBool,
    }

    /// A get's callback: each data reply is counted on its own `Asking`.
    unsafe extern "C" fn asking_heard(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        // SAFETY: the context is the test's `Asking` of this get, which outlives it.
        let asking = unsafe { &*context.cast::<Asking>() };
        // SAFETY: the reply is the callback's own.
        if unsafe { z_reply_is_ok(reply) } {
            asking.replies.fetch_add(1, Ordering::SeqCst);
        }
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
    /// its key and its parameters, and a reply on it is refused as on a closed session. Replying
    /// and letting the copy go allocate nothing, and cloning, the session's first keep, takes what
    /// the build's form says a first keep takes ([`FIRST_KEEP_TAKES`]). The CONTROL is the reply
    /// that reaches the asking session while the listener is open. Turned red by a copy that holds
    /// its session strongly (a second holder stays), a close that leaves the session reached, a
    /// copy that reads its texts where the session kept them, or a door that allocates past that.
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
                (FIRST_KEEP_TAKES, 0, 0, 0),
                "a kept query takes no memory of the heap past its form's first keep"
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
        let mut asked: Vec<Box<Asking>> = Vec::new();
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
                let asking = Box::new(Asking::default());
                let get_context = core::ptr::from_ref(&*asking).cast_mut().cast::<c_void>();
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
    /// holds its Final, hands what it held as the library's `held-replies-at-deadline` says: its
    /// reply under `deliver`, and the timeout alone under `discard`, zenoh-pico's own value, which a
    /// pico library opens at. The CONTROL is a get of the same kind ended by its Final, which hands
    /// its reply under either value, and the reply of the timed-out get sent while it stood.
    /// Turned red by an engine that hands what a get held at its deadline whatever the policy
    /// says (`GetEnd::hands_held`), or by one that keeps no reply of a get its Final ends.
    #[test]
    fn a_latest_get_its_deadline_ends_hands_what_it_held_as_the_policy_says() {
        use wz_session_core::policy::HeldRepliesAtDeadline;
        let seen = Seen::default();
        let context = core::ptr::from_ref(&seen).cast_mut().cast::<c_void>();
        let mut asked: Vec<Box<Asking>> = Vec::new();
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
            let ask = |asked: &mut Vec<Box<Asking>>, timeout_ms: u64| {
                let asking = Box::new(Asking::default());
                let get_context = core::ptr::from_ref(&*asking).cast_mut().cast::<c_void>();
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
            let take_replied = |asked: &[Box<Asking>]| -> (z_owned_query_t, usize) {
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
            let expected = match crate::session::opening_policy().held_replies_at_deadline() {
                HeldRepliesAtDeadline::Deliver => 1,
                HeldRepliesAtDeadline::Discard => 0,
            };
            assert_eq!(
                asked[get].replies.load(Ordering::SeqCst),
                expected,
                "what a get its deadline ends hands of what it held"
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
    /// no owner (`GetFor::owner` left null, so the engine ends none by the querier), or by a
    /// release that ends none (`release_querier`).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_queriers_undeclaration_ends_its_pending_gets_a_token_of_their_own_among_them() {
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
        let mut asked: Vec<Box<Asking>> = Vec::new();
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
                let asking = Box::new(Asking::default());
                let get_context = core::ptr::from_ref(&*asking).cast_mut().cast::<c_void>();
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
}
