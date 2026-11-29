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
//! does. Either engine keeps the query under an id
//! (`QueryHolder::keep_query`), and the copy owns its key and parameters (in
//! the process pools' payload blocks, or on the heap in a library without
//! them) and holds its session weakly, as pico's `_z_query_t` owns its key and
//! parameters and holds a weak session, so a copy kept past its session holds
//! none of the session's memory. The family
//! was withheld until that seam existed, because exporting it without one would
//! have made every channel-based queryable link and then silently fail to
//! answer; the owned query is now deferred through the held query and does not
//! depend on the callback's `ReplyOut`, which is lent to a query only for its
//! callback's own call.
//!
//! ## Replies
//!
//! `z_query_reply` hands its reply to the responder of the dispatch the query
//! arrived in while the C callback runs, read where the caller holds it: no
//! copy of the caller's key and no list of replies is kept for later. wz's own
//! responder stages what it is handed, and the `Response`s leave the session
//! after the handler returns. The responder is lent to
//! the marshal for the callback's call alone (`QueryMarshal::answer_with`),
//! the one place a lifetime is erased, and taken back before the borrow ends.

use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::NonNull;

use wz_capi_port::{EntityRow, QueryHolder, QueryableSink};
use wz_session_core::keyexpr_canon::CanonKey;
use wz_session_core::query_sink::{QueryView, ReplyMeta, ReplyOut};
use wz_session_core::reply_acceptance::ReplyKeyExpr;

use crate::abi::{
    handle_ref, impl_handle_ownership7, z_loaned_bytes_t, z_loaned_keyexpr_t, z_moved_bytes_t,
    z_view_string_t,
};
use crate::ffi::{guarded, CClosure as FfiClosure};
use crate::keyexpr::{declared_of, keyexpr_str, DeclaredKeyexpr};
#[cfg(not(wz_process_pools))]
use crate::prelude::Box;
use crate::result::{
    ZResult, Z_ERR_INVALID, Z_ERR_KEYEXPR_NOT_MATCH, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK,
};
use crate::session::{z_loaned_session_t, EngineHandle};

// The enum-typed option fields (`z_congestion_control_t`, `z_priority_t`) are in
// `crate::qos`. Both are documented "Deprecated: ignored, taken from query" on the
// reply options (`~/zenoh-pico/include/zenoh-pico/api/types.h:318-321`), so the reply
// options below carry them for layout only.
use crate::qos::{
    z_congestion_control_t, z_priority_t, Z_CONGESTION_CONTROL_BLOCK, Z_PRIORITY_DEFAULT,
};
use crate::reply_keyexpr::{
    parameters_has_anyke, reply_keyexpr_is_covered, z_reply_keyexpr_t, Z_REPLY_KEYEXPR_ANY,
    Z_REPLY_KEYEXPR_MATCHING_QUERY,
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

/// One reply the C callback asked for, on its way to the responder of the query: the dispatch's,
/// while the callback runs, or the held query's, for a query kept past it ([`QueryMarshal::reply`]).
/// The key a sample is sent under is judged by the doors' one body ([`send_reply`]) and handed
/// beside it, read where the caller holds it for the one call.
enum PendingReply {
    /// `z_query_reply`, with its payload, and `z_query_reply_del`, with none: one form, as
    /// zenoh-pico sends both through one body with the kind beside the payload
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_reply(`).
    Sample {
        payload: Option<crate::bytes::ByteBuf>,
        attachment: Option<crate::bytes::ByteBuf>,
        meta: ReplyMetaOwned,
    },
    /// `z_query_reply_err` — an Err-form reply, with the encoding the options
    /// carried: pico sends it with the error (`vendor/zenoh-pico/src/api/api.c` @
    /// `_z_encoding_from_moved(opts.encoding));`).
    Err {
        payload: crate::bytes::ByteBuf,
        encoding: Option<crate::encoding::OwnedEncoding>,
    },
}

/// Emit one reply of an ESCAPED query NOW, on the query's own route.
///
/// `z_query_take_from_loaned` lets a C program answer a query from its own
/// thread, arbitrarily later than the dispatch that delivered it — which is the
/// whole point of `z_queryable_channel.c`. Two things must survive that escape:
/// the ability to EMIT a reply, and the `ResponseFinal` that must not go out
/// until the escaped query is dropped (pico's `_z_query_clear`,
/// `src/net/query.c:54-61`).
///
/// R2953 (open-debt item 836) — both are the engine's keep of the query
/// ([`Deferred`]), which answers on the query's own route (the wire, or this
/// session's own pending GET for a query it asked of itself) and releases the
/// Final on drop. This ABI only formats the reply, through the same
/// [`flush_one`] the dispatch's responder is handed replies by.
fn emit_held(
    held: &Deferred,
    query_key: &str,
    keyexpr: &str,
    reply: PendingReply,
    query_qos: wz_session_core::sample::QosLevel,
) {
    let mut reply = Some(reply);
    held.reply(query_key, &mut |out| {
        if let Some(reply) = reply.take() {
            let mut out = out;
            flush_one(&mut out, keyexpr, reply, query_qos);
        }
    });
}

/// Route ONE reply into a [`ReplyOut`], a sample under `keyexpr`; an Err names no key, the
/// responder sends it under the query's own. Shared by the dispatch's responder and the deferred
/// emit so the two cannot answer differently.
///
/// `query_qos` is the QoS of the query being answered: a reply takes its
/// congestion control and priority from it and its express bit from its own
/// options ([`ReplyMetaOwned::express`]).
fn flush_one(
    out: &mut &mut dyn ReplyOut,
    keyexpr: &str,
    reply: PendingReply,
    query_qos: wz_session_core::sample::QosLevel,
) {
    match reply {
        // R311y562 — ONE seam carries all four metadata arms now
        // ([`ReplyMeta`]). The previous shape had to pick between
        // `reply_keyed_attached` (attachment, no timestamp) and `reply_keyed`
        // (neither), because no arm carried an attachment ALONGSIDE a timestamp
        // and source_info — so a `z_query_reply` whose options set both lost
        // one of them no matter which branch it took.
        //
        // A Del carries no attachment: a Del body encodes none
        // (`has_attachment = _is_put && ..`, `message.c:263`), which is why
        // `z_query_reply_del` takes-and-drops the caller's — as pico does. So the metadata of
        // both kinds is read in one place, and the kind is the payload's presence.
        PendingReply::Sample {
            payload,
            attachment,
            meta,
        } => {
            let meta = meta.view(attachment.as_ref().map(|a| a.as_slice()), query_qos);
            admitted_at_the_abi(match payload.as_ref() {
                Some(payload) => out.reply_keyed_meta(keyexpr, payload, meta),
                None => out.reply_keyed_del_meta(keyexpr, meta),
            })
        }
        PendingReply::Err { payload, encoding } => {
            // UNPACKED. `EncodingHint::packed_id` is the wire word
            // `(id << 1) | has_schema`, while `ReplyOut::reply_err` documents its
            // `encoding_id` as the content-type prefix and packs it itself, so the
            // packed word would be shifted twice and put a different content type
            // on the wire. The zenoh-c ABI's Err arm does the same projection.
            let (id, schema) = match encoding.as_ref().map(crate::encoding::OwnedEncoding::view) {
                Some(encoding) => (Some(encoding.packed_id >> 1), encoding.schema),
                None => (None, None),
            };
            out.reply_err(id, schema, &payload)
        }
    }
}

/// The core responder's verdict on a reply this ABI already ADMITTED.
///
/// `z_query_reply` / `z_query_reply_del` apply [`reply_keyexpr_is_covered`]
/// before a reply is handed on and return `_Z_ERR_KEYEXPR_NOT_MATCH` to the C
/// program there, as pico's `_z_send_reply` does. The core responder applies
/// the intersection again when it stages the reply, reading `_anyke` in zenoh's dialect where
/// this ABI reads it in both (`abi_reads_anyke`), so an admission here is an
/// admission there; a refusal there means the two gates disagree, a wz
/// defect with no C caller left to tell — so a debug build stops on it rather
/// than dropping the reply unseen.
fn admitted_at_the_abi(staged: Result<(), wz_session_core::query_sink::ReplyError>) {
    debug_assert_eq!(
        staged,
        Ok(()),
        "the core reply gate refused a reply z_query_reply had admitted"
    );
}

/// The `_anyke` this ABI answers with: pico's reading, where the core responder
/// that stages the reply reads the same flag.
///
/// The two readings agree on every UTF-8 list
/// (`the_abi_admits_no_reply_the_core_responder_would_refuse` measures it). They
/// part on a list that is not UTF-8, where pico's byte scan still finds a
/// `;`-bounded `_anyke` and the core reads the guarantee
/// ([`ReplyKeyExpr::from_parameter_bytes`]). Admitting there would hand the C
/// program `Z_OK` for a reply the responder then refuses, so the ABI reads what both
/// read.
fn abi_reads_anyke(parameters: &[u8]) -> bool {
    parameters_has_anyke(parameters)
        && ReplyKeyExpr::from_parameter_bytes(Some(parameters)) == ReplyKeyExpr::Any
}

/// A text a query's marshal reads: where the view holds it, for the one call the marshal is handed
/// to ([`QueryMarshal::new`]), or a copy of the marshal's own, for a query kept past it
/// ([`QueryMarshal::kept_texts`]).
enum QueryText<T: ?Sized> {
    /// The view's, which outlives the marshal that reads it.
    Lent(*const T),
    /// The marshal's own, on the heap, in a library without the process pools.
    #[cfg(not(wz_process_pools))]
    Owned(Box<T>),
    /// The marshal's own, in the payload block `copy` holds and gives back when it
    /// drops, the text read from it in the form it was copied from.
    #[cfg(wz_process_pools)]
    Pooled { copy: crate::bytes::ByteBuf },
}

/// The forms a query's text takes: its key is UTF-8 and its parameters are bytes. A copy in the
/// process pools holds only the bytes, read back in the form they were copied from.
trait TextForm {
    /// The text `bytes` are a copy of.
    ///
    /// # Safety
    /// `bytes` are a copy of a text of this form.
    #[cfg(wz_process_pools)]
    unsafe fn of_copy(bytes: &[u8]) -> &Self;
}

impl TextForm for str {
    #[cfg(wz_process_pools)]
    unsafe fn of_copy(bytes: &[u8]) -> &str {
        // SAFETY: the caller's: the bytes are a copy of a text's, so they are UTF-8 as it is.
        unsafe { core::str::from_utf8_unchecked(bytes) }
    }
}

impl TextForm for [u8] {
    #[cfg(wz_process_pools)]
    unsafe fn of_copy(bytes: &[u8]) -> &[u8] {
        bytes
    }
}

impl<T: ?Sized + TextForm> QueryText<T> {
    fn get(&self) -> &T {
        match self {
            // SAFETY: a lent text outlives the marshal that holds it (`QueryMarshal::new`).
            Self::Lent(text) => unsafe { &**text },
            #[cfg(not(wz_process_pools))]
            Self::Owned(text) => text,
            // SAFETY: the block holds a copy of a text of this form (`pooled_text`,
            // `pooled_bytes`).
            #[cfg(wz_process_pools)]
            Self::Pooled { copy } => unsafe { T::of_copy(copy.as_slice()) },
        }
    }
}

#[cfg(wz_process_pools)]
impl QueryText<str> {
    /// A copy of `text` of the marshal's own, in the process pools' payload blocks.
    fn pooled_text(text: &str) -> Result<Self, crate::bytes::NoRoom> {
        Ok(Self::Pooled {
            copy: crate::bytes::ByteBuf::copy_of(text.as_bytes())?,
        })
    }
}

#[cfg(wz_process_pools)]
impl QueryText<[u8]> {
    /// A copy of `bytes` of the marshal's own, in the process pools' payload blocks.
    fn pooled_bytes(bytes: &[u8]) -> Result<Self, crate::bytes::NoRoom> {
        Ok(Self::Pooled {
            copy: crate::bytes::ByteBuf::copy_of(bytes)?,
        })
    }
}

/// What an escaped copy of a query owns of the query it was copied from
/// ([`QueryMarshal::escaped_parts`]).
struct EscapedParts {
    payload: crate::bytes::ByteBuf,
    attachment: crate::bytes::ByteBuf,
    encoding: Option<crate::encoding::EncodingState>,
    texts: (QueryText<str>, QueryText<[u8]>),
}

/// A query kept past its dispatch: the id of the engine's keep, released once, at the drop, and
/// the session, held weakly as zenoh-pico's `_z_query_t` holds its session, so a copy kept past its
/// session holds none of the session's memory. The query's key and parameters are the copy's own
/// ([`QueryMarshal::kept_texts`]).
struct Deferred {
    engine: EngineHandle,
    id: wz_capi_port::HeldQueryId,
}

impl Deferred {
    /// Answer the query, whose key is `query_key`, now, on its own route
    /// ([`wz_capi_port::SessionEngine::reply_held`]); a session gone answers nothing.
    fn reply(&self, query_key: &str, answer: &mut dyn FnMut(&mut dyn ReplyOut)) {
        if let Some(engine) = self.engine.upgrade() {
            wz_capi_port::SessionEngine::reply_held(&*engine, self.id, query_key, answer);
        }
    }

    /// Whether the session the query came in on has been closed, or is gone.
    fn session_closed(&self) -> bool {
        <crate::session::EngineHold as wz_capi_port::EngineHolder>::handle_closed(&self.engine)
    }
}

impl Drop for Deferred {
    fn drop(&mut self) {
        // A session gone took its keep of the query with its memory.
        if let Some(engine) = self.engine.upgrade() {
            wz_capi_port::SessionEngine::release_held(&*engine, self.id);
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

/// The owned marshal behind a borrowed `z_loaned_query_t` during one callback.
///
/// Reads the query's keyexpr, parameters and value where the wz [`QueryView`] holds them for the
/// call, caches the loaned views the accessors hand back, and hands each reply the callback asks
/// for to the dispatch's responder as it is asked for ([`Self::answer_with`]).
pub(crate) struct QueryMarshal {
    keyexpr: QueryText<str>,
    parameters: QueryText<[u8]>,
    /// pico's `_anyke`: whether this query accepts replies under ANY key rather
    /// than only keys it covers. Derived from `parameters` at marshal time (see
    /// [`parameters_has_anyke`]) — the same derivation pico does, and the gate
    /// `z_query_reply` consults.
    anyke: bool,
    /// R311y559 — the query's `(zid, eid, sn)` source triple, in the pico ABI
    /// shape `z_query_source_info` hands back a POINTER to. Stored rather than
    /// synthesised per call for the same reason every cached view here is: the
    /// accessor returns a pointer, and a stack temporary would dangle.
    source_info: Option<crate::pubsub::z_source_info_t>,
    /// The query's ENCODING, if it carried one. Unlike the payload this stays
    /// an `Option`, because `z_query_encoding` hands back a POINTER and pico
    /// distinguishes "no encoding" from "the default encoding". Held in the
    /// marshal and pointed at by `loaned_encoding` once [`Self::bind`] runs, so
    /// it is let go of with the marshal and costs no allocation of its own.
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
    /// What the FACE's queries are held through ([`QueryHolder`]), lent by the dispatch for the
    /// length of the callback this marshal is handed to ([`Self::with_holder`]), as the responder
    /// is. `None` on an escaped copy, which asks its held query instead, and on one built outside
    /// a dispatch (a test fixture), which is exactly the case that cannot be escaped — see
    /// [`clone_query_marshal`].
    ///
    /// It also says whether the session has been closed: a reply on a query whose
    /// session has been closed answers `_Z_ERR_SESSION_CLOSED`, as pico's
    /// `z_query_reply*` do before anything else (`vendor/zenoh-pico/src/api/api.c`,
    /// `_z_session_weak_upgrade_if_open`). Only an ESCAPED query can meet a closed
    /// session: a callback's own query cannot outlive the session it runs on.
    holder: Option<NonNull<dyn QueryHolder>>,
    /// The session a query is kept on, lent with [`Self::holder`] for the callback's call by the
    /// queryable's place, which keeps it weakly ([`QueryableKept`]), as an escape keeps it
    /// ([`Deferred`]).
    session: Option<NonNull<EngineHandle>>,
    /// R2953 — whether the session asked this query of itself: the half of
    /// the query's route the rid alone does not name.
    is_local: bool,
    /// Present only on an ESCAPED marshal: the query held past its dispatch,
    /// which a reply issued long after it goes through. `None` means this
    /// marshal is the ordinary borrowed one, whose replies go to the dispatch's
    /// responder while the callback runs ([`Self::answer_with`]). Each escape is its own hold (pushing the same
    /// query into two channels is legal), released on its own drop; an escaped
    /// marshal is the end of the chain and is not escaped again.
    deferred: Option<Deferred>,
    /// The dispatch's responder, while the callback this marshal is handed to runs
    /// ([`Self::answer_with`]), and none otherwise.
    ///
    /// A `Cell` because the accessors receive `*const z_loaned_query_t`. The soundness anchor is
    /// pico's callback contract, and it is the ONLY anchor: one query's callback — and any
    /// `z_query_reply` on its loaned query — runs on the session's single read task, inside the
    /// dispatch that lent the responder, so the responder is used by nothing else while it is set.
    /// This marshal is valid for exactly the duration of one `call`, the same scope pico gives its
    /// own `z_loaned_query_t`; using the pointer after the callback returns, or from another
    /// thread, is undefined behaviour, in pico too, whose loaned query is only escapable via
    /// `z_query_take_from_loaned`.
    responder: Cell<Option<NonNull<dyn ReplyOut>>>,
    /// What the canon check found of the query's own key, from the first reply that names it with
    /// the loan [`z_query_keyexpr`] hands out ([`Self::own_key`]): a query is answered with its own
    /// key more often than with any other, and the key does not change while the marshal holds it,
    /// so it is judged once however many replies name it. A `Cell` for the reason
    /// [`Self::responder`] is one.
    own_verdict: Cell<KeyVerdict>,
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
    unsafe fn new(view: &dyn QueryView) -> Self {
        // Read where the view holds them, as the payload is: the marshal is dropped before the
        // view's borrow ends, and an escaped copy keeps copies of its own.
        let parameters = view.parameters().unwrap_or_default();
        Self {
            keyexpr: QueryText::Lent(view.keyexpr() as *const str),
            anyke: abi_reads_anyke(parameters),
            parameters: QueryText::Lent(parameters as *const [u8]),
            // Absence collapses to EMPTY here, not to a flag: the accessors
            // must hand C a pointer either way (see the field docs).
            payload: view
                .payload()
                .map(|payload| crate::bytes::ByteBuf::lent(payload))
                .unwrap_or_default(),
            attachment: view
                .attachment()
                .map(|attachment| crate::bytes::ByteBuf::lent(attachment))
                .unwrap_or_default(),
            // Read where the view holds it, as the payload is: the marshal is dropped before the
            // view's borrow ends, and an escaped copy keeps a copy of its own.
            encoding: view
                .encoding_parts()
                .map(|(packed_id, schema)| crate::encoding::EncodingState::lent(packed_id, schema)),
            // R311y559 — carried through the SAME projection the sample plane
            // uses, so a `(zid, eid, sn)` read off a query and one read off a
            // sample cannot render differently.
            source_info: view.source_info().map(crate::pubsub::source_info_of),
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
            rid: view.rid(),
            qos: view.qos(),
            holder: None,
            session: None,
            is_local: view.is_local(),
            deferred: None,
            responder: Cell::new(None),
            own_verdict: Cell::new(KeyVerdict::Unread),
        }
    }

    /// Lend what the FACE's queries are held through, so this marshal can be escaped. Called only
    /// by the dispatch; a marshal without it is un-escapable by construction.
    ///
    /// # Safety
    /// The marshal is dropped before the borrow of `holder` ends, as it is before the borrow of
    /// the view it was built from ([`Self::new`]).
    unsafe fn with_holder(mut self, holder: &dyn QueryHolder) -> Self {
        let lent = NonNull::from(holder);
        // SAFETY: only the lifetime is erased; the caller's contract keeps the pointer inside the
        // borrow, and an escaped copy does not take it (`Self::deep_copy_deferred`).
        self.holder = Some(unsafe {
            core::mem::transmute::<NonNull<dyn QueryHolder + '_>, NonNull<dyn QueryHolder>>(lent)
        });
        self
    }

    /// Lend the session the face's queries are kept on, which an escape holds while the program
    /// holds the query. Called only by the dispatch, with [`Self::with_holder`].
    ///
    /// # Safety
    /// The marshal is dropped before the borrow of `session` ends.
    unsafe fn with_session(mut self, session: &EngineHandle) -> Self {
        self.session = Some(NonNull::from(session));
        self
    }

    /// The session the face's queries are kept on, while the dispatch lends it.
    fn session(&self) -> Option<&EngineHandle> {
        // SAFETY: `Self::with_session`'s contract: the pointer is live for as long as this marshal.
        self.session.map(|session| unsafe { &*session.as_ptr() })
    }

    /// What the face's queries are held through, while the dispatch lends it.
    fn holder(&self) -> Option<&dyn QueryHolder> {
        // SAFETY: `Self::with_holder`'s contract: the pointer is live for as long as this marshal.
        self.holder.map(|holder| unsafe { &*holder.as_ptr() })
    }

    /// Whether the session this query arrived on has been closed: the held query's answer for an
    /// escaped copy, the face's while the callback runs.
    fn session_closed(&self) -> bool {
        match self.deferred.as_ref() {
            Some(held) => held.session_closed(),
            None => self.holder().is_some_and(|holder| holder.session_closed()),
        }
    }

    /// The key and the parameters of a copy kept past the dispatch, the copy's own: in the
    /// process pools' payload blocks, reserved before the first session opened, whose having
    /// no room for them refuses the copy as zenoh-pico refuses a copy it cannot allocate; on the
    /// heap in a library without the pools, as its other objects are.
    fn kept_texts(&self) -> Result<(QueryText<str>, QueryText<[u8]>), crate::bytes::NoRoom> {
        #[cfg(not(wz_process_pools))]
        let texts = (
            QueryText::Owned(Box::from(self.keyexpr.get())),
            QueryText::Owned(Box::from(self.parameters.get())),
        );
        #[cfg(wz_process_pools)]
        let texts = (
            QueryText::pooled_text(self.keyexpr.get())?,
            QueryText::pooled_bytes(self.parameters.get())?,
        );
        Ok(texts)
    }

    /// What a copy kept past the dispatch owns of this query, each in a place of its own: its
    /// payload and its attachment, its encoding's schema, and its key and parameters
    /// ([`Self::kept_texts`]). Made in one body before the hold is taken, so that the want of room
    /// for any of them holds nothing open and lets go of what was copied before it.
    fn escaped_parts(&self) -> Result<EscapedParts, crate::bytes::NoRoom> {
        Ok(EscapedParts {
            payload: self.payload.try_clone()?,
            attachment: self.attachment.try_clone()?,
            encoding: self
                .encoding
                .as_ref()
                .map(crate::encoding::EncodingState::kept)
                .transpose()?,
            texts: self.kept_texts()?,
        })
    }

    /// An INDEPENDENT copy bound to a DEFERRED responder — what
    /// `z_query_take_from_loaned` hands back.
    ///
    /// The copy owns everything the accessors read, so it stays valid for as
    /// long as the C program keeps it; the cached views stay UNBOUND until
    /// [`Self::bind`] runs at the copy's final address (see
    /// [`crate::pubsub::SampleParts::kept`]). It holds no responder of
    /// the dispatch: its replies go through `held`. `parts` ([`Self::escaped_parts`]) are the
    /// copy's own, made before the hold is taken, so that no room for them holds nothing open.
    fn deep_copy_deferred(&self, held: Deferred, parts: EscapedParts) -> Self {
        let EscapedParts {
            payload,
            attachment,
            encoding,
            texts: (keyexpr, parameters),
        } = parts;
        Self {
            keyexpr,
            parameters,
            anyke: self.anyke,
            encoding,
            source_info: self.source_info,
            payload,
            attachment,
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
            rid: self.rid,
            qos: self.qos,
            // The COPY is the escaped end of the chain: it carries the held query, which is what
            // makes it un-escapable ([`clone_query_marshal`]) and what says whether its session
            // has since been closed; the face's holder was lent for the callback alone.
            holder: None,
            session: None,
            is_local: self.is_local,
            deferred: Some(held),
            responder: Cell::new(None),
            // The copy's key holds the bytes this verdict was found of.
            own_verdict: Cell::new(self.own_verdict.get()),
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
    /// (`pubsub.rs`) is built in the callback frame and never moved;
    /// [`QueryableState`] binds after its `Box::new`. Both reach the same
    /// invariant — bind at the final address.
    fn bind(&mut self) {
        self.loaned_keyexpr =
            z_loaned_keyexpr_t::borrowed(self.keyexpr.get().as_ptr(), self.keyexpr.get().len());
        self.loaned_payload = z_loaned_bytes_t::borrowed(&self.payload);
        self.loaned_attachment = z_loaned_bytes_t::borrowed(&self.attachment);
        if let Some(encoding) = self.encoding.as_ref() {
            self.loaned_encoding.handle =
                encoding as *const crate::encoding::EncodingState as *mut c_void;
        }
    }

    /// Run `call` with this marshal answering through `out`, the responder of the dispatch the
    /// query arrived in: each reply the callback asks for goes to it as it is asked for, read where
    /// the caller holds it, with nothing kept for later. The responder is let go of before this
    /// returns, inside its borrow.
    fn answer_with(&self, out: &mut dyn ReplyOut, call: impl FnOnce(&Self)) {
        let lent = NonNull::from(out);
        // SAFETY: only the lifetime is erased. The borrow of `out` ends only after the Cell is
        // emptied below, and the pointer is read only from the Cell, so it is never used past it.
        let lent = unsafe {
            core::mem::transmute::<NonNull<dyn ReplyOut + '_>, NonNull<dyn ReplyOut>>(lent)
        };
        self.responder.set(Some(lent));
        call(self);
        self.responder.set(None);
    }

    /// The query's own key as a reply names it with the loan [`z_query_keyexpr`] hands out: judged
    /// as [`crate::keyexpr::canon_key`] judges the key of every reply, the first time, and read
    /// from the verdict kept after.
    fn own_key(&self) -> Result<CanonKey<'_>, ZResult> {
        let text = self.keyexpr.get();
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

    /// Hand a reply the C callback asked for to the query's responder: the held query's for an
    /// ESCAPED query, whose callback returned long ago, and the dispatch's while the callback
    /// runs. A marshal that has neither, built outside a dispatch, has no route to answer.
    ///
    /// # Safety
    /// Caller must be inside the callback that owns this marshal (the pico
    /// single-threaded-callback contract), so nothing else uses the responder.
    unsafe fn reply(&self, keyexpr: &str, reply: PendingReply) -> ZResult {
        if let Some(held) = self.deferred.as_ref() {
            emit_held(held, self.keyexpr.get(), keyexpr, reply, self.qos);
            return Z_OK;
        }
        let Some(mut lent) = self.responder.get() else {
            return crate::result::Z_ERR_GENERIC;
        };
        // SAFETY: the caller's: the responder is set only while the callback runs, inside its
        // borrow, and nothing else uses it then (`Self::answer_with`).
        let mut out: &mut dyn ReplyOut = unsafe { lent.as_mut() };
        flush_one(&mut out, keyexpr, reply, self.qos);
        Z_OK
    }
}

/// R2953 — the marshal IS the query the dispatch handed the callback, so it is
/// what an escape keeps ([`QueryHolder::keep_query`]). Only what the hold
/// reads is answered from the marshal's own fields; an empty payload or
/// attachment reads as absent, as the view it was built from would.
impl QueryView for QueryMarshal {
    fn keyexpr(&self) -> &str {
        self.keyexpr.get()
    }
    fn parameters(&self) -> Option<&[u8]> {
        Some(self.parameters.get())
    }
    fn attachment(&self) -> Option<&[u8]> {
        (!self.attachment.is_empty()).then_some(self.attachment.as_slice())
    }
    fn payload(&self) -> Option<&[u8]> {
        (!self.payload.is_empty()).then_some(self.payload.as_slice())
    }
    fn rid(&self) -> wz_session_core::wire_id::RequestId {
        self.rid
    }
    fn is_local(&self) -> bool {
        self.is_local
    }
    fn qos(&self) -> wz_session_core::sample::QosLevel {
        self.qos
    }
}

/// Read the marshal behind a loaned query, or `None` if the pointer is null or
/// the marshal is spent (its callback already returned).
///
/// # Safety
/// `query` must be null or a pointer this crate handed to a query callback.
unsafe fn query_marshal<'a>(query: *const z_loaned_query_t) -> Option<&'a QueryMarshal> {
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

crate::abi::closure_shares_the_block!(z_owned_closure_query_t);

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

/// A C queryable's closure as its row holds it: the queryable plane's instantiation of the shared
/// [`crate::ffi::CClosure`] mechanism, kept in the queryable's place, the place's object the
/// context of the row's raw callback ([`queryable_sink_at`]). Its `Drop` invokes the C
/// `drop(context)` exactly once, when the engine lets the row's callback go after its last call.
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

/// Hand `view` to the C callback of `closure`, marshalled into the borrowed `z_loaned_query_t`
/// it reads for the length of the call, each reply it asks for written into `out` and an escape
/// it asks for held through `holder`, the face's, which the call lends.
///
/// The marshal (and so the borrowed keyexpr / payload) is valid only for the duration of that
/// call — pico's contract, which is why the C side must copy anything it keeps.
fn hand_query(
    closure: &CQueryClosure,
    view: &dyn QueryView,
    out: &mut dyn ReplyOut,
    holder: &dyn QueryHolder,
    session: &EngineHandle,
) {
    let call = match closure.call {
        Some(f) => f,
        None => return,
    };
    // SAFETY: the marshal is dropped at the end of this call, inside the borrows of `view`,
    // `holder` and `session`.
    let mut marshal = unsafe {
        QueryMarshal::new(view)
            .with_holder(holder)
            .with_session(session)
    };
    // Bind AFTER the move out of `new` — the marshal is at its final
    // address only here. See `QueryMarshal::bind`.
    marshal.bind();
    // Each reply the callback asks for goes to `out` as it is asked for.
    marshal.answer_with(out, |marshal| {
        let query_ptr = marshal as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: `call` is the C callback; `marshal` outlives the call and the
        // borrowed query is valid only for its duration (pico contract).
        // A panic unwinding OUT of the C callback across this `extern "C"` boundary
        // is UB and would tear down the thread dispatching it, so it is caught here.
        let ctx = closure.context.0;
        let Some(_in_callback) = crate::ffi::InCallback::enter() else {
            return;
        };
        let _ = crate::ffi::catch(|| unsafe {
            call(query_ptr, ctx);
        });
    });
}

/// A C queryable's closure as the engine holds it in the queryable's row: the closure lies in the
/// queryable's place ([`QueryablePlace`]), whose object, at `object`, is the context of a raw
/// callback ([`QueryableSink::raw`]). The engine calls it through a shared borrow, from any thread
/// and from inside itself, and lets go of it once, after its last call, which takes the closure out
/// of the place and drops it: its C `drop(context)` runs, and the place goes back if its owner let
/// go of it first. Nothing is allocated for it.
///
/// # Safety
/// `object` is the object of a live place filled for an
/// `Answering<T, QueryableKept>` (`crate::object_slot::Answering`), whose kept closure is
/// counted in it and taken out by nothing but the sink made here.
unsafe fn queryable_sink_at<T>(object: *mut T) -> QueryableSink {
    /// # Safety
    /// `context` is the object of a place whose kept closure the sink's release has not taken out.
    unsafe fn call<T>(
        context: *mut c_void,
        view: &dyn QueryView,
        out: &mut dyn ReplyOut,
        holder: &dyn QueryHolder,
    ) {
        // SAFETY: the caller's contract: the closure stands in the place, read through a shared
        // borrow.
        let kept =
            unsafe { &*crate::object_slot::kept_at::<T, QueryableKept>(context.cast::<T>()) };
        hand_query(&kept.closure, view, out, holder, &kept.engine);
    }
    /// # Safety
    /// As `call`'s, and nothing calls either again.
    unsafe fn release<T>(context: *mut c_void) {
        // SAFETY: the caller's contract: what the place keeps is taken out once, here, and dropped
        // out of it, as its closure's drop may give the place back.
        let kept = unsafe {
            core::ptr::read(crate::object_slot::kept_at::<T, QueryableKept>(
                context.cast::<T>(),
            ))
        };
        drop(kept);
    }
    // SAFETY: `call` reads the closure in the place through a shared borrow, which a C closure
    // admits from any thread and from inside itself (pico calls it so, and `CQueryClosure` is
    // `Sync` for this plane); `release` takes it out once, which the engine does after the last
    // call, and the place stands until then, as the closure is counted in it.
    unsafe { QueryableSink::raw(call::<T>, object.cast::<c_void>(), Some(release::<T>)) }
}

/// Release a [`QueryMarshal`] in its place.
///
/// Dropping it drops its keep of the query ([`Deferred`]), which is what emits the
/// `ResponseFinal` — pico's `_z_query_clear` contract.
///
/// # Safety
/// `handle` must be a live `QueryMarshal` handle.
unsafe fn free_query_marshal(handle: *mut c_void) {
    crate::object_slot::release(handle.cast::<QueryMarshal>());
}

/// Escape a borrowed query into an owned one bound to a deferred responder.
///
/// # Safety
/// `src` must be null or a pointer this crate handed to a query callback.
unsafe fn clone_query_marshal(src: *const z_loaned_query_t) -> Result<*mut c_void, ZResult> {
    let Some(marshal) = query_marshal(src) else {
        return Err(crate::result::Z_ERR_GENERIC);
    };
    // Only a marshal the DISPATCH built can be escaped: the session it must reply through, held
    // weakly by the copy, and the holder the keep is taken through both come from there. A
    // marshal with neither is one this crate built outside a dispatch (a unit-test fixture), and
    // escaping it would produce an owned query with no way to answer, reported as a failure rather
    // than silently handed back. An escaped copy is the end of the chain and is not escaped again.
    if marshal.deferred.is_some() {
        return Err(crate::result::Z_ERR_GENERIC);
    }
    let (Some(holder), Some(engine)) = (marshal.holder(), marshal.session()) else {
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
        Ok(parts) => keep_escaped(marshal, holder, engine).map(|held| (held, parts)),
        Err(no_room) => Err(no_room.code()),
    };
    let (held, parts) = escaped?;
    let owned = slot.fill(marshal.deep_copy_deferred(held, parts));
    (*owned).bind();
    Ok(owned.cast::<c_void>())
}

/// The hold of `marshal`'s query an escaped copy keeps, taken through `holder` inside the C
/// callback, the copy holding `engine` weakly. R2953: the hold is taken HERE, inside the callback,
/// the handler job every terminator job of its drain batch runs after, which is what makes the hold
/// visible to the job it must suppress; one hold per escape. A keep the session has no row for is
/// pico's failed allocation of the copy, and a query the engine cannot keep is not escaped.
fn keep_escaped(
    marshal: &QueryMarshal,
    holder: &dyn QueryHolder,
    engine: &EngineHandle,
) -> Result<Deferred, ZResult> {
    match holder.keep_query(marshal) {
        Ok(Some(id)) => Ok(Deferred {
            engine: Clone::clone(engine),
            id,
        }),
        Ok(None) => Err(crate::result::Z_ERR_GENERIC),
        Err(wz_capi_port::Refusal::Closed) => Err(Z_ERR_SESSION_CLOSED),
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

/// Build an owned query closure from a callback + drop + context (pico
/// `z_closure_query`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_query(
    closure: *mut z_owned_closure_query_t,
    call: z_closure_query_callback_t,
    drop: crate::pubsub::z_closure_drop_callback_t,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        if closure.is_null() {
            return Z_ERR_NULL;
        }
        *closure = z_owned_closure_query_t {
            context,
            call,
            drop,
        };
        Z_OK
    })
}

/// Invoke a query closure directly (pico `z_closure_query_call`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_call(
    closure: *const z_loaned_closure_query_t,
    query: *mut z_loaned_query_t,
) {
    let _ = guarded(|| {
        if closure.is_null() {
            return Z_OK;
        }
        if let Some(call) = (*closure).call {
            call(query, (*closure).context);
        }
        Z_OK
    });
}

/// Zero an owned query closure (pico `z_internal_closure_query_null`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_closure_query_null(closure: *mut z_owned_closure_query_t) {
    crate::abi::obj_null(closure.cast(), &crate::abi::CLOSURE);
}

/// `true` iff the closure holds a callback (pico
/// `z_internal_closure_query_check`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_closure_query_check(
    closure: *const z_owned_closure_query_t,
) -> bool {
    crate::abi::closure_check(closure.cast())
}

/// Borrow an owned query closure (pico `z_closure_query_loan`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_loan(
    closure: *const z_owned_closure_query_t,
) -> *const z_loaned_closure_query_t {
    closure as *const z_loaned_closure_query_t
}

/// Move-cast an owned query closure (pico `z_closure_query_move`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_move(
    closure: *mut z_owned_closure_query_t,
) -> *mut z_moved_closure_query_t {
    closure as *mut z_moved_closure_query_t
}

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
/// With `local-queryable` the struct gains `allowed_origin` after `complete`
/// (`#if Z_FEATURE_LOCAL_QUERYABLE == 1` upstream), 8 B with its alignment.
#[repr(C)]
pub struct z_queryable_options_t {
    pub complete: bool,
    #[cfg(feature = "local-queryable")]
    pub allowed_origin: crate::locality::z_locality_t,
}

crate::locality::locality_option_field!(z_queryable_options_t, allowed_origin, "local-queryable");

/// Fill default queryable options (pico `z_queryable_options_default`):
/// `complete = false`, the incomplete default, and with `local-queryable` an
/// `allowed_origin` of `Z_LOCALITY_ANY`.
#[no_mangle]
pub unsafe extern "C" fn z_queryable_options_default(options: *mut z_queryable_options_t) {
    if !options.is_null() {
        (*options).complete = false;
        #[cfg(feature = "local-queryable")]
        {
            (*options).allowed_origin = crate::locality::Z_LOCALITY_ANY;
        }
    }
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

crate::option_fields::unstable_option_fields!(z_query_reply_options_t {
    source_info: *mut crate::pubsub::z_source_info_t = core::ptr::null_mut(),
});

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

/// Fill default reply options (pico `z_query_reply_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_options_default(options: *mut z_query_reply_options_t) {
    if options.is_null() {
        return;
    }
    (*options).encoding = core::ptr::null_mut();
    (*options).congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    (*options).priority = Z_PRIORITY_DEFAULT;
    (*options).timestamp = core::ptr::null_mut();
    (*options).is_express = false;
    (*options).attachment = core::ptr::null_mut();
    #[cfg(feature = "unstable-api")]
    {
        (*options).source_info = core::ptr::null_mut();
    }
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

crate::option_fields::unstable_option_fields!(z_query_reply_del_options_t {
    source_info: *mut crate::pubsub::z_source_info_t = core::ptr::null_mut(),
});

/// Fill default del-reply options (pico `z_query_reply_del_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_del_options_default(
    options: *mut z_query_reply_del_options_t,
) {
    if options.is_null() {
        return;
    }
    (*options).congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    (*options).priority = Z_PRIORITY_DEFAULT;
    (*options).timestamp = core::ptr::null_mut();
    (*options).is_express = false;
    (*options).attachment = core::ptr::null_mut();
    #[cfg(feature = "unstable-api")]
    {
        (*options).source_info = core::ptr::null_mut();
    }
}

/// Err-reply options (pico `z_query_reply_err_options_t`) — `{ encoding }`.
#[repr(C)]
pub struct z_query_reply_err_options_t {
    /// `z_moved_encoding_t*` — opaque; see [`z_query_reply_options_t::encoding`].
    pub encoding: *mut c_void,
}

/// Fill default err-reply options (pico `z_query_reply_err_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_err_options_default(
    options: *mut z_query_reply_err_options_t,
) {
    if !options.is_null() {
        (*options).encoding = core::ptr::null_mut();
    }
}

// --- queryable handle ------------------------------------------------------

/// Behind a `z_owned_queryable_t` handle: the C queryable's id in the session's
/// responder SSOT. Letting go of it retracts the declaration — removing it from the
/// SSOT (so no future face replays it) and dropping every live face's wz
/// queryable, which emits each wire undeclare and lets the row's callback go
/// (→ the C `drop(context)`). It lies in its place ([`QueryablePlace`]) beside the C
/// closure the row calls, which outlives it until the row lets go of it.
pub(crate) struct QueryableState {
    /// The session's engine on the tokio engine, whose places are its pools' and hold none. On the
    /// cooperative engine the place's lender holds it (`crate::object_slot::entity_engine`).
    #[cfg(feature = "engine-tokio")]
    engine: crate::session::EngineHold,
    /// The declaration, once made: the place is filled before the queryable is declared, as the
    /// closure its row calls lies in it, and one whose declaration was refused is let go of with
    /// none.
    declared: Option<DeclaredQueryable>,
    /// The loan `z_queryable_keyexpr` hands back: the key as the session's record of the
    /// queryable keeps it, with the declaration the record holds that the key begins with
    /// ([`crate::keyexpr::record_loan`]).
    loaned_keyexpr: z_loaned_keyexpr_t,
}

/// A queryable's declaration: its row in the session ([`EntityRow`]), whose record of the queryable
/// keeps its key and its entity id and holds the declaration pico makes for the key's non-wild
/// prefix, from the declaration until the queryable is retracted; the door keeps no copy of the
/// key.
struct DeclaredQueryable {
    row: EntityRow,
    /// The session and the declaration the record holds that the key begins with, as the
    /// declaration lent it ([`wz_capi_port::Declared::key`]): what the loan of the key names, and
    /// what a key made of the loan holds.
    record: crate::keyexpr::RecordKey,
}

/// A queryable reaches its session's engine through its place, whose lender keeps the one count.
impl crate::object_slot::SessionEntity for QueryableState {
    #[cfg(not(feature = "engine-tokio"))]
    type Placed = QueryablePlace;

    #[cfg(feature = "engine-tokio")]
    fn kept_engine(&self) -> &crate::session::EngineHold {
        &self.engine
    }
}

/// Point the cached loan of the queryable at `state` at `lent`, the key the session's record of
/// the queryable keeps as its declaration answered it, once declared and placed, naming the engine
/// where the queryable reaches it.
///
/// A queryable already gone when its declaration returned answers no key: no loan is bound,
/// and `z_queryable_keyexpr` lends the empty loan it was filled with.
///
/// # Safety
/// `state` is a live queryable filled in a place
/// [`Slot::take_entity`](crate::object_slot::Slot::take_entity) took, read through the pointer it
/// was filled at, and its owner holds it.
unsafe fn bind_queryable(state: *mut QueryableState, lent: wz_capi_port::KeyView) {
    if lent.is_absent() {
        return;
    }
    // The record names the engine where the queryable reaches it, standing while the state does.
    // SAFETY: the caller's.
    let record = crate::keyexpr::RecordKey::lent(
        unsafe { crate::object_slot::entity_engine(state) },
        lent.own,
    );
    // SAFETY: the caller's: the state is live and its owner holds it.
    let state = unsafe { &mut *state };
    let Some(declared) = state.declared.as_mut() else {
        return;
    };
    declared.record = record;
    state.loaned_keyexpr = crate::keyexpr::record_loan(lent, &declared.record);
}

/// What a queryable's place keeps for its row past the queryable's handle: the C closure the row
/// calls and lets go of after its last call, and for a background queryable a hold on its
/// session's count, so the session's close waits for the closure as pico's does
/// (`_z_sync_group_wait`). Let go of in that order, by the row's release.
pub(crate) struct QueryableKept {
    closure: CQueryClosure,
    // Held for its drop, which lets the session's count go after the closure; never read.
    _session: Option<crate::ffi::HeldIn>,
    /// The session the queryable is declared on, which a query its callback keeps holds while the
    /// program does: weakly here, so the row the session keeps this in holds no count of it.
    engine: EngineHandle,
}

// The row's release takes the whole part out, so its place ends nothing of it.
impl crate::object_slot::KeptPast for QueryableKept {}

/// A queryable's place: its state, which its owner lets go of, and what its row keeps past it; the
/// last of the owner and the row gives the place back (`crate::object_slot::Answering`).
pub(crate) type QueryablePlace = crate::object_slot::Answering<QueryableState, QueryableKept>;

/// Owned queryable (pico `z_owned_queryable_t`). Handle model, as publisher /
/// subscriber (see [`crate::abi`]).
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
    #[inline]
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }
}

/// Let go of a queryable: its declaration is retracted, which lets its row's callback go after
/// its last call, the release waits for the closure to be let go of (pico's `_z_sync_group_wait`)
/// unless it is made from inside a callback; the session's record of it, and the key it keeps, go
/// with the retraction. The place goes back with the last of the handle and the closure.
///
/// # Safety
/// `h` must be a live `QueryableState` handle, let go of once.
unsafe fn free_queryable(h: *mut c_void) {
    let state = h as *mut QueryableState;
    if let Some(row) = (*state).declared.as_ref().map(|declared| declared.row) {
        wz_capi_port::SessionEngine::undeclare_entity(
            crate::session::EngineHold::as_ref(crate::object_slot::entity_engine(state)),
            row,
        );
    }
    crate::object_slot::closures_of::<QueryableState, QueryableKept>(state).wait_none();
    crate::object_slot::retire_entity::<QueryableState, QueryableKept>(state);
}

impl_handle_ownership7!(
    z_owned_queryable_t,
    z_loaned_queryable_t,
    z_moved_queryable_t,
    free_queryable,
    z_internal_queryable_null,
    z_internal_queryable_check,
    z_queryable_loan,
    z_queryable_loan_mut,
    z_queryable_move,
    z_queryable_take,
    z_queryable_drop
);

// --- declare / undeclare ---------------------------------------------------

/// The body both queryable doors share, out of line so neither export holds a copy of it, as the
/// subscriber's doors share theirs (`crate::pubsub`): the moved closure taken, the session and the
/// key read and checked, the queryable's place taken and the closure put in it, and the queryable
/// declared on the key with its row calling the closure there. The place is taken after the key's
/// checks and before anything is declared, so a session with no place left declares nothing.
///
/// Answers the queryable's state, declared. The moved closure is consumed on EVERY path (pico's
/// contract): `CQueryClosure` owns the C `drop(context)` from the first line, so any refusal below
/// drops it, and a refused declaration lets go of the row's callback, which drops it, and of the
/// place. A `background` queryable's closure holds its session's count open until it is let go of.
///
/// # Safety
/// As the doors': `zs` and `keyexpr` null or live loans, `callback` null or a valid moved query
/// closure, `options` null or valid.
#[inline(never)]
unsafe fn declare_queryable_with(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
    background: bool,
) -> Result<*mut QueryableState, ZResult> {
    if callback.is_null() {
        return Err(Z_ERR_NULL);
    }
    let owned = &mut (*callback)._this;
    let closure = CQueryClosure::uncounted(owned.context, owned.call, owned.drop);
    *owned = z_owned_closure_query_t::null_value();

    let (handle, ke) =
        crate::session::declaration_prologue(zs, keyexpr, crate::session::OnClosed::Refuse)?;
    let Some(slot) = crate::object_slot::Slot::<QueryablePlace>::take_entity(
        crate::session::engine_held(handle),
        crate::object_slot::Kind::Queryable,
    ) else {
        return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    };
    let (complete, allowed_origin) = if options.is_null() {
        (false, crate::locality::default_locality!("local-queryable"))
    } else {
        ((*options).complete, (*options).allowed_origin())
    };
    let session = crate::write_filter::PicoSession::of(handle);
    let state = slot
        .fill_answering(
            QueryableState {
                #[cfg(feature = "engine-tokio")]
                engine: crate::session::EngineHold::clone(session.engine),
                declared: None,
                loaned_keyexpr: z_loaned_keyexpr_t::borrowed(core::ptr::null(), 0),
            },
            QueryableKept {
                closure,
                _session: background.then(|| crate::session::session_count(zs).hold()),
                engine: crate::session::EngineHold::downgrade(session.engine),
            },
        )
        .cast::<QueryableState>();
    // The closure lies in the place now, counted there before the row can call it or let it go.
    let kept = crate::object_slot::kept_at::<QueryableState, QueryableKept>(state);
    crate::object_slot::count_in_entity::<QueryableState, QueryableKept, _>(
        state,
        &mut (*kept).closure,
    );
    match declare_queryable_on(
        session,
        ke,
        declared_of(keyexpr),
        complete,
        allowed_origin,
        // One callback for the queryable, kept in its row and lent each face's holder per query,
        // as the subscriber's and the liveliness subscriber's doors hand theirs.
        queryable_sink_at(state),
    ) {
        Ok(declared) => {
            (*state).declared = Some(DeclaredQueryable {
                row: declared.id,
                record: crate::keyexpr::RecordKey::UNLENT,
            });
            // The loan names the state where it lies, which is where it stays; a background
            // queryable has no handle to lend it through.
            if !background {
                bind_queryable(state, declared.key);
            }
            Ok(state)
        }
        Err(code) => {
            // The refused row let go of the closure; the place goes back with the state.
            crate::object_slot::retire_entity::<QueryableState, QueryableKept>(state);
            Err(code)
        }
    }
}

/// Declare a queryable the way pico's `z_declare_queryable` does, for whatever
/// answers it: the key's declaration, then the queryable announced on it.
///
/// R311y554 — `allowed_origin` is the caller's with `local-queryable` and
/// `Locality::Remote` without it: `Z_FEATURE_LOCAL_QUERYABLE` defaults to 0
/// upstream, so a default pico build has no local queryable at all and its
/// `z_queryable_options_t` carries no `allowed_origin` field.
/// R2959 — pico declares the queryable's NON-WILD PREFIX and announces the
/// queryable ON that declaration, the wild tail as suffix
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(&q._key, _Z_RC_IN_VAL(zn));`)
/// — unlike the subscriber, which announces on the caller's key. Measured:
/// `DeclKexpr = demo/kd/qbl` then `DeclQueryable on K + "/*/x"`.
///
/// Shared by the C entry points, whose answerer is a C closure, and by a
/// composite whose answerer is its own (an advanced publisher's cache): what
/// reaches a peer is decided here once, and the sink is the only thing that
/// differs.
pub(crate) fn declare_queryable_on(
    session: crate::write_filter::PicoSession<'_>,
    keyexpr: &str,
    existing: Option<&DeclaredKeyexpr>,
    complete: bool,
    allowed_origin: wz_session_core::locality::Locality,
    sink: QueryableSink,
) -> Result<wz_capi_port::Declared<EntityRow>, ZResult> {
    let request = wz_capi_port::DeclareRequest {
        keyexpr,
        own: wz_capi_port::OwnPrefix::NonWild,
        held: existing.and_then(|existing| existing.held_on(session.engine)),
        announced_on: None,
        // A peer or router-hat session retracts the queryable naming its key
        // (`_z_undeclare_queryable`) — the announced one, for a queryable.
        retracts_naming_key: crate::keyexpr::retraction_names_key(session.mode),
        order: wz_capi_port::EntityOrder::Queryable {
            complete,
            allowed_origin,
            sink,
        },
    };
    // The session's record holds the declaration the wire and the retraction name from here on,
    // by the hold the engine's key step took; the key is lent from the record.
    wz_capi_port::SessionEngine::declare_entity(
        crate::session::EngineHold::as_ref(session.engine),
        request,
    )
    .map_err(|refused| crate::refusal::declare_refusal_code(refused, crate::refusal::Door::Entity))
}

/// A pico queryable with no C handle around it, for a composite that answers with something other
/// than a C closure (an advanced publisher's cache, the admin space). The session's record of the
/// queryable keeps its key. It names no engine: its owner keeps the session it was declared on and
/// retracts it there ([`Self::retract`]).
#[cfg(any(feature = "advanced", feature = "admin-space"))]
pub(crate) struct PlainQueryable {
    row: EntityRow,
}

#[cfg(any(feature = "advanced", feature = "admin-space"))]
impl PlainQueryable {
    /// Declare a queryable on `keyexpr` answered by `sink`.
    pub(crate) fn declare(
        session: crate::write_filter::PicoSession<'_>,
        keyexpr: &str,
        existing: Option<&DeclaredKeyexpr>,
        complete: bool,
        sink: QueryableSink,
    ) -> Result<Self, ZResult> {
        // Declared as pico declares its own (`z_declare_queryable` with NULL options):
        // the default origin.
        let row = declare_queryable_on(
            session,
            keyexpr,
            existing,
            complete,
            crate::locality::default_locality!("local-queryable"),
            sink,
        )?
        .id;
        Ok(Self { row })
    }

    /// Retract the queryable from `engine`, the session it was declared on: once, by its owner,
    /// which lets go of it with this.
    pub(crate) fn retract(self, engine: &crate::session::EngineHold) {
        wz_capi_port::SessionEngine::undeclare_entity(
            crate::session::EngineHold::as_ref(engine),
            self.row,
        );
    }
}

/// Declare a queryable (pico `z_declare_queryable`). Consumes the moved
/// closure.
#[no_mangle]
pub unsafe extern "C" fn z_declare_queryable(
    zs: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
) -> ZResult {
    // A null out-parameter refuses the call before the closure is taken: it is still the
    // caller's.
    if queryable.is_null() {
        return Z_ERR_NULL;
    }
    guarded(
        || match declare_queryable_with(zs, keyexpr, callback, options, false) {
            Ok(state) => {
                *queryable = z_owned_queryable_t {
                    handle: state as *mut c_void,
                    _pad: [core::ptr::null_mut(); 3],
                };
                Z_OK
            }
            Err(code) => code,
        },
    )
}

/// Declare a background queryable (pico `z_declare_background_queryable`): the
/// declaration lives until the session is closed or dropped, with no handle
/// handed back.
///
/// The declaration is simply never retracted by a handle drop — the engine
/// holds it (and so the C closure) until the session is closed or dropped,
/// which is exactly pico's "until the corresponding session is closed or
/// dropped" contract. Its closure lies in a place of the session's, as a
/// queryable's with a handle does, given back once the row lets go of it, and
/// holds the session's count open meanwhile, so the close waits for it.
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_queryable(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
) -> ZResult {
    guarded(
        || match declare_queryable_with(zs, keyexpr, callback, options, true) {
            Ok(state) => {
                // No handle will undeclare it: its owner lets go of it at once, with no wait, and
                // the place stays with the row's callback until the session's close lets it go.
                crate::object_slot::retire_entity::<QueryableState, QueryableKept>(state);
                Z_OK
            }
            Err(code) => code,
        },
    )
}

/// Undeclare a queryable (pico `z_undeclare_queryable`): drops every face's wz
/// queryable (undeclare on the wire) and the callback (→ C `drop(context)`).
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_queryable(queryable: *mut z_moved_queryable_t) -> ZResult {
    guarded(|| {
        if queryable.is_null() {
            return Z_OK;
        }
        let handle = (*queryable)._this.handle;
        if !handle.is_null() {
            (*queryable)._this = z_owned_queryable_t::null_value();
            free_queryable(handle);
        }
        Z_OK
    })
}

/// Borrow a queryable's keyexpr (pico `z_queryable_keyexpr`).
#[no_mangle]
pub unsafe extern "C" fn z_queryable_keyexpr(
    queryable: *const z_loaned_queryable_t,
) -> *const z_loaned_keyexpr_t {
    match handle_ref::<z_loaned_queryable_t, QueryableState>(queryable) {
        Some(state) => &state.loaned_keyexpr as *const z_loaned_keyexpr_t,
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
                marshal.parameters.get().as_ptr(),
                marshal.parameters.get().len(),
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
/// `src/api/api.c:469`): `_anyke ? ANY : MATCHING_QUERY`.
///
/// This is the accessor for the very flag [`z_query_reply`] gates on, so a C
/// queryable can ask the same question the library asks before it rejects a
/// reply with [`Z_ERR_KEYEXPR_NOT_MATCH`]. A null / spent query reports
/// `MATCHING_QUERY`, the conservative answer (pico would dereference and
/// crash).
#[no_mangle]
pub unsafe extern "C" fn z_query_accepts_replies(
    query: *const z_loaned_query_t,
) -> z_reply_keyexpr_t {
    crate::ffi::guard_val(|| match query_marshal(query) {
        Some(marshal) if marshal.anyke => Z_REPLY_KEYEXPR_ANY,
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
/// Enforces zenoh's `reply ⊆ query` contract exactly as pico does — see
/// `reply_keyexpr_is_covered`. The reply goes to the query's responder as it is asked
/// for (see the module doc).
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
    guarded(|| {
        // Consume BOTH moved arguments FIRST so they are freed on every path
        // (pico's "z_move consumes on all paths" contract). The attachment is a
        // moved `z_bytes` like the payload, and `z_bytes_*` IS exported — so a C
        // program can build one, and failing to take it here would leak it.
        let buf = crate::pubsub::take_moved_bytes(payload);
        // The moved `encoding` is consumed on every path alongside the
        // attachment, matching pico's unconditional `z_encoding_drop(opts.encoding)`
        // (`src/api/api.c:2152`) — an early return that skipped it would leak the
        // caller's owned encoding.
        let (attachment, meta) = if options.is_null() {
            (Ok(None), ReplyMetaOwned::default())
        } else {
            let attachment = crate::pubsub::take_moved_bytes((*options).attachment);
            let meta = ReplyMetaOwned {
                encoding: crate::encoding::take_moved_encoding((*options).encoding as *mut c_void),
                timestamp: crate::pubsub::timestamp_hint_of((*options).timestamp),
                source_info: crate::pubsub::source_info_hint_of((*options).source_info()),
                express: (*options).is_express,
            };
            (attachment, meta)
        };
        // A payload or an attachment moved out of a callback's sample is copied; with no room for
        // the copy the reply is refused, every moved argument consumed all the same.
        let (buf, attachment) = match (buf, attachment) {
            (Ok(Some(buf)), Ok(attachment)) => (buf, attachment),
            (Ok(None), _) => return Z_ERR_NULL,
            (Err(no_room), _) | (_, Err(no_room)) => return no_room.code(),
        };
        send_reply(
            query,
            keyexpr,
            PendingReply::Sample {
                payload: Some(buf),
                attachment,
                meta,
            },
        )
    })
}

/// Reply to a query with a Del (pico `z_query_reply_del`). Consumes the moved
/// `options->attachment`.
///
/// Takes an arbitrary reply keyexpr, as pico's does, and enforces the same
/// `reply ⊆ query` rule as [`z_query_reply`]. An earlier cut of this round
/// accepted only a keyexpr STRING-EQUAL to the query's and rejected the rest as
/// a "named divergence" — that was wrong twice over: string equality against a
/// query key that is routinely a PATTERN rejects the ordinary wildcard case, and
/// the seam it claimed to be blocked on ([`ReplyOut::reply_keyed_del`]) was a
/// ten-line addition to the Put arm's existing keyed family, not a missing
/// concept. It was a cost-deferral wearing a divergence's clothes; the seam is
/// now built, so there is nothing to diverge about.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_del(
    query: *const z_loaned_query_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *const z_query_reply_del_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved attachment on every path (see `z_query_reply`).
        // A Del reply carries no attachment ON THE WIRE, so this is a
        // take-and-drop: the C side's contract is still honoured (its `z_bytes`
        // is freed and its source nulled) and nothing leaks.
        //
        // R311y562 — this is UPSTREAM PARITY, not a wz gap, and the earlier note
        // calling it "the same named gap as the Put arm's `is_express`" was
        // wrong about what it was looking at. `_z_push_body_encode` computes
        // `has_attachment` as `pshb->_is_put && _z_bytes_check(..)`
        // (`vendor/zenoh-pico/src/protocol/codec/message.c:263`), so pico's own
        // `z_query_reply_del` — which does pass `opts.attachment` down into
        // `_z_send_reply` (`src/api/api.c:2208-2212`) — emits a Del body with no
        // attachment ext either. Carrying it further would build a field the
        // codec discards.
        //
        // The `timestamp` and `source_info` DO ride a Del and are read.
        let meta = if options.is_null() {
            ReplyMetaOwned::default()
        } else {
            crate::pubsub::drop_moved_bytes((*options).attachment);
            ReplyMetaOwned {
                encoding: None,
                timestamp: crate::pubsub::timestamp_hint_of((*options).timestamp),
                source_info: crate::pubsub::source_info_hint_of((*options).source_info()),
                express: (*options).is_express,
            }
        };
        send_reply(
            query,
            keyexpr,
            PendingReply::Sample {
                payload: None,
                attachment: None,
                meta,
            },
        )
    })
}

/// Reply to a query with an error (pico `z_query_reply_err`). Consumes the
/// moved payload and the options' moved encoding, which goes out with the error.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_err(
    query: *const z_loaned_query_t,
    payload: *mut z_moved_bytes_t,
    options: *const z_query_reply_err_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved payload and encoding FIRST (pico consume-on-all-paths
        // contract), before any early return can skip them.
        let buf = crate::pubsub::take_moved_bytes(payload);
        let encoding = if options.is_null() {
            None
        } else {
            crate::encoding::take_moved_encoding((*options).encoding)
        };
        let buf = match buf {
            Ok(Some(buf)) => buf,
            Ok(None) => return Z_ERR_NULL,
            Err(no_room) => return no_room.code(),
        };
        send_reply(
            query,
            core::ptr::null(),
            PendingReply::Err {
                payload: buf,
                encoding,
            },
        )
    })
}

/// The one body of the three reply doors, zenoh-pico's `_z_send_reply` and `_z_send_reply_err`:
/// the query the reply answers, refused on a closed session, the key a sample names judged in
/// canon form and against the query's, and the reply handed to the query's responder. An Err
/// names no key (`keyexpr` is not read) and goes out under the query's own. Each door consumed
/// what it was moved before it calls this, so a refusal here drops the reply it is handed and
/// leaks nothing. Out of line so that no door holds a copy of the judgement.
///
/// # Safety
/// `query` is null or a query this crate handed to a callback, or a copy of one, used by its
/// callback or by the holder of the copy; `keyexpr` is null or a live loaned keyexpr.
#[inline(never)]
unsafe fn send_reply(
    query: *const z_loaned_query_t,
    keyexpr: *const z_loaned_keyexpr_t,
    reply: PendingReply,
) -> ZResult {
    let Some(marshal) = query_marshal(query) else {
        return Z_ERR_INVALID;
    };
    // pico refuses a reply on a closed session before reading anything else; the doors consumed
    // their moved arguments first all the same, so none of them leaks.
    if marshal.session_closed() {
        return Z_ERR_SESSION_CLOSED;
    }
    let query_key = marshal.keyexpr.get();
    if matches!(reply, PendingReply::Err { .. }) {
        return marshal.reply(query_key, reply);
    }
    // A reply's key not in canon form is refused as every door refuses one, before it is
    // judged against the query.
    let key = match marshal.reply_key(keyexpr) {
        Ok(key) => key,
        Err(code) => return code,
    };
    if !reply_keyexpr_is_covered(query_key, key, marshal.anyke) {
        return Z_ERR_KEYEXPR_NOT_MATCH;
    }
    marshal.reply(key.as_str(), reply)
}

/// The query's ENCODING, or NULL when it carried none (pico
/// `z_query_encoding`).
///
/// NULL is reachable and meaningful: pico's `_z_query_t` holds the encoding of
/// the query's VALUE, and a query with no value has none. `z_queryable_attachment.c`
/// reads it only after checking the payload, which is the same guard.
#[no_mangle]
pub unsafe extern "C" fn z_query_encoding(
    query: *const z_loaned_query_t,
) -> *const crate::encoding::z_loaned_encoding_t {
    if query.is_null() {
        return core::ptr::null();
    }
    let marshal = &*(query as *const QueryMarshal);
    if marshal.encoding.is_none() {
        return core::ptr::null();
    }
    &marshal.loaned_encoding as *const crate::encoding::z_loaned_encoding_t
}

/// The `(zid, eid)` identity behind a loaned queryable, for
/// [`crate::session::z_queryable_id`] (R311y559).
///
/// The projection into the ABI struct lives in ONE place (`entity_id_of`), so
/// this hands back the raw pair rather than the struct — which is also what
/// keeps `QueryableState` private to this module.
///
/// # Safety
/// `queryable` must be null or a live loaned queryable.
#[cfg(feature = "unstable-api")]
pub(crate) unsafe fn queryable_identity(
    queryable: *const z_loaned_queryable_t,
) -> Option<([u8; 16], wz_session_core::wire_id::EntityId)> {
    // Read off the session's record of the queryable, which a closed session no longer holds: the
    // null id is answered then, as zenoh-pico answers.
    crate::abi::handle_at::<z_loaned_queryable_t, QueryableState>(queryable).and_then(|state| {
        // A live loaned queryable names a live state in its place, whose lender holds the engine.
        let engine = crate::session::EngineHold::as_ref(crate::object_slot::entity_engine(state));
        let declared = (*state).declared.as_ref()?;
        let eid = wz_capi_port::SessionEngine::entity_id_of(engine, declared.row)?;
        Some((wz_capi_port::SessionEngine::zid(engine), eid))
    })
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

/// Deep-copy a query into an owned one (pico `z_query_clone`).
///
/// Routed through the SAME `clone_query_marshal` `z_query_take_from_loaned`
/// uses, so the two cannot diverge; the only difference is that this leaves the
/// source intact. Both are ESCAPES: the copy carries a deferred responder and
/// holds the `ResponseFinal` open until it is dropped, which is what makes "the
/// query is answered when the C side drops it" true for a clone too.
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
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        *dst = z_owned_query_t::null_value();
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        match clone_query_marshal(this_) {
            Ok(handle) => {
                (*dst).handle = handle;
                Z_OK
            }
            Err(code) => code,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// A `QueryView` carrying a value payload + an attachment.
    struct FakeQuery {
        keyexpr: String,
        payload: Vec<u8>,
        attachment: Vec<u8>,
    }

    impl QueryView for FakeQuery {
        fn keyexpr(&self) -> &str {
            &self.keyexpr
        }
        fn parameters(&self) -> Option<&[u8]> {
            None
        }
        fn attachment(&self) -> Option<&[u8]> {
            Some(&self.attachment)
        }
        fn payload(&self) -> Option<&[u8]> {
            Some(&self.payload)
        }
        fn rid(&self) -> wz_session_core::wire_id::RequestId {
            7
        }
        fn qos(&self) -> wz_session_core::sample::QosLevel {
            wz_session_core::sample::QosLevel::DEFAULT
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

    /// The `reply ⊆ query` gate is an INTERSECTION, so a wildcard query admits
    /// concrete replies — the ordinary case for a wildcard queryable, and the
    /// one an earlier string-equality cut of this round rejected.
    #[test]
    fn reply_coverage_is_intersection_not_string_equality() {
        fn canon(text: &str) -> CanonKey<'_> {
            crate::keyexpr::canon_key(text).expect("canon")
        }
        // The case string equality got wrong: query is a PATTERN, reply concrete.
        assert!(reply_keyexpr_is_covered("a/**", canon("a/b"), false));
        assert!(reply_keyexpr_is_covered("a/*", canon("a/b"), false));
        assert!(reply_keyexpr_is_covered("a/b", canon("a/b"), false));
        // Genuinely disjoint replies are rejected...
        assert!(!reply_keyexpr_is_covered("a/**", canon("z/b"), false));
        assert!(!reply_keyexpr_is_covered("a/b", canon("a/c"), false));
        // ...unless the querier said it accepts any key (`_anyke`), which is
        // exactly pico's `!query->_anyke && !intersects` short-circuit.
        assert!(reply_keyexpr_is_covered("a/**", canon("z/b"), true));
        assert!(reply_keyexpr_is_covered("a/b", canon("a/c"), true));
    }

    /// A query whose only content is its selector parameters.
    struct ParamsQuery {
        parameters: Vec<u8>,
    }

    impl QueryView for ParamsQuery {
        fn keyexpr(&self) -> &str {
            "a/b"
        }
        fn parameters(&self) -> Option<&[u8]> {
            Some(&self.parameters)
        }
        fn attachment(&self) -> Option<&[u8]> {
            None
        }
        fn payload(&self) -> Option<&[u8]> {
            None
        }
        fn rid(&self) -> wz_session_core::wire_id::RequestId {
            7
        }
        fn qos(&self) -> wz_session_core::sample::QosLevel {
            wz_session_core::sample::QosLevel::DEFAULT
        }
    }

    /// The core responder's gate behind `z_query_reply` is never the one that
    /// refuses: whatever `_anyke` the ABI reads, the responder built from the
    /// same parameters reads too, so no reply the ABI answered `Z_OK` for is
    /// refused when the responder stages it.
    ///
    /// Measured over every list of one to three segments drawn from the shapes
    /// on which pico's byte scan and zenoh's key split could part (a valued
    /// flag, a prefix, a suffix, an `&` list, an empty segment), with and
    /// without a trailing `;`. On those UTF-8 lists the ABI keeps pico's own
    /// answer. The list that is not UTF-8 is where pico's scan finds the flag
    /// and the core does not, and there the ABI reads no flag.
    #[test]
    fn the_abi_admits_no_reply_the_core_responder_would_refuse() {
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

        let mut flagged = 0usize;
        for list in &lists {
            let query = ParamsQuery {
                parameters: list.clone(),
            };
            // SAFETY: the marshal is dropped before `query`.
            let marshal = unsafe { QueryMarshal::new(&query) };
            let shown = String::from_utf8_lossy(list);
            assert_eq!(
                marshal.anyke,
                parameters_has_anyke(list),
                "the ABI keeps pico's reading of the UTF-8 list {shown:?}"
            );
            if marshal.anyke {
                flagged += 1;
                assert_eq!(
                    ReplyKeyExpr::from_parameter_bytes(Some(list.as_slice())),
                    ReplyKeyExpr::Any,
                    "the core responder refuses what the ABI admitted under {shown:?}"
                );
            }
        }
        assert!(
            flagged > 0 && flagged < lists.len(),
            "the corpus holds both answers: {flagged} of {}",
            lists.len()
        );

        let not_text = b"\xff;_anyke".to_vec();
        assert!(
            parameters_has_anyke(&not_text),
            "pico's scan finds the flag"
        );
        assert_eq!(
            ReplyKeyExpr::from_parameter_bytes(Some(not_text.as_slice())),
            ReplyKeyExpr::MatchingQuery,
            "the core reads the guarantee"
        );
        let query = ParamsQuery {
            parameters: not_text,
        };
        // SAFETY: the marshal is dropped before `query`.
        let marshal = unsafe { QueryMarshal::new(&query) };
        assert!(
            !marshal.anyke,
            "so the ABI reads no flag and refuses the reply itself"
        );
    }

    #[test]
    fn bind_points_the_cached_views_at_this_marshals_own_fields() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: b"value-payload".to_vec(),
            attachment: b"att".to_vec(),
        };
        // Exactly the shape `hand_query` uses: construct, move out
        // of `new`, then bind at the final address.
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view) };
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

    /// A [`ReplyOut`] that records the QoS each staged reply was given.
    #[derive(Default)]
    struct QosTap {
        seen: Vec<Option<wz_session_core::sample::QosLevel>>,
    }

    impl ReplyOut for QosTap {
        fn reply(&mut self, _payload: &[u8]) {}
        fn reply_del(&mut self) {}
        fn reply_err(&mut self, _id: Option<u32>, _schema: Option<&[u8]>, _payload: &[u8]) {}
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
        fn reply_keyed_meta(
            &mut self,
            _keyexpr: &str,
            _payload: &[u8],
            meta: ReplyMeta<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.seen.push(meta.qos);
            Ok(())
        }
        fn reply_keyed_del_meta(
            &mut self,
            _keyexpr: &str,
            meta: ReplyMeta<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.seen.push(meta.qos);
            Ok(())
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
        let put = |express| PendingReply::Sample {
            payload: Some(crate::bytes::ByteBuf::copy_of(&[1u8]).expect("room for a byte")),
            attachment: None,
            meta: ReplyMetaOwned {
                express,
                ..ReplyMetaOwned::default()
            },
        };
        let del = |express| PendingReply::Sample {
            payload: None,
            attachment: None,
            meta: ReplyMetaOwned {
                express,
                ..ReplyMetaOwned::default()
            },
        };
        let mut tap = QosTap::default();
        {
            let mut out: &mut dyn ReplyOut = &mut tap;
            flush_one(&mut out, "a/b", put(true), query_qos);
            flush_one(&mut out, "a/b", del(true), query_qos);
            flush_one(&mut out, "a/b", put(false), query_qos.with_express(true));
            flush_one(&mut out, "a/b", del(false), query_qos.with_express(true));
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
        let mut marshal = unsafe { QueryMarshal::new(&view) };
        marshal.bind();
        let mut tap = QosTap::default();
        marshal.answer_with(&mut tap, |marshal| unsafe {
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
        fn reply(&mut self, _payload: &[u8]) {}
        fn reply_del(&mut self) {}
        fn reply_err(&mut self, _id: Option<u32>, _schema: Option<&[u8]>, _payload: &[u8]) {}
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
        fn reply_keyed_meta(
            &mut self,
            keyexpr: &str,
            _payload: &[u8],
            _meta: ReplyMeta<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.keys.push(keyexpr.to_owned());
            Ok(())
        }
        fn reply_keyed_del_meta(
            &mut self,
            keyexpr: &str,
            _meta: ReplyMeta<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.keys.push(keyexpr.to_owned());
            Ok(())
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
            let mut marshal = unsafe { QueryMarshal::new(&view) };
            marshal.bind();
            assert_eq!(marshal.own_verdict.get(), KeyVerdict::Unread);
            let mut tap = KeyTap::default();
            marshal.answer_with(&mut tap, |marshal| unsafe {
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
        fn reply(&mut self, _payload: &[u8]) {}
        fn reply_del(&mut self) {}
        fn reply_err(&mut self, _id: Option<u32>, _schema: Option<&[u8]>, _payload: &[u8]) {
            self.seen.push(("err", String::new()));
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
        fn reply_keyed_meta(
            &mut self,
            keyexpr: &str,
            _payload: &[u8],
            _meta: ReplyMeta<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.seen.push(("put", keyexpr.to_owned()));
            Ok(())
        }
        fn reply_keyed_del_meta(
            &mut self,
            keyexpr: &str,
            _meta: ReplyMeta<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.seen.push(("del", keyexpr.to_owned()));
            Ok(())
        }
    }

    /// The three reply doors answer through one body: a Put and a Del under a key the query
    /// covers are staged as their kinds, a Del under a key it does not cover is refused
    /// `Z_ERR_KEYEXPR_NOT_MATCH` and a null key `Z_ERR_NULL`, an Err names no key and is staged,
    /// and a null query is `Z_ERR_INVALID` with its moved payload consumed. Turned red by a body
    /// that judges an Err's key (the Err with a null key refused), one that skips the judgement of
    /// a Del (`other/k` staged), or a Del staged as a Put (the payload's absence not read).
    #[test]
    fn each_reply_door_answers_through_one_body() {
        let view = FakeQuery {
            keyexpr: "demo/q".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view) };
        marshal.bind();
        let mut tap = FormTap::default();
        marshal.answer_with(&mut tap, |marshal| unsafe {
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
                Z_ERR_INVALID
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

    /// A query whose value carries an encoding with a schema.
    struct EncodedQuery {
        encoding: wz_session_core::sample::EncodingHint,
    }

    impl QueryView for EncodedQuery {
        fn keyexpr(&self) -> &str {
            "demo/encoded"
        }
        fn parameters(&self) -> Option<&[u8]> {
            None
        }
        fn attachment(&self) -> Option<&[u8]> {
            None
        }
        fn payload(&self) -> Option<&[u8]> {
            Some(b"x")
        }
        fn encoding(&self) -> Option<&wz_session_core::sample::EncodingHint> {
            Some(&self.encoding)
        }
        fn rid(&self) -> wz_session_core::wire_id::RequestId {
            7
        }
        fn qos(&self) -> wz_session_core::sample::QosLevel {
            wz_session_core::sample::QosLevel::DEFAULT
        }
    }

    /// A session that is gone, as a copy made by a test holds it: a reply on the copy is refused as
    /// on a closed session, and its drop releases nothing.
    #[cfg(feature = "engine-tokio")]
    fn no_session() -> EngineHandle {
        alloc::sync::Weak::<wz_capi_core::faces::SharedSession>::new()
    }

    /// As the tokio engine's: the cooperative engine's session is a type of its own.
    #[cfg(not(feature = "engine-tokio"))]
    fn no_session() -> EngineHandle {
        EngineHandle::vacant()
    }

    /// A keep of a query held by a session that is gone.
    fn held_by_no_session() -> Deferred {
        Deferred {
            engine: no_session(),
            id: wz_capi_port::HeldQueryId {
                generation: 0,
                rid: 7,
            },
        }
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
        let marshal = unsafe { QueryMarshal::new(&view) };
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
    /// marshal it was copied from is gone; a query that carried none hands out none.
    #[test]
    fn a_querys_encoding_is_held_in_its_marshal() {
        let view = EncodedQuery {
            encoding: wz_session_core::sample::EncodingHint {
                packed_id: 7,
                schema: Some(b"utf8".to_vec()),
            },
        };
        // SAFETY: the marshal is dropped before `view`.
        let mut marshal = unsafe { QueryMarshal::new(&view) };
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
        let mut none = unsafe { QueryMarshal::new(&plain) };
        none.bind();
        let none_query = &none as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: a query this crate marshalled and bound.
        let carried = unsafe { z_query_encoding(none_query) };
        assert!(carried.is_null(), "no encoding carried, none handed out");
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
        let mut marshal = unsafe { QueryMarshal::new(&view) };
        marshal.bind();
        let mut tap = QosTap::default();
        marshal.answer_with(&mut tap, |_| {});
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

    /// A face's holder whose keep answers `answer`, counting the keeps it is asked for.
    struct Keeping {
        answer: Result<Option<wz_capi_port::HeldQueryId>, wz_capi_port::Refusal>,
        asked: AtomicUsize,
    }

    impl Keeping {
        fn answering(
            answer: Result<Option<wz_capi_port::HeldQueryId>, wz_capi_port::Refusal>,
        ) -> Self {
            Self {
                answer,
                asked: AtomicUsize::new(0),
            }
        }
    }

    impl QueryHolder for Keeping {
        fn keep_query(
            &self,
            _view: &dyn QueryView,
        ) -> Result<Option<wz_capi_port::HeldQueryId>, wz_capi_port::Refusal> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.answer
        }
        fn session_closed(&self) -> bool {
            false
        }
    }

    /// A keep the holder answers, by its id.
    const KEPT: Result<Option<wz_capi_port::HeldQueryId>, wz_capi_port::Refusal> =
        Ok(Some(wz_capi_port::HeldQueryId {
            generation: 1,
            rid: 7,
        }));

    /// Clone the query `view` describes inside its callback, kept through `holder` on `session`
    /// (none lent when `None`): what `z_query_clone` answered, and the copy.
    fn clone_in_callback(
        view: &FakeQuery,
        holder: &dyn QueryHolder,
        session: Option<&EngineHandle>,
    ) -> (ZResult, z_owned_query_t) {
        // SAFETY: the marshal is dropped before `view`, `holder` and `session`.
        let mut marshal = unsafe { QueryMarshal::new(view).with_holder(holder) };
        if let Some(session) = session {
            // SAFETY: as above.
            marshal = unsafe { marshal.with_session(session) };
        }
        marshal.bind();
        let mut owned = z_owned_query_t::null_value();
        let mut code = Z_OK;
        let mut tap = QosTap::default();
        marshal.answer_with(&mut tap, |marshal| {
            let query = marshal as *const QueryMarshal as *const z_loaned_query_t;
            // SAFETY: the callback's own loaned query, and a live destination.
            code = unsafe { z_query_clone(&mut owned, query) };
        });
        assert!(tap.seen.is_empty(), "a clone answers nothing");
        (code, owned)
    }

    /// A query cloned inside its callback keeps its own key, holds its session weakly and asks it,
    /// not the face's holder (lent for the callback alone, and saying the session is open), whether
    /// the session is closed: a session gone refuses the copy's reply as a closed one. The CONTROL
    /// is the clone, kept once. Turned red by a copy that reads the face's holder, or that lends
    /// its key from the dispatch.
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
    /// holder does not answer as a failure; a dispatch that lent no session takes no keep at all.
    /// The CONTROL is the keep the holder grants. Turned red by a refusal mapped to another code,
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

    /// The callback a queryable's row keeps hands each query to the C callback kept in the
    /// queryable's place, with the program's context, through a shared borrow, and letting it go
    /// takes the closure out and runs the C drop once. Turned red by a sink that calls nothing, or
    /// one whose drop is not the closure's.
    #[test]
    fn a_queryable_rows_callback_calls_the_c_closure_and_drops_it_once() {
        let context = 0x5a_usize as *mut c_void;
        let closure = CQueryClosure::uncounted(context, Some(row_call), Some(row_drop));
        let mut place = crate::object_slot::Answering::keeping(
            0_u8,
            QueryableKept {
                closure,
                _session: None,
                engine: no_session(),
            },
        );
        // SAFETY: `place` holds an `Answering<u8, QueryableKept>` that outlives the sink, whose
        // closure only the sink takes out.
        let sink = unsafe { queryable_sink_at(core::ptr::from_mut(&mut place).cast::<u8>()) };
        let view = FakeQuery {
            keyexpr: "demo/row".to_owned(),
            payload: Vec::new(),
            attachment: Vec::new(),
        };
        let holder = Keeping::answering(Ok(None));
        let mut tap = QosTap::default();
        sink.call(&view, &mut tap, &holder);
        sink.call(&view, &mut tap, &holder);
        assert_eq!(ROW_CALLS.load(Ordering::SeqCst), 2);
        assert_eq!(ROW_CONTEXT.load(Ordering::SeqCst), 0x5a);
        assert_eq!(ROW_DROPS.load(Ordering::SeqCst), 0);
        drop(sink);
        assert_eq!(ROW_DROPS.load(Ordering::SeqCst), 1);
    }

    /// A queryable whose owner lets go of it while its row still holds the closure (an undeclare
    /// from inside its own callback) leaves its place to the row: the place goes back when the row
    /// lets the closure go, after its C drop ran. Turned red by a place given back under the
    /// closure, or never.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_queryables_place_goes_back_when_its_row_lets_go_of_the_closure() {
        use crate::object_slot::{count_in_entity, kept_at, retire_entity, Answering, Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many queryable places `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::Queryable)).collect();
            claimed.len()
        };
        let places = free(&engine);
        assert!(places > 0, "the session's limit admits queryables");

        let state = Slot::<QueryablePlace>::take_entity(&engine, Kind::Queryable)
            .expect("a queryable's place")
            .fill(Answering::keeping(
                QueryableState {
                    declared: None,
                    loaned_keyexpr: z_loaned_keyexpr_t::borrowed(core::ptr::null(), 0),
                },
                QueryableKept {
                    closure: CQueryClosure::uncounted(
                        core::ptr::null_mut(),
                        None,
                        Some(counted_drop),
                    ),
                    _session: None,
                    engine: crate::session::EngineHold::downgrade(&engine),
                },
            ))
            .cast::<QueryableState>();
        // SAFETY: `state` was filled just above; its closure is counted in it before the sink
        // takes it, and its owner lets go of it once.
        let sink = unsafe {
            let kept = kept_at::<QueryableState, QueryableKept>(state);
            count_in_entity::<QueryableState, QueryableKept, _>(state, &mut (*kept).closure);
            let sink = queryable_sink_at(state);
            retire_entity::<QueryableState, QueryableKept>(state);
            sink
        };
        assert_eq!(
            free(&engine),
            places - 1,
            "the row's closure holds the place"
        );
        assert_eq!(DROPS.load(Ordering::SeqCst), 0);
        drop(sink);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1, "the C drop ran once");
        assert_eq!(
            free(&engine),
            places,
            "the closure's drop gave the place back"
        );

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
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
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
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
        let state = queryable.handle.cast::<QueryableState>();
        // SAFETY: the queryable is live until it is let go of below.
        let own = unsafe {
            (*state)
                .declared
                .as_ref()
                .map(|declared| declared.record.own())
        }
        .expect("declared")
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
            assert_ne!((*lent)._handle, 0, "the loan names the declaration's row");
            assert_eq!((*lent)._handle, own.row_address());
            let wire = crate::keyexpr::wire_key_of(lent, shared);
            assert_eq!(
                wire.mapping_id, own.mapping,
                "named on the wire by the declaration"
            );

            let count = &*((*lent)._handle as *const KeyexprCount);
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
                (*lent)._handle,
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

    /// A queryable's door reads the session and judges the key before it takes the queryable's
    /// place, as every declaration door does: with every queryable place of the session held, no
    /// key answers the key's code and a canon key the want of a place; with the places given back
    /// the canon key declares. Turned red by `declare_queryable_with` taking the place before the
    /// key is judged, which answers `Z_ERR_SYSTEM_OUT_OF_MEMORY` for no key.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_queryable_judges_its_key_before_it_takes_a_place() {
        use crate::object_slot::{Kind, Slot};
        use crate::result::{Z_ERR_INVALID, Z_ERR_SYSTEM_OUT_OF_MEMORY};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let engine = engine_held(handle).clone();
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
        let held: Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::Queryable)).collect();
        assert!(
            !held.is_empty(),
            "CONTROL: the session has queryable places"
        );
        assert_eq!(declare(core::ptr::null()), Z_ERR_INVALID);
        assert_eq!(
            declare(core::ptr::from_ref(&canon)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        drop(held);
        assert_eq!(declare(core::ptr::from_ref(&canon)), Z_OK);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A queryable's door consumes its closure once on every path, as pico's does: a key the door
    /// refuses and a session with no queryable place left each run its C drop once, and so does
    /// the undeclaration of one declared. The CONTROL is the count before the first call. Turned
    /// red by a refusal of `declare_queryable_with` that leaves the closure with the caller or
    /// drops it twice.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_queryables_door_consumes_its_closure_once_on_every_path() {
        use crate::object_slot::{Kind, Slot};
        use crate::result::{Z_ERR_INVALID, Z_ERR_SYSTEM_OUT_OF_MEMORY};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn count_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::Relaxed);
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let engine = engine_held(handle).clone();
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
        assert_eq!(declare(core::ptr::null(), &mut queryable), Z_ERR_INVALID);
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            1,
            "a refused key drops the closure"
        );
        let held: Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::Queryable)).collect();
        assert_eq!(
            declare(core::ptr::from_ref(&canon), &mut queryable),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            2,
            "no place drops the closure"
        );
        drop(held);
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
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}

/// The key and the parameters a kept copy owns lie in the pools of payload blocks of the process
/// pools, in a library that has them.
#[cfg(all(test, wz_process_pools))]
mod pooled_text_tests {
    use super::*;

    /// A text copied for a kept query reads what it copied from a place of its own, and one longer
    /// than the largest payload block holds is refused, as zenoh-pico refuses a copy it cannot
    /// allocate.
    /// The CONTROL is the short text, copied. Turned red by a copy that lends the source's bytes,
    /// or that falls back to the heap.
    #[test]
    fn a_kept_text_is_a_copy_in_the_pools_and_one_past_them_is_refused() {
        let source = String::from("demo/kept/text");
        let text = QueryText::pooled_text(&source).expect("CONTROL: room for a short text");
        assert_eq!(text.get(), "demo/kept/text");
        assert_ne!(text.get().as_ptr(), source.as_ptr(), "a copy of its own");
        let bytes = QueryText::pooled_bytes(b"a=1;b=two").expect("room for the parameters");
        assert_eq!(bytes.get(), b"a=1;b=two");
        let empty = QueryText::pooled_bytes(b"").expect("no parameters take no block");
        assert!(empty.get().is_empty());

        let long = "k".repeat(crate::process_pool::LARGEST_BLOCK + 1);
        assert!(
            QueryText::pooled_text(&long).is_err(),
            "a text past the largest payload block is refused"
        );
    }
}

/// A query a program keeps past its callback on the cooperative engine, asked by a second session
/// over the loopback: the copy owns its key and parameters, holds its session weakly, and takes
/// no memory of the heap.
#[cfg(all(
    test,
    feature = "os-host",
    feature = "peer",
    feature = "query",
    feature = "multi-thread"
))]
mod kept_query_tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::ffi::CString;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use crate::session::{engine_held, listening_on_loopback, session_handle};
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_reply, z_closure_reply_move,
        z_config_default, z_config_loan_mut, z_config_move, z_get, z_get_options_default,
        z_get_options_t, z_loaned_reply_t, z_open, z_owned_bytes_t, z_owned_closure_reply_t,
        z_owned_config_t, z_owned_session_t, z_reply_is_ok, z_session_drop, z_session_loan,
        z_session_loan_mut, z_session_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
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
        let mut copy = z_owned_query_t::null_value();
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

    /// Wait until `done`, at most ten seconds; whether it came.
    fn within_ten_seconds(done: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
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
    /// replying and letting the copy go allocate nothing. The CONTROL is the reply that reaches
    /// the asking session while the listener is open. Turned red by a copy that holds its session
    /// strongly (a second holder stays), a close that leaves the session reached, or a copy that
    /// reads its texts where the session kept them.
    #[test]
    fn a_kept_query_owns_its_texts_and_holds_none_of_its_session() {
        let seen = Seen::default();
        let context = core::ptr::from_ref(&seen).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live owned value of this frame, and `seen` outlives both
        // sessions, whose callbacks read it.
        unsafe {
            let mut listener = listening_on_loopback();
            let engine = engine_held(
                session_handle(z_session_loan(&listener)).expect("an open session has its handle"),
            )
            .clone();
            let session = crate::session::EngineHold::downgrade(&engine);
            let locator = engine
                .listening()
                .into_iter()
                .next()
                .expect("the listener is bound");
            let locator = CString::new(locator).expect("a locator");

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
                    z_session_loan(&listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    &options,
                ),
                Z_OK
            );

            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    Z_CONFIG_CONNECT_KEY,
                    locator.as_ptr()
                ),
                Z_OK
            );
            let mut dialler: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                z_open(&mut dialler, z_config_move(&mut config), core::ptr::null()),
                Z_OK
            );

            // The dialler asks until a query reaches the queryable: the first may leave before
            // the queryable's declaration reached it.
            let deadline = Instant::now() + Duration::from_secs(10);
            while seen.kept.lock().expect("an unpoisoned lock").is_none() {
                assert!(Instant::now() < deadline, "no query reached the queryable");
                let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(&mut reply, Some(heard), None, context),
                    Z_OK
                );
                let mut get: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut get);
                get.timeout_ms = 10_000;
                let _ = z_get(
                    z_session_loan(&dialler),
                    z_view_keyexpr_loan(&key),
                    PARAMETERS.as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                );
                std::thread::sleep(Duration::from_millis(50));
            }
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
                within_ten_seconds(|| seen.replies.load(Ordering::SeqCst) >= 1),
                "CONTROL: the reply reaches the asking session"
            );

            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            assert_eq!(
                z_close(z_session_loan_mut(&mut listener), core::ptr::null()),
                Z_OK
            );
            assert!(
                session.upgrade().is_none(),
                "closed, the session is reached by nothing"
            );
            z_session_drop(z_session_move(&mut listener));
            assert!(
                within_ten_seconds(|| crate::session::EngineHold::holders(&engine) == 1),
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
            let dropping = allocations(|| z_query_drop(z_query_move(&mut copy)));
            assert_eq!(
                (cloning, replying, refusing, dropping),
                (0, 0, 0, 0),
                "a kept query takes no memory of the heap"
            );

            assert_eq!(
                z_close(z_session_loan_mut(&mut dialler), core::ptr::null()),
                Z_OK
            );
            z_session_drop(z_session_move(&mut dialler));
        }
    }
}
