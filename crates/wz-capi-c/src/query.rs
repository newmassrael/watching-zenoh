// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The QUERYABLE plane: the query closure the C side builds, the declaration it
//! hands that closure to, and the borrowed query a handler answers through.
//!
//! ## One C queryable is N wz queryables
//!
//! Same registry story as [`crate::sub`]: a zenoh-c session is "one session,
//! many peers" while a wz unicast `Session` is one peer, so the declaration
//! lands in the session engine's table and is replayed onto each face
//! as it comes up. Declare-before-peer therefore works here too.
//!
//! ## A query may ESCAPE its dispatch, and that is what makes this plane hard
//!
//! `z_queryable_with_channels.c` declares its queryable with a FIFO channel and
//! answers from `main`, arbitrarily later than the dispatch that delivered the
//! query. Two things must survive that escape:
//!
//! - the ability to EMIT a reply, which needs the face's session;
//! - the `ResponseFinal`, which must NOT go out until the last holder drops —
//!   a querier that sees the final considers the query answered and stops
//!   listening, so an early one silently truncates the replies.
//!
//! The engine's keep of the query carries both (R2953): it is taken by the row the engine handed
//! the callback ([`wz_capi_port::SessionApi::keep_query`]), answered on the query's own route — the wire for
//! a query a peer asked, this session's own pending GET for one it asked of itself — by the row
//! of the keep ([`wz_capi_port::SessionApi::reply_query`]), and released by
//! [`wz_capi_port::SessionApi::release_query`], whose last release sends the Final. The keep is taken inside the escape, i.e. inside the callback,
//! which runs in the handler job the dispatch's terminator job runs after; that is what makes it
//! visible to the job it must suppress. Each escape is its own keep: a callback that pushes the
//! same query into two channels keeps it open until both copies are dropped.
//!
//! The queryable is declared through the port as every preset declares one
//! ([`wz_capi_port::SessionApi::declare_entity_on_link_set`]): the registry's engine or a node's, the C
//! closure held in the row as the port's [`QueryableSink`].

use std::cell::UnsafeCell;
use std::ffi::{c_int, c_void};

use wz_session_core::bounded::{heap_box, heap_text_copy, push_heap_row};
use wz_session_core::query_sink::{QueryRef, ReplyMeta, ReplyOut};

use crate::abi::{
    z_closure_drop_callback_t, z_closure_query_callback_t, z_loaned_bytes_t, z_loaned_keyexpr_t,
    z_loaned_query_t, z_loaned_queryable_t, z_loaned_session_t, z_moved_bytes_t,
    z_moved_closure_query_t, z_moved_query_t, z_moved_queryable_t, z_owned_closure_query_t,
    z_owned_query_t, z_owned_queryable_t, z_view_string_t, Handle,
};
use crate::bytes::{BytesState, LentBytes, Outbound, Payload};
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::keyexpr::{keyexpr_str, KeyexprState};
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::publisher::{ZC_LOCALITY_ANY, Z_CONGESTION_CONTROL_BLOCK, Z_PRIORITY_DATA};
use crate::reply_keyexpr::{parameters_has_anyke, reply_keyexpr_is_covered};
use crate::result::{ZResult, Z_ENULL, Z_EUNAVAILABLE, Z_OK};
use crate::session::{session_handle, SessionHandle};
use crate::string::view_string_over;

// The engine is its own type and answers the port's calls by the trait.
#[cfg(feature = "os-host")]
use wz_capi_port::SessionApi;
use wz_capi_port::{
    answer_as, EngineHolder, EntityRow, ListenerAsk, QblId, QueryRow, QueryableSink, Refusal,
};

use crate::session::EngineHold;

/// What reaches a queryable's session without keeping it open: a query kept past its callback,
/// and a queryable's row, answer through it while the session stands. It is cloned through
/// `Clone`, the one bound the port gives it: a plain copy in a build whose engine type is `Copy`
/// (the cooperative engine with no link that holds a resource), a weak reference in another.
type EngineReach = <EngineHold as EngineHolder>::Handle;
use wz_session_core::link_restriction::LinkRestriction;

/// The Rust-side wrapper a queryable's per-face callbacks share.
pub(crate) type CQueryClosure = FfiClosure<z_closure_query_callback_t>;

/// A second reach of the engine `reach` reaches. Written over every holder `H`, so what clones
/// it is the port's `Clone` bound and not the build's type: a copy where the reach is `Copy`,
/// a weak reference's count where it is not.
fn reach_again<H: EngineHolder>(reach: &H::Handle) -> H::Handle {
    reach.clone()
}

/// What a queryable copies a large reply into its session's provider by, kept from the
/// declaration because a reply is made without the session handle. On a build without the
/// session's provider there is nothing to copy into, so the type is uninhabited and every
/// queryable holds `None`.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
type ReplyPromotion = crate::shm::Promotion;
/// See the shared-memory spelling: there is no provider on this arm. Not `Copy`, so that the
/// clones the shared-memory arm needs are not needless here.
#[cfg(not(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
)))]
#[derive(Clone)]
enum ReplyPromotion {}

/// What the queryables `session` declares copy a large reply by: `None` for a session opened
/// without a provider.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
fn reply_promotion(session: &SessionHandle) -> Option<ReplyPromotion> {
    crate::shm::Promotion::of(session)
}
/// See the shared-memory spelling: a build without a provider copies no reply.
#[cfg(not(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
)))]
fn reply_promotion(_session: &SessionHandle) -> Option<ReplyPromotion> {
    None
}

/// The buffer of shared memory an answer whose payload is `payload` gives: the chunk the payload is,
/// moved into the answer as zenoh-c moves it, or the copy `promotion` makes of a large payload of
/// plain bytes, as upstream's transport makes one for a reply
/// (`io/zenoh-transport/src/common/shm/interop.rs` @ `let p = if policy.reply {`). Beside it the
/// payload the answer's parts name: the bytes of an answer that gives no buffer, and nothing beside
/// one, which is the payload in their place (`ReplyOut::send_buffer`).
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
fn reply_buffer(
    payload: Outbound,
    promotion: Option<&ReplyPromotion>,
) -> (Option<wz_session_core::extshm::ShmSendHandle>, Payload) {
    let (buffer, bytes) = match payload {
        Outbound::Chunk(chunk) => (
            Some(wz_shm_host::shm_buffer::IssuedBuffer::into_send_handle(
                chunk,
            )),
            None,
        ),
        Outbound::Bytes(bytes) => {
            let copy = promotion.and_then(|promotion| {
                promotion.promote_bytes(
                    wz_open_plan::session_defaults::PromotedMessage::Reply,
                    &bytes,
                )
            });
            (copy, Some(bytes))
        }
    };
    let named = bytes.filter(|_| buffer.is_none());
    (buffer, named.unwrap_or_else(|| Payload::Owned(Vec::new())))
}

// A queryable's `call` runs on the drive task for a peer's query and, for this session's own
// (`z_declare_queryable` honours `allowed_origin`, so an in-process `z_get` reaches it), on the
// calling thread inside the `z_get`, as zenoh-c runs it. The closure's contract covers both
// (`crate::ffi::CClosure`); the row's one callback holds the closure, which every face calls
// through a shared borrow.

/// One reply the C callback asked for, held until it can be flushed.
enum PendingReply {
    /// `z_query_reply` — a Put-form reply under an explicit keyexpr.
    Put {
        keyexpr: String,
        /// The reply's payload: bytes, or a chunk of shared memory a peer that negotiated it is
        /// sent the descriptor of. Kept as taken, so a chunk goes out as what it is and the
        /// program's hold of it with it.
        payload: Outbound,
        /// R311y547 — the reply's value encoding, from
        /// `z_query_reply_options_t::encoding`. The `ReplyOut` seam has
        /// carried this slot since the storage per-version reply landed
        /// (`AnswerParts::keyed_encoded` / `keyed_attached` both take it); this
        /// crate was passing `None` into it, which is why a queryable that set
        /// an encoding was answering with `zenoh/bytes` on the wire.
        encoding: Option<wz_session_core::sample::EncodingHint>,
        attachment: Option<Payload>,
        /// R311y563 — the reply's timestamp (the inner body T-flag).
        timestamp: Option<wz_session_core::sample::TimestampHint>,
        /// R311y563 — the reply's `(zid, eid, sn)` (the body ext 0x01). Owned,
        /// because a reply is flushed after the callback returns and the
        /// caller's `z_moved_source_info_t` is consumed at CALL time.
        source_info: Option<wz_session_core::sample::SourceInfo>,
        /// R2947 — `z_query_reply_options_t::is_express`, `None` when the
        /// caller passed no options (the reply then inherits the query's QoS
        /// whole, R2594). See [`flush_one`] for how it is applied.
        express: Option<bool>,
    },
    /// `z_query_reply_del` — a Del-form reply, R311y565.
    ///
    /// No `encoding` field, and that is WIRE-FAITHFUL rather than an omission:
    /// the codec reads an encoding only in the Put branch
    /// (`vendor/zenoh-pico/src/protocol/codec/message.c:269-276`), so a Del that
    /// carried one would put a field no decoder reads on the wire. Upstream's
    /// `z_query_reply_del_options_t` agrees — it declares no encoding either.
    Del {
        keyexpr: String,
        attachment: Option<Payload>,
        timestamp: Option<wz_session_core::sample::TimestampHint>,
        source_info: Option<wz_session_core::sample::SourceInfo>,
        /// R2947 — `z_query_reply_del_options_t::is_express`, as on the Put arm.
        express: Option<bool>,
    },
    /// `z_query_reply_err` — an ERROR-form reply, R311y568.
    ///
    /// No keyexpr, and that is upstream's own signature rather than an omission:
    /// `z_query_reply_err` takes no `key_expr` argument, because a zenoh reply
    /// ERROR is a property of the QUERY (`ResponseBody::Err`) and not of a key.
    /// The keyexpr-coverage gate the Put and Del arms run therefore has nothing
    /// to check here.
    ///
    /// The encoding IS carried, unlike on the Del arm: the Err body is a
    /// `zenoh_protocol::zenoh::Err` whose value has its own encoding field, and
    /// `z_query_reply_err_options_t` declares exactly that one field.
    Err {
        /// As a Put's payload: a chunk is the chunk to a get of this session, and its bytes on a
        /// link.
        payload: Outbound,
        encoding: Option<wz_session_core::sample::EncodingHint>,
    },
}

/// What an engine hands a queryable's callback beside the query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QueryCall {
    /// The row the query is answered and kept by.
    row: QueryRow,
    /// The id the queryable was declared under, which its replies name.
    queryable: QblId,
}

/// A query kept past its callback: the engine's keep of it ([`wz_capi_port::SessionApi::keep_query`]), on
/// the session it came in on, held weakly so a copy kept past its session keeps none of the
/// session's memory. Released once, at its drop, which is what lets the query's `ResponseFinal`
/// go out once every keep is let go of.
struct KeptQuery {
    engine: EngineReach,
    row: QueryRow,
    /// The queryable the query was handed to, which its replies name.
    queryable: QblId,
}

impl KeptQuery {
    /// Answer the query, whose key is `key`, now, on its own route, by the row of the keep, each
    /// reply naming the queryable ([`answer_as`]); a session gone answers nothing.
    fn reply(&self, key: &str, answer: &mut dyn FnMut(&mut dyn ReplyOut)) {
        if let Some(engine) = self.engine.upgrade() {
            // The keep holds its row until the drop, so the engine finds the query.
            let _ = answer_as(&*engine, self.row, key, self.queryable, answer);
        }
    }
}

impl Drop for KeptQuery {
    fn drop(&mut self) {
        // A session gone took its keep of the query with its memory.
        if let Some(engine) = self.engine.upgrade() {
            engine.release_query(self.row);
        }
    }
}

/// Emit one reply of an ESCAPED query NOW, on the query's own route.
///
/// R2953 (open-debt item 836) — the route, the acceptance policy and the `ResponseFinal` hold
/// are the engine's keep of the query; this ABI only formats the reply, through the same
/// [`flush_one`] the in-dispatch flush uses, so the deferred and immediate legs cannot drift.
/// `query_qos` is the QoS of the query the marshal was built from, which its replies inherit.
fn emit_kept(
    kept: &KeptQuery,
    key: &str,
    query_qos: wz_session_core::sample::QosLevel,
    reply: PendingReply,
    promotion: Option<&ReplyPromotion>,
) {
    let mut reply = Some(reply);
    kept.reply(key, &mut |out| {
        if let Some(reply) = reply.take() {
            let mut out = out;
            flush_one(&mut out, reply, query_qos, promotion);
        }
    });
}

/// R311y563 — TAKE `z_query_reply_options_t::source_info`, on the arm that has
/// one. A helper for the same reason the querier's is: the call sits inside a
/// TUPLE expression, where an attribute cannot go.
///
/// # Safety
/// `options` must be null or a valid reply-options struct.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
unsafe fn reply_source_info(
    options: *mut z_query_reply_options_t,
) -> Option<wz_session_core::sample::SourceInfo> {
    // SAFETY: the caller's contract.
    unsafe { crate::source_info::borrowed_source_info((*options).source_info) }
}

/// The no-unstable arm: upstream does not declare the field there.
///
/// # Safety
/// `options` is unused; the signature matches the sibling above.
#[cfg(feature = "zenoh-c-no-unstable-api")]
unsafe fn reply_source_info(
    _options: *mut z_query_reply_options_t,
) -> Option<wz_session_core::sample::SourceInfo> {
    None
}

/// Route ONE accumulated reply into a [`ReplyOut`]. Shared by the in-dispatch
/// flush and the deferred emit so the two cannot answer differently.
///
/// R2947 — `query_qos` is the QoS the reply otherwise inherits (R2594). A reply
/// whose options named `is_express` overrides ONLY that bit over it, which is
/// upstream's `reply.express(options.is_express)`
/// (`zenoh-c/src/queryable.rs` @ `reply = reply.express(options.is_express);`);
/// upstream applies neither the options' congestion control nor their
/// priority to a reply, so neither is applied here.
///
/// `promotion` is what the queryable copies a large Put reply into its session's provider by
/// (`reply_buffer`); it is decided here, as the reply is sent, as upstream's transport decides
/// it as the reply leaves.
fn flush_one(
    out: &mut &mut dyn ReplyOut,
    reply: PendingReply,
    query_qos: wz_session_core::sample::QosLevel,
    promotion: Option<&ReplyPromotion>,
) {
    // A build without the session's provider holds no promotion.
    #[cfg(not(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    )))]
    let _ = promotion;
    let express_over = |express: Option<bool>| express.map(|e| query_qos.with_express(e));
    match reply {
        // R311y563 — ONE seam carries all four arms now
        // ([`wz_session_core::query_sink::ReplyMeta`], added the same round for
        // the pico ABI's identical problem). The previous shape had to CHOOSE
        // between `AnswerParts::keyed_attached` (attachment, no timestamp) and
        // `AnswerParts::keyed_encoded` (neither), because no arm carried an attachment
        // alongside a timestamp and source_info — which is exactly the
        // combination `z_query_reply_options_t` lets a caller set.
        PendingReply::Put {
            keyexpr,
            payload,
            encoding,
            attachment,
            timestamp,
            source_info,
            express,
        } => {
            let meta = ReplyMeta::new()
                .with_encoding(
                    encoding
                        .as_ref()
                        .map(wz_session_core::sample::EncodingHint::view),
                )
                .with_timestamp(timestamp.as_ref())
                .with_source_info(source_info.as_ref())
                .with_attachment(attachment.as_deref())
                .with_qos(express_over(express));
            // A chunk of shared memory goes out AS the chunk: the session core stages the buffer,
            // sends its descriptor to a face that negotiated shared memory and its bytes to one
            // that did not, and hands a requester of this very session the chunk, which it then
            // holds alone. A large payload of bytes the session copies goes out as the copy, whose
            // bytes a requester of this session is handed.
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            let (buffer, payload) = reply_buffer(payload, promotion);
            #[cfg(not(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            )))]
            let Outbound::Bytes(payload) = payload;
            let parts =
                wz_session_core::query_sink::AnswerParts::keyed_meta(&keyexpr, &payload, meta)
                    .of_program();
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            if let Some(buffer) = buffer {
                return admitted_at_the_abi(out.send_buffer((&parts).into(), buffer));
            }
            admitted_at_the_abi(out.send(parts))
        }
        // The SAME `ReplyMeta` seam, minus the payload and the encoding — so a
        // Del reply and a Put reply cannot drift on how a timestamp or a
        // source_info reaches the wire.
        PendingReply::Del {
            keyexpr,
            attachment,
            timestamp,
            source_info,
            express,
        } => admitted_at_the_abi(
            out.send(
                wz_session_core::query_sink::AnswerParts::keyed_del_meta(
                    &keyexpr,
                    ReplyMeta::new()
                        .with_timestamp(timestamp.as_ref())
                        .with_source_info(source_info.as_ref())
                        .with_attachment(attachment.as_deref())
                        .with_qos(express_over(express)),
                )
                .of_program(),
            ),
        ),
        // R311y568 — the ERROR arm. A separate seam method rather than a
        // `ReplyMeta` variant because the wire body differs in KIND, not in
        // metadata: `send_err` emits `ResponseBody::Err`, which carries neither
        // a keyexpr nor a timestamp nor an attachment. The `(id, schema)` split
        // is what [`ErrParts::new`] takes, so the hint is projected here
        // rather than at the call site.
        PendingReply::Err { payload, encoding } => {
            let (id, schema) = match encoding.as_ref() {
                // UNPACKED. `EncodingHint::packed_id` is the wire word
                // `(id << 1) | has_schema` (`hint_from_parts`), while
                // `ErrParts::new` documents its `encoding_id` as the
                // content-type PREFIX and re-packs it itself
                // (`response_build.rs::encoding`). Passing the packed word would
                // double-shift and put a different content type on the wire.
                Some(hint) => (Some(hint.packed_id >> 1), hint.schema.as_deref()),
                None => (None, None),
            };
            // No promotion: a link carries an error as its bytes, so a copy would serve nobody.
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            let (buffer, payload) = reply_buffer(payload, None);
            #[cfg(not(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            )))]
            let Outbound::Bytes(payload) = payload;
            let parts = wz_session_core::query_sink::ErrParts::new(id, schema, &payload);
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            if let Some(buffer) = buffer {
                let _ = out.send_buffer((&parts).into(), buffer);
                return;
            }
            let _ = out.send_err(parts);
        }
    }
}

/// The core responder's verdict on the KEY of a reply this ABI already ADMITTED.
///
/// `z_query_reply` / `z_query_reply_del` apply [`reply_keyexpr_is_covered`]
/// before a reply is ever queued, and return the refusal to the C program
/// there — that is the caller-facing report, as zenoh-c gives it. The core
/// responder applies the same rule again at flush, from the same `_anyke`
/// reading ([`parameters_has_anyke`] delegates to it), so a refusal here means
/// the two gates disagree. That is a wz defect with no C caller left to tell,
/// so a debug build stops on it rather than dropping the reply unseen.
///
/// Every other refusal is of a reply its link did not carry, which the C program is not told
/// either way: zenoh's reply answers `Ok` whatever its send came to (`zenoh/src/api/queryable.rs` @
/// `self.inner.primitives.send_response(&mut response);`), and zenoh-c's answers what that says.
fn admitted_at_the_abi(staged: Result<(), wz_session_core::query_sink::ReplyError>) {
    debug_assert_ne!(
        staged,
        Err(wz_session_core::query_sink::ReplyError::KeyExprNotMatch),
        "the core reply gate refused a reply z_query_reply had admitted"
    );
}

/// The owned marshal behind a borrowed `z_loaned_query_t`.
///
/// It lends what the session holds of the query, its key, its parameters, its value and its
/// attachment, for the length of the callback, and accumulates the replies the callback asks for.
/// A query that is kept past the callback is a copy of it ([`Self::deep_copy_deferred`]).
#[repr(C)]
pub(crate) struct QueryMarshal {
    /// This marshal's own address, set by [`Self::bind`]: the first word a loaned pointer
    /// names (`crate::loan_at`), so a pointer to the marshal and a pointer to an owned query
    /// that holds it both read back as this marshal.
    me: usize,
    parameters: Payload,
    anyke: bool,
    /// The query's VALUE payload, `None` when it carried no value ext.
    ///
    /// An `Option`, unlike the pico ABI's, and that is upstream's own contract
    /// rather than a preference: `z_queryable.c` writes
    /// `if (payload != NULL && z_bytes_len(payload) > 0)`, so a NULL is a shape
    /// the program is written to see. Handing back an empty-but-present blob
    /// would take the wrong branch.
    payload: Option<BytesState>,
    attachment: Option<BytesState>,
    /// R311y568 — the query VALUE's encoding, ALWAYS present.
    ///
    /// Not an `Option`, for the reason [`crate::sample::SampleMarshal::encoding`]
    /// gives: upstream's `z_query_encoding` returns a non-optional
    /// `const z_loaned_encoding_t *` off a Rust `Encoding` value, so a query
    /// that carried no encoding ext reports the DEFAULT rather than NULL.
    ///
    /// Note the contrast with [`Self::payload`] one field up, which IS an
    /// `Option` because `z_queryable.c` branches on its NULL. The two shapes
    /// differ because upstream's two signatures do.
    encoding: wz_session_core::sample::EncodingHint,
    /// R2261 (open-debt item 593) — the QUERIER's `(zid, eid, sn)`, or `None`
    /// when the query carried no source-info ext.
    ///
    /// ⛔ Item 593 recorded this as the one stray that "genuinely needs a value
    /// `QueryMarshal` does not carry", and the first half is true while the
    /// second is narrower than it reads: the value is carried, one layer up.
    /// The query's source info has been carried since the accessor was added,
    /// the query's record has the field, and the receive path already fills it
    /// (`session/queryable.rs` — `source_info: owned.source_info.as_ref()`).
    /// What was missing was this marshal keeping it, so a C entry point could
    /// read it back — the SAME shape R2258 measured for the other two strays,
    /// one layer deeper.
    ///
    /// Stored as the wz type and VIEWED through `source_info_c`, the contract
    /// [`crate::sample::SampleMarshal`] states for its twin: the accessor hands
    /// out a pointer whose lifetime is this marshal's.
    source_info: Option<wz_session_core::sample::SourceInfo>,
    /// The C view [`z_query_source_info`] returns a pointer to. A VALUE since
    /// zenoh-c 1.10.0 retired the owned/loaned split.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    source_info_c: crate::source_info::z_source_info_t,
    /// The query's key of an escaped copy, which owns it; empty on a marshal that lends the
    /// session's ([`Self::key`]).
    keyexpr: KeyexprState,
    /// The key [`z_query_keyexpr`] lends.
    loaned_keyexpr: z_loaned_keyexpr_t,
    loaned_payload: z_loaned_bytes_t,
    loaned_attachment: z_loaned_bytes_t,
    /// The loaned view `z_query_encoding` returns, aimed at this marshal's own
    /// [`Self::encoding`].
    loaned_encoding: crate::abi::z_loaned_encoding_t,
    /// The request id this query answers — the correlator a deferred reply and
    /// the terminator both need.
    rid: wz_session_core::wire_id::RequestId,
    /// R2594 — the query's QoS, which a DEFERRED reply inherits. Carried only
    /// so the escaped responder can seed its replies from it, as the
    /// in-dispatch responder does.
    qos: wz_session_core::sample::QosLevel,
    /// R2953 — whether the session asked this query of itself: the half of
    /// the query's route the rid alone does not name ([`KeptQuery`]).
    is_local: bool,
    /// The call the engine made of the callback this marshal is handed to, by whose row an escape
    /// keeps the query ([`Self::with_call`]). `None` on an escaped copy, which answers through its
    /// kept query instead, and on one built outside a dispatch, which is exactly the case that
    /// cannot be escaped.
    call: Option<QueryCall>,
    /// The session the queryable was declared on, held weakly: what an escape keeps the query on.
    /// `None` on one built outside a dispatch.
    engine: Option<EngineReach>,
    /// Present only on an ESCAPED marshal: the query kept past its dispatch.
    deferred: Option<KeptQuery>,
    /// What the queryable copies a large reply into its session's provider by, on a marshal the
    /// dispatch built and on its escaped copy. `None` on one built outside a dispatch and for a
    /// session without a provider.
    promotion: Option<ReplyPromotion>,
    /// Reply accumulator.
    ///
    /// `UnsafeCell` because the accessors receive `*const z_loaned_query_t` and
    /// must append. The soundness anchor is upstream's callback contract: one
    /// query's callback — and any `z_query_reply` on its loaned query — runs on
    /// the session's single drive task, so no aliasing borrow exists while it
    /// runs.
    replies: UnsafeCell<Vec<PendingReply>>,
}

impl QueryMarshal {
    /// Build the marshal with its cached views still UNBOUND. [`Self::bind`]
    /// must run once the value sits at its final address — see
    /// [`crate::sample::SampleMarshal::bind`] for why that split is
    /// load-bearing. What the session holds of the query is lent, so nothing is asked of the
    /// heap for it.
    ///
    /// # Safety
    /// The marshal goes before `query`'s borrow ends.
    unsafe fn lending(query: &QueryRef<'_>) -> Self {
        // SAFETY: the caller's contract, for each of the three.
        let lent = |bytes: &[u8]| Payload::Lent(unsafe { LentBytes::of(bytes) });
        let parameters = query.parameters.unwrap_or_default();
        Self {
            me: 0,
            anyke: parameters_has_anyke(parameters),
            parameters: lent(parameters),
            // A value the session delivered in storage of its own is held there for the
            // callback, a chunk of shared memory as the chunk, and a C program that escapes the
            // query keeps it. It is never the callback's alone: the query is kept beside the
            // call, as upstream's is. A view with nothing shareable is lent.
            payload: match query.payload_shared {
                // SAFETY: no last call is said, so nothing is asked of the caller.
                Some(shared) => Some(BytesState::of(unsafe { Payload::received(shared, false) })),
                None => query.payload.map(|value| BytesState::of(lent(value))),
            },
            attachment: query
                .attachment
                .map(|attachment| BytesState::of(lent(attachment))),
            encoding: query.encoding.map_or_else(
                crate::encoding::default_encoding,
                wz_session_core::sample::EncodingHint::of,
            ),
            source_info: query
                .source_info
                .map(wz_session_core::sample::SourceRef::to_info),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info_c: crate::source_info::z_source_info_t::empty(),
            keyexpr: KeyexprState::new(String::new()),
            loaned_keyexpr: z_loaned_keyexpr_t::alias(query.keyexpr),
            loaned_payload: z_loaned_bytes_t::null_value(),
            loaned_attachment: z_loaned_bytes_t::null_value(),
            loaned_encoding: crate::abi::z_loaned_encoding_t::null_value(),
            rid: query.rid,
            qos: query.qos,
            is_local: query.is_local,
            call: None,
            engine: None,
            deferred: None,
            promotion: None,
            replies: UnsafeCell::new(Vec::new()),
        }
    }

    /// Point every cached view at this marshal's own fields.
    fn bind(&mut self) {
        self.me = self as *const QueryMarshal as usize;
        // A key lent for the callback is a view of the session's text, not this marshal's field.
        if !crate::abi::is_view_alias_handle(self.loaned_keyexpr.handle) {
            self.loaned_keyexpr = z_loaned_keyexpr_t::from_handle(
                &self.keyexpr as *const KeyexprState as *mut c_void,
            );
        }
        self.loaned_payload = match self.payload.as_ref() {
            Some(state) => z_loaned_bytes_t::from_handle(state as *const BytesState as *mut c_void),
            None => z_loaned_bytes_t::null_value(),
        };
        self.loaned_attachment = match self.attachment.as_ref() {
            Some(state) => z_loaned_bytes_t::from_handle(state as *const BytesState as *mut c_void),
            None => z_loaned_bytes_t::null_value(),
        };
        self.loaned_encoding = crate::abi::z_loaned_encoding_t::from_handle(
            &self.encoding as *const wz_session_core::sample::EncodingHint as *mut c_void,
        );
        // R2261 — the same conversion `SampleMarshal::bind` does, at the same
        // moment and for the same reason: the C view is a VALUE living inside
        // this marshal, so it can only be filled once the marshal is at its
        // final address.
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        {
            self.source_info_c = match self.source_info.as_ref() {
                Some(info) => crate::source_info::z_source_info_t::from_runtime(info),
                None => crate::source_info::z_source_info_t::empty(),
            };
        }
    }

    /// The query's key, which a reply's key is held to: the session's while it is lent, this
    /// marshal's own on an escaped copy.
    fn key(&self) -> &str {
        // SAFETY: the view is this marshal's, live while it is, and names what `lending`'s caller
        // keeps for as long.
        unsafe { keyexpr_str(&self.loaned_keyexpr) }.unwrap_or_else(|| self.keyexpr.text())
    }

    /// Bind what the engine handed the call, and the session the query is kept on, so this
    /// marshal can be escaped. Called only by the dispatch; a marshal without them is
    /// un-escapable by construction.
    fn with_call(mut self, call: QueryCall, engine: EngineReach) -> Self {
        self.call = Some(call);
        self.engine = Some(engine);
        self
    }

    /// An INDEPENDENT copy bound to a DEFERRED responder — what an escape hands
    /// back. The reply accumulator starts EMPTY rather than copied: replies the
    /// callback already asked for belong to the borrowed marshal's flush, and
    /// duplicating them here would send each one twice.
    ///
    /// `None` when the heap has no room for what the copy keeps; the query is then not kept.
    fn deep_copy_deferred(&self, held: KeptQuery) -> Option<Self> {
        let kept = |state: Option<&BytesState>| match state {
            Some(state) => state.payload.kept().map(|copy| Some(BytesState::of(copy))),
            None => Some(None),
        };
        Some(Self {
            me: 0,
            parameters: self.parameters.kept()?,
            anyke: self.anyke,
            payload: kept(self.payload.as_ref())?,
            attachment: kept(self.attachment.as_ref())?,
            encoding: self.encoding.clone(),
            // R2261 — the ESCAPED copy keeps the querier's identity. A query
            // escaped into a `z_owned_query_t` outlives the callback, and the
            // whole reason a C program escapes one is to answer it later; a
            // copy that dropped the source info would answer `NULL` from a
            // query whose borrowed twin answered a zid.
            source_info: self.source_info.clone(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info_c: crate::source_info::z_source_info_t::empty(),
            keyexpr: KeyexprState::new(heap_text_copy(self.key())?),
            loaned_keyexpr: z_loaned_keyexpr_t::null_value(),
            loaned_payload: z_loaned_bytes_t::null_value(),
            loaned_attachment: z_loaned_bytes_t::null_value(),
            loaned_encoding: crate::abi::z_loaned_encoding_t::null_value(),
            rid: self.rid,
            qos: self.qos,
            is_local: self.is_local,
            // The COPY is the escaped end of the chain: it carries the kept
            // query rather than the call's row, so it can never be escaped
            // again.
            call: None,
            engine: None,
            deferred: Some(held),
            // A reply to the escaped copy is copied as one made in the callback is.
            promotion: self.promotion.clone(),
            replies: UnsafeCell::new(Vec::new()),
        })
    }

    /// Bind what the queryable copies a large reply by. Called only by the dispatch.
    fn with_promotion(mut self, promotion: Option<ReplyPromotion>) -> Self {
        self.promotion = promotion;
        self
    }

    /// Flush the accumulated replies into the dispatch's [`ReplyOut`].
    fn flush(&mut self, mut out: &mut dyn ReplyOut) {
        let qos = self.qos;
        let promotion = self.promotion.as_ref();
        for reply in self.replies.get_mut().drain(..) {
            flush_one(&mut out, reply, qos, promotion);
        }
    }

    /// Record one reply, routing it to the deferred seam when this marshal is
    /// an escaped one: the code the door answers, `Z_EUNAVAILABLE` when the heap has no room to
    /// keep the reply until the callback returns.
    fn push_reply(&self, reply: PendingReply) -> ZResult {
        match self.deferred.as_ref() {
            Some(held) => emit_kept(held, self.key(), self.qos, reply, self.promotion.as_ref()),
            None => {
                // SAFETY: see the `replies` field docs — the accumulator is touched
                // only from the callback's own thread.
                let replies = unsafe { &mut *self.replies.get() };
                if push_heap_row(replies, reply).is_err() {
                    return Z_EUNAVAILABLE;
                }
            }
        }
        Z_OK
    }

    /// This marshal viewed as the borrowed query the C side gets.
    fn as_loaned(&self) -> *mut z_loaned_query_t {
        self as *const QueryMarshal as *mut z_loaned_query_t
    }
}

/// Read the marshal behind a loaned query.
///
/// # Safety
/// `query` must be null or a pointer this crate handed to a query callback (or
/// minted by [`z_query_loan`]) whose marshal is still alive.
unsafe fn query_marshal<'a>(query: *const z_loaned_query_t) -> Option<&'a QueryMarshal> {
    // SAFETY: the caller's contract — the first word at `query` is the marshal's address,
    // whether `query` is the marshal or the owned value that holds it (`crate::loan_at`).
    let at = unsafe { crate::loan_at::state_at(query as *const c_void) };
    if at.is_null() {
        return None;
    }
    // SAFETY: as above.
    Some(unsafe { &*at.cast::<QueryMarshal>() })
}

/// The row's callback of a C queryable: the closure, called for each query with a marshal of it
/// built over the row the engine handed the call and the session the queryable was declared on
/// (`engine`, held weakly, so the row keeps no session open), whose replies, each naming the
/// session and the queryable ([`answer_as`]), are written by that row once the closure returns, while the call is still the engine's, so they leave before the
/// query's Final. One callback serves every face.
fn queryable_sink(
    closure: CQueryClosure,
    engine: EngineReach,
    promotion: Option<ReplyPromotion>,
) -> QueryableSink {
    QueryableSink::shared(
        move |view: &QueryRef<'_>, row: QueryRow, queryable: QblId| {
            let Some(call) = closure.callback() else {
                return;
            };
            // SAFETY: the marshal goes with this call, inside the borrow of `view`.
            let mut marshal = unsafe { QueryMarshal::lending(view) }
                .with_call(
                    QueryCall { row, queryable },
                    reach_again::<EngineHold>(&engine),
                )
                .with_promotion(promotion.clone());
            // Bind AFTER the move out of `lending` — final address only here.
            marshal.bind();
            let query_ptr = marshal.as_loaned();
            let ctx = closure.context();
            // SAFETY: `call` is the C callback and `marshal` outlives it. A panic
            // unwinding OUT of the C callback across this `extern "C"` boundary is
            // UB and would tear down the drive thread, so it is caught here.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                call(query_ptr, ctx);
            }));
            if marshal.replies.get_mut().is_empty() {
                return;
            }
            // A session gone answers nothing, as a kept query's does.
            if let Some(session) = engine.upgrade() {
                let _ = answer_as(&*session, row, view.keyexpr, queryable, &mut |out| {
                    marshal.flush(out)
                });
            }
        },
    )
}

/// Escape a borrowed query onto the heap, bound to a deferred responder — what
/// a query CHANNEL does when the callback hands it a query.
///
/// Returns a null handle when the marshal cannot be escaped: a marshal with no
/// row was built outside a dispatch (or is an escaped copy already) and would
/// produce an owned query with no way to answer, and a query the engine does not
/// keep (its session closed or gone, or not the query this thread's handler
/// answers) cannot be answered later either. So is one the heap has no room for,
/// whose keep is let go of.
///
/// # Safety
/// `src` must be null or a pointer this crate handed to a query callback.
pub(crate) unsafe fn escape_query(src: *const z_loaned_query_t) -> Handle {
    // SAFETY: the caller's contract, delegated.
    let Some(marshal) = (unsafe { query_marshal(src) }) else {
        return std::ptr::null_mut();
    };
    let (Some(call), Some(engine)) = (marshal.call, marshal.engine.as_ref()) else {
        return std::ptr::null_mut();
    };
    // The keep is taken HERE, inside the callback — the handler job the
    // dispatch's terminator job runs after — which is what makes it visible to
    // that job. One keep per escape: a query escaped twice stays open until
    // both copies are dropped.
    let kept = engine
        .upgrade()
        .map_or(Err(Refusal::Closed), |session| session.keep_query(call.row));
    escaped(marshal, engine, call.queryable, kept)
}

/// The copy of `marshal` an escape hands back for `kept`, what the engine answered the keep
/// with: a copy answering by the row of the keep on `engine`, its replies naming `queryable`, or a
/// null handle for a keep the engine refused or found no query for.
fn escaped(
    marshal: &QueryMarshal,
    engine: &EngineReach,
    queryable: QblId,
    kept: Result<Option<QueryRow>, Refusal>,
) -> Handle {
    let Ok(Some(row)) = kept else {
        return std::ptr::null_mut();
    };
    let held = KeptQuery {
        engine: reach_again::<EngineHold>(engine),
        row,
        queryable,
    };
    let Some(copy) = marshal.deep_copy_deferred(held) else {
        return std::ptr::null_mut();
    };
    let Ok(mut boxed) = heap_box(|| copy) else {
        return std::ptr::null_mut();
    };
    boxed.bind();
    Box::into_raw(boxed) as Handle
}

// --- the closure exports ----------------------------------------------------

/// Construct a query closure from its parts (zenoh-c `z_closure_query`).
///
/// Note upstream's argument ORDER — `(this_, call, drop, context)` — which is
/// not the struct's field order.
///
/// # Safety
/// `this_` must be valid and writable; `call` / `drop` must be null or valid C
/// function pointers.
#[no_mangle]
pub unsafe extern "C" fn z_closure_query(
    this_: *mut z_owned_closure_query_t,
    call: z_closure_query_callback_t,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = z_owned_closure_query_t {
                context,
                call,
                drop,
            }
        };
    });
}

/// Drop a query closure that was never declared (zenoh-c
/// `z_closure_query_drop`).
///
/// # Safety
/// `closure_` must be null or a valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_drop(closure_: *mut z_moved_closure_query_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_query_t,
        z_moved_closure_query_t,
        crate::handlers::z_internal_closure_query_null,
        crate::handlers::z_internal_closure_query_check,
        z_closure_query_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::retire(closure_, |v| crate::abi::release_closure(v.context, v.drop)) };
        Z_OK
    });
}

// --- the queryable declaration ----------------------------------------------

/// zenoh-c `z_queryable_options_t` (`zenoh_commons.h:620-627`) — 8 bytes.
///
/// Mirrored FIELD FOR FIELD rather than sized: the struct is transparent
/// upstream and `z_queryable.c` writes `opts.complete = args.complete` into it,
/// so a wrong field order silently sets the wrong thing.
#[repr(C)]
pub struct z_queryable_options_t {
    /// Whether this queryable claims to hold the COMPLETE set of data for its
    /// keyexpr — what a querier's `AllComplete` target selects on.
    pub complete: bool,
    /// Which origins the queryable accepts queries from. R311y554 — READ; it
    /// becomes the wz queryable's `allowed_origin` predicate.
    pub allowed_origin: c_int,
}

const _: () = {
    assert!(std::mem::size_of::<z_queryable_options_t>() == 8);
    assert!(std::mem::align_of::<z_queryable_options_t>() == 4);
};

/// Fill default queryable options (zenoh-c `z_queryable_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_queryable_options_default(this_: *mut z_queryable_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), QUERYABLE_DEFAULTS) };
}

/// The defaults [`z_queryable_options_default`] writes: not complete, any origin.
const QUERYABLE_DEFAULTS: Defaults = defaults!(
    z_queryable_options_t,
    &[preset!(
        z_queryable_options_t,
        allowed_origin: c_int = ZC_LOCALITY_ANY
    )]
);

/// Both fields of a `z_queryable_options_t`, resolved, with upstream's defaults
/// standing in for a NULL pointer, or `Z_EINVAL` for an origin the enum does not name.
///
/// R311y554 — extracted so `allowed_origin` is read at the SAME seam as
/// `complete`. They come from one struct and reading one while ignoring the
/// other is precisely how the second stayed "carried for layout" for six
/// rounds; a function that returns both cannot forget one.
///
/// # Safety
/// `options` must be null or a valid queryable-options struct.
pub(crate) unsafe fn queryable_declare_params(
    options: *const z_queryable_options_t,
) -> Result<(bool, wz_session_core::locality::Locality), ZResult> {
    if options.is_null() {
        // `z_queryable_options_default` writes `complete = false` and
        // `allowed_origin = ZC_LOCALITY_ANY`.
        return Ok((false, wz_session_core::locality::Locality::Any));
    }
    // SAFETY: the caller's contract.
    let o = unsafe { &*options };
    Ok((o.complete, crate::put::locality_of(o.allowed_origin)?))
}

/// Behind a `z_owned_queryable_t` handle: the C queryable's row in its session's engine.
/// Dropping it retracts the declaration on every live face.
struct QueryableState {
    /// The engine the queryable is declared on: the registry's or a node's.
    engine: EngineHold,
    /// Its row there.
    row: EntityRow,
    /// The identity of the session, which `z_queryable_id` answers.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    zid: [u8; 16],
    /// The id the queryable was declared under, which `z_queryable_id` answers and every reply
    /// of it names; 0, the null entity id, for one whose session closed as it was declared.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    eid: u32,
    /// The key this queryable was declared under, lent where the engine's record of it keeps it
    /// ([`crate::keyexpr::lent_key`]), so [`z_queryable_keyexpr`] can answer.
    keyexpr: z_loaned_keyexpr_t,
}

impl Drop for QueryableState {
    fn drop(&mut self) {
        self.engine.undeclare_entity(self.row);
    }
}

/// Declare a queryable (zenoh-c `z_declare_queryable`). Consumes the moved
/// closure on every path, for the reason [`crate::sub`] records.
///
/// # Safety
/// `session` must be a valid loaned session; `queryable` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `callback` must be a
/// valid moved closure; `options` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_declare_queryable(
    session: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *mut z_queryable_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a queryable limited to no links.
    unsafe {
        declare_queryable_on(
            session,
            queryable,
            key_expr,
            callback,
            options,
            Ok(LinkRestriction::Any),
        )
    }
}

/// The body of [`z_declare_queryable`], for a queryable that may be limited to some links.
/// `links` is the restriction the declaration stated or the code its refusal answers; the closure
/// is consumed and the queryable left in its gravestone state either way, so a refused
/// declaration runs the C `drop(context)` once and declares nothing.
///
/// # Safety
/// As [`z_declare_queryable`].
pub(crate) unsafe fn declare_queryable_on(
    session: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *mut z_queryable_options_t,
    links: Result<LinkRestriction, ZResult>,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST, so every early return below frees the
        // caller's context exactly as upstream does.
        // SAFETY: the caller's contract.
        let taken = unsafe { CQueryClosure::take(callback) };
        let (Some(cclosure), false) = (taken, queryable.is_null()) else {
            return Z_ENULL;
        };
        // The gravestone contract, written before any fallible work.
        unsafe { *queryable = z_owned_queryable_t::null_value() };
        // A refusal returns with the closure adopted above, which is dropped with the frame.
        let links = match links {
            Ok(links) => links,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract for the options struct.
        let (complete, allowed_origin) = match unsafe { queryable_declare_params(options) } {
            Ok(params) => params,
            Err(refusal) => return refusal,
        };

        // The place the queryable's state stands on is taken first, so a heap with no room for it
        // refuses while nothing is declared.
        let Ok(place) = heap_box(std::mem::MaybeUninit::<QueryableState>::uninit) else {
            return Z_EUNAVAILABLE;
        };
        // One declaration through the port, whichever engine holds the session: the registry
        // fans it out to every face and replays it onto each that comes up, a node hosts it on its
        // data plane. A set of links an engine cannot honour, and a session that has handed out
        // every entity id, are this ABI's code for a declaration it cannot make; a closed session
        // is refused as zenoh-c refuses one (`Z_EGENERIC`).
        let engine = held.engine();
        let sink = queryable_sink(
            cclosure,
            EngineHolder::downgrade(&engine),
            reply_promotion(held),
        );
        let declared = match engine.declare_entity_on_link_set(
            ke,
            // SAFETY: the caller's contract for `key_expr`, already read above.
            unsafe { crate::keyexpr::keyexpr_wire(key_expr, &engine) },
            links,
            None,
            ListenerAsk::queryable(allowed_origin, complete, false, sink),
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::Closed) => return crate::result::Z_EGENERIC,
            Err(_) => return Z_EUNAVAILABLE,
        };
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        let eid = wz_capi_port::SessionApi::entity_id_of(&*engine, declared).unwrap_or(0);
        // SAFETY: the record stands while the queryable does, which the state retracts as it goes.
        let keyexpr = unsafe {
            crate::keyexpr::lent_key(wz_capi_port::SessionApi::entity_key_loan(
                &*engine, declared,
            ))
        };
        let state = QueryableState {
            engine,
            row: declared,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            zid: held.zid(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            eid,
            keyexpr,
        };
        let handle = Box::into_raw(Box::write(place, state)) as Handle;
        // SAFETY: the caller's contract.
        unsafe { *queryable = z_owned_queryable_t::from_handle(handle) };
        Z_OK
    })
}

/// Declare a queryable the C side never holds (zenoh-c
/// `z_declare_background_queryable`): it lives until the session is closed.
///
/// R311y568. The subscriber twin has existed since the declare plane landed;
/// this one is the same construction for the same reason, and its absence was a
/// link error for any program using upstream's background form on the query
/// side.
///
/// Implemented by declaring into a LOCAL owned handle and DISCARDING it, exactly
/// as [`crate::sub::z_declare_background_subscriber`] does — see that function
/// for the full argument, including why the discard is a deliberate leak and why
/// `mem::forget` here would be a no-op that merely looked load-bearing.
///
/// # Safety
/// `session` must be a valid loaned session; `key_expr` must be a valid loaned
/// keyexpr; `callback` must be a valid moved closure; `options` must be null or
/// valid.
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_queryable(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *mut z_queryable_options_t,
) -> ZResult {
    let mut sink = z_owned_queryable_t::null_value();
    // SAFETY: the caller's contract, delegated — the local sink absorbs the
    // handle the owned form would have written out, and then goes out of scope
    // without reclaiming it.
    unsafe { z_declare_queryable(session, &mut sink, key_expr, callback, options) }
}

/// This queryable's GLOBAL ENTITY ID (zenoh-c `z_queryable_id`).
///
/// R311y568. UNSTABLE-gated, as upstream gates it and as its return type
/// requires — see [`crate::sub::z_subscriber_id`] for the full argument.
///
/// The entity id is the one the queryable was declared under, not the handle's address the other
/// entities answer with: every reply of the queryable names it, and upstream's
/// `z_queryable_id` answers the id its replies name (`zenoh/src/api/queryable.rs` @
/// `eid: self.inner.id,`).
///
/// # Safety
/// `queryable` must be null or a valid loaned queryable.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_queryable_id(
    queryable: *const z_loaned_queryable_t,
) -> crate::entity::z_entity_global_id_t {
    guard_val(crate::entity::z_entity_global_id_t::empty(), || {
        if queryable.is_null() {
            return crate::entity::z_entity_global_id_t::empty();
        }
        // SAFETY: the caller's contract — a live `Box<QueryableState>`.
        let handle = unsafe { (*queryable).handle };
        if handle.is_null() {
            return crate::entity::z_entity_global_id_t::empty();
        }
        // SAFETY: as above.
        let state = unsafe { &*(handle as *const QueryableState) };
        crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t { id: state.zid },
            eid: state.eid,
        }
    })
}

/// The keyexpr a queryable was declared under (zenoh-c `z_queryable_keyexpr`).
///
/// R311y568. The borrow is valid for as long as the queryable is, which is
/// upstream's contract: the state is boxed and the view is aimed at its own
/// field, so the pointer outlives every call but not the declaration.
///
/// # Safety
/// `queryable` must be null or a valid loaned queryable.
#[no_mangle]
pub unsafe extern "C" fn z_queryable_keyexpr(
    queryable: *const z_loaned_queryable_t,
) -> *const z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        if queryable.is_null() {
            return std::ptr::null();
        }
        // SAFETY: the caller's contract — the handle is a live
        // `Box<QueryableState>` this crate leaked.
        let handle = unsafe { (*queryable).handle };
        if handle.is_null() {
            return std::ptr::null();
        }
        // SAFETY: as above.
        let state = unsafe { &*(handle as *const QueryableState) };
        crate::keyexpr::lent_key_at(
            &state.keyexpr,
            wz_capi_port::SessionApi::entity_key_loan(&*state.engine, state.row).is_some(),
        )
    })
}

/// Undeclare a queryable (zenoh-c `z_undeclare_queryable`).
///
/// # Safety
/// `this_` must be null or a valid moved queryable.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_queryable(this_: *mut z_moved_queryable_t) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<QueryableState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut QueryableState))
            })
        };
        Z_OK
    })
}

/// Drop a queryable (zenoh-c `z_queryable_drop`) — what `z_drop(z_move(qable))`
/// dispatches to.
///
/// # Safety
/// `this_` must be null or a valid moved queryable.
#[no_mangle]
pub unsafe extern "C" fn z_queryable_drop(this_: *mut z_moved_queryable_t) {
    crate::abi::owned_row!(
        drop z_owned_queryable_t,
        z_moved_queryable_t,
        z_internal_queryable_null,
        z_internal_queryable_check,
        z_queryable_drop,
    );
    // SAFETY: delegated — the slot is nulled there, so a double drop is a no-op.
    let _ = unsafe { z_undeclare_queryable(this_) };
}

/// Borrow a queryable (zenoh-c `z_queryable_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned queryable.
#[no_mangle]
pub unsafe extern "C" fn z_queryable_loan(
    this_: *const z_owned_queryable_t,
) -> *const z_loaned_queryable_t {
    this_ as *const z_loaned_queryable_t
}

/// `true` iff the owned queryable holds a live handle (zenoh-c
/// `z_internal_queryable_check`).
///
/// # Safety
/// `this_` must be null or a valid owned queryable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_queryable_check(this_: *const z_owned_queryable_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned queryable (zenoh-c `z_internal_queryable_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned queryable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_queryable_null(this_: *mut z_owned_queryable_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_queryable_t::null_value() };
    }
}

// --- the query accessors ----------------------------------------------------

/// Borrow a query's keyexpr (zenoh-c `z_query_keyexpr`).
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_keyexpr(
    this_: *const z_loaned_query_t,
) -> *const z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { query_marshal(this_) } {
            Some(m) => &m.loaned_keyexpr as *const z_loaned_keyexpr_t,
            None => std::ptr::null(),
        }
    })
}

/// zenoh-c `z_reply_keyexpr_t` (`zenoh_commons.h:171-181`).
///
/// Two values and a `DEFAULT` alias for the second, so the C spelling
/// `Z_REPLY_KEYEXPR_DEFAULT` and `Z_REPLY_KEYEXPR_MATCHING_QUERY` are the same
/// discriminant — which is why this is a plain `u32` constant pair rather than
/// a Rust enum with three variants.
pub const Z_REPLY_KEYEXPR_ANY: u32 = 0;
/// See [`Z_REPLY_KEYEXPR_ANY`]. `Z_REPLY_KEYEXPR_DEFAULT` aliases this one.
pub const Z_REPLY_KEYEXPR_MATCHING_QUERY: u32 = 1;

/// Whether this query accepts replies under ANY key (zenoh-c
/// `z_query_accepts_replies`).
///
/// R2258 (open-debt item 593) — the second of the twelve strays, and like
/// `z_session_id` it needed no new machinery: the answer is the `_anyke`
/// selector token, which `QueryMarshal` has carried in its `anyke` field
/// since the marshal was written and which `parameters_has_anyke` derives.
///
/// ⚠ The item recorded these strays as "accessors, each needing a value wz's
/// marshals do not carry yet". MEASURED, that is the opposite of the case here
/// — the marshal carries it and the reply path already CONSULTS it, so the only
/// thing missing was the C entry point that reads it back.
///
/// A gravestoned query answers `MATCHING_QUERY`, which is upstream's
/// `Z_REPLY_KEYEXPR_DEFAULT`: the conservative half, since a caller that
/// mistakes a dead query for one accepting anything would send a reply the
/// responder is supposed to refuse.
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_accepts_replies(this_: *const z_loaned_query_t) -> u32 {
    guard_val(Z_REPLY_KEYEXPR_MATCHING_QUERY, || {
        // SAFETY: the caller's contract.
        match unsafe { query_marshal(this_) } {
            Some(m) if m.anyke => Z_REPLY_KEYEXPR_ANY,
            _ => Z_REPLY_KEYEXPR_MATCHING_QUERY,
        }
    })
}

/// The QUERIER's `(zid, eid, sn)`, or NULL when the query carried none
/// (zenoh-c `z_query_source_info`).
///
/// R2261 (open-debt item 593) — the LAST of the twelve strays, and the one the
/// item said would need a value wz did not carry. Re-measured, the value was
/// carried: the record's `source_info` is filled by the receive path out of the
/// query's own source-info ext, and what this round added is the marshal
/// keeping it plus this door. The item's sentence was right about
/// `QueryMarshal` and wrong about the tree.
///
/// NULL rather than a zeroed struct for the absent case, because upstream
/// returns `Option<&z_source_info_t>` (`~/zenoh-c-ref/src/queryable.rs` @
/// `pub extern "C" fn z_query_source_info`) and a C program written against it
/// checks the pointer. A zeroed struct would read as a real querier whose zid
/// is sixteen zero bytes.
///
/// The pointer borrows the marshal, exactly as [`z_sample_source_info`] does —
/// see that function for the lifetime contract.
///
/// UNSTABLE-gated as upstream gates it: MEASURED with `nm -D` against all four
/// provisioned 1.10.0 oracles, the two no-unstable arms define it ZERO times.
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_query_source_info(
    this_: *const z_loaned_query_t,
) -> *const crate::source_info::z_source_info_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { query_marshal(this_) } {
            Some(m) if m.source_info.is_some() => {
                &m.source_info_c as *const crate::source_info::z_source_info_t
            }
            _ => std::ptr::null(),
        }
    })
}

/// Write a view over a query's selector parameters (zenoh-c
/// `z_query_parameters`).
///
/// # Safety
/// `this_` must be null or a live loaned query; `parameters` must be null or
/// valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_query_parameters(
    this_: *const z_loaned_query_t,
    parameters: *mut z_view_string_t,
) {
    guard_val((), || {
        if parameters.is_null() {
            return;
        }
        // Written before the read so a caller that ignores a gravestone query
        // sees an empty string rather than a stale stack value.
        // SAFETY: the caller's contract.
        unsafe { *parameters = z_view_string_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        if let Some(m) = unsafe { query_marshal(this_) } {
            // The parameters are raw bytes on the wire; upstream hands back a
            // string view over them and prints with `%.*s`, so a non-UTF-8
            // selector is passed through rather than rejected.
            let text = unsafe { std::str::from_utf8_unchecked(&m.parameters) };
            unsafe { *parameters = view_string_over(text) };
        }
    });
}

/// Borrow a query's VALUE payload, or NULL when it carried none (zenoh-c
/// `z_query_payload`).
///
/// NULL is the absence signal `z_queryable.c` branches on — see
/// `QueryMarshal::payload`.
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_payload(
    this_: *const z_loaned_query_t,
) -> *const z_loaned_bytes_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { query_marshal(this_) } {
            Some(m) if m.payload.is_some() => &m.loaned_payload as *const z_loaned_bytes_t,
            _ => std::ptr::null(),
        }
    })
}

// --- R311y568: the query's mutable accessors + its encoding + the owned pair -
//
// Six symbols upstream defines and this cdylib did not. The three `_mut`
// spellings are what a C program calling `z_bytes_writer_*` on a query's payload
// needs, and `z_query_encoding` is the read that was blocked until the marshal
// carried one.

/// The query VALUE's encoding (zenoh-c `z_query_encoding`).
///
/// NEVER null for a live query — see `QueryMarshal::encoding` for why an absent
/// ext reports the default rather than NULL.
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_encoding(
    this_: *const z_loaned_query_t,
) -> *const crate::abi::z_loaned_encoding_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { query_marshal(this_) } {
            Some(m) => &m.loaned_encoding as *const crate::abi::z_loaned_encoding_t,
            None => std::ptr::null(),
        }
    })
}

/// Mutably borrow a query's VALUE payload (zenoh-c `z_query_payload_mut`).
///
/// Keeps [`z_query_payload`]'s NULL-on-absent gate: upstream's own
/// `z_queryable.c` branches on the null, and the mutable spelling reaching for a
/// present-but-empty blob instead would take the other branch.
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_payload_mut(
    this_: *mut z_loaned_query_t,
) -> *mut z_loaned_bytes_t {
    guard_val(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { query_marshal(this_) } {
            Some(m) if m.payload.is_some() => {
                &m.loaned_payload as *const z_loaned_bytes_t as *mut z_loaned_bytes_t
            }
            _ => std::ptr::null_mut(),
        }
    })
}

/// Mutably borrow a query's ATTACHMENT (zenoh-c `z_query_attachment_mut`).
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_attachment_mut(
    this_: *mut z_loaned_query_t,
) -> *mut z_loaned_bytes_t {
    guard_val(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { query_marshal(this_) } {
            Some(m) if m.attachment.is_some() => {
                &m.loaned_attachment as *const z_loaned_bytes_t as *mut z_loaned_bytes_t
            }
            _ => std::ptr::null_mut(),
        }
    })
}

/// Borrow a query's attachment, or NULL when it carried none (zenoh-c
/// `z_query_attachment`).
///
/// # Safety
/// `this_` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_attachment(
    this_: *const z_loaned_query_t,
) -> *const z_loaned_bytes_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { query_marshal(this_) } {
            Some(m) if m.attachment.is_some() => &m.loaned_attachment as *const z_loaned_bytes_t,
            _ => std::ptr::null(),
        }
    })
}

/// zenoh-c `z_query_reply_options_t` (`zenoh_commons.h:1023-1047`) — 40 bytes
/// on the no-unstable oracle, 48 with `Z_FEATURE_UNSTABLE_API`.
///
/// Mirrored field for field so rustc computes the size from the SAME list the
/// header declares, rather than from a transcribed constant — the discipline
/// R311y538 established for the publisher options structs, and the reason both
/// arms are written out below.
#[repr(C)]
pub struct z_query_reply_options_t {
    /// Reply value encoding. R311y547 — READ, and carried on the reply's own
    /// `MsgPut` body (the E-flag), which is where a foreign querier reads it
    /// from. Typed rather than `*mut c_void` now that the field is used; the
    /// layout is unchanged, a pointer being a pointer.
    pub encoding: *mut crate::abi::z_moved_encoding_t,
    /// Congestion control. Accepted and ignored — deprecated upstream ("Reply
    /// congestion control is not supported anymore"), which applies none.
    pub congestion_control: c_int,
    /// Priority. Accepted and ignored — upstream marks it deprecated ("Reply
    /// priority is not supported anymore") and does not apply it.
    pub priority: c_int,
    /// Express flag. R2947 — HONOURED over the query's inherited QoS, as
    /// upstream's `reply.express(options.is_express)` is.
    pub is_express: bool,
    /// Explicit timestamp. R311y563 — READ. It was "accepted and ignored" on
    /// the reasoning that the type did not exist here; `z_timestamp_t` landed
    /// at R311y557 and the reason expired with it. BORROWED, not moved:
    /// upstream declares `struct z_timestamp_t *timestamp`, a concrete struct
    /// the caller keeps.
    pub timestamp: *mut crate::timestamp::z_timestamp_t,
    /// Source info — present only under `Z_FEATURE_UNSTABLE_API`. R311y563:
    /// READ and CONSUMED, stamped onto the reply body's source_info ext.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub source_info: *const crate::source_info::z_source_info_t,
    /// Reply attachment. CARRIED, unlike the fields above: it rides the reply's
    /// own body and a queryable that attaches metadata is answering a different
    /// question than one that does not.
    pub attachment: *mut z_moved_bytes_t,
}

/// Fill default reply options (zenoh-c `z_query_reply_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_options_default(this_: *mut z_query_reply_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), REPLY_DEFAULTS) };
}

/// The defaults [`z_query_reply_options_default`] writes: a reply's levels, BLOCK and data
/// priority, over null pointers and no express.
const REPLY_DEFAULTS: Defaults = defaults!(
    z_query_reply_options_t,
    &[
        preset!(
            z_query_reply_options_t,
            congestion_control: c_int = Z_CONGESTION_CONTROL_BLOCK
        ),
        preset!(z_query_reply_options_t, priority: c_int = Z_PRIORITY_DATA),
    ]
);

/// Whether zenoh-c refuses a reply at `ke` under `timestamp` to `query`, which it answers
/// `Z_EGENERIC` as every failed reply (`zenoh-c/src/queryable.rs` @
/// `if let Err(e) = reply.wait() {`): zenoh's reply bails for a key outside the query's
/// (`zenoh/src/api/queryable.rs` @
/// `if !self._accepts_any_replies() && !self.key_expr().intersects(&sample.key_expr) {`), and a
/// timestamp whose id names no clock is one upstream's cannot hold and no peer can read
/// (`TimestampZid::names_a_clock`).
fn reply_is_refused(
    query: &QueryMarshal,
    ke: &str,
    timestamp: Option<&wz_session_core::sample::TimestampHint>,
) -> bool {
    !reply_keyexpr_is_covered(query.key(), ke, query.anyke)
        || timestamp.is_some_and(|stamp| !stamp.zid.names_a_clock())
}

/// Reply to a query (zenoh-c `z_query_reply`), consuming the payload.
///
/// The `reply ⊆ query` contract is enforced here rather than trusted: a reply
/// whose keyexpr the query does not cover is rejected with `Z_EGENERIC`, as zenoh-c
/// rejects it, instead of being put on the wire for a peer to drop. Routed through the same
/// intersection SSOT the RECEIVE side uses.
///
/// # Safety
/// `this_` must be null or a live loaned query; `key_expr` must be null or a
/// valid loaned keyexpr; `payload` must be null or a valid moved bytes, which is
/// consumed; `options` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply(
    this_: *const z_loaned_query_t,
    key_expr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_query_reply_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the payload FIRST and on every path — upstream's ownership
        // transfer is unconditional, so an early return that skipped it would
        // leak the caller's payload.
        // R3062 -- taken as an OUTBOUND payload, so a chunk of shared memory stays a chunk
        // until the reply is sent, and is sent as one.
        // SAFETY: the caller's contract.
        let taken = unsafe { crate::bytes::take_outbound(payload) };
        let (encoding, attachment, timestamp, source_info) = if options.is_null() {
            (None, None, None, None)
        } else {
            // SAFETY: the caller's contract. The encoding and the attachment
            // are both TAKEN, as upstream specifies for owned options fields —
            // an encoding may be heap-owned since R311y564. Both happen before
            // any early return, so a failed reply still consumes what upstream
            // would have consumed.
            unsafe {
                (
                    crate::encoding::take_stated_encoding(&mut (*options).encoding),
                    crate::bytes::take_payload((*options).attachment),
                    // BORROWED — a concrete struct the caller keeps.
                    crate::timestamp::timestamp_hint(
                        (*options).timestamp as *const std::ffi::c_void,
                    ),
                    // TAKEN — a `z_moved_*` field, consumed on every path.
                    reply_source_info(options),
                )
            }
        };

        // SAFETY: the caller's contract, delegated.
        let Some(marshal) = (unsafe { query_marshal(this_) }) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        let Some(ke) = (unsafe { keyexpr_str(key_expr) }) else {
            return Z_ENULL;
        };
        let Some(payload) = taken else {
            return Z_ENULL;
        };
        if reply_is_refused(marshal, ke, timestamp.as_ref()) {
            return crate::result::Z_EGENERIC;
        }
        // R2947 — `is_express`, read only when options were given, as upstream
        // applies it only inside its `if let Some(options)`.
        // SAFETY: the caller's contract — null or a valid options struct.
        let express = (!options.is_null()).then(|| unsafe { (*options).is_express });
        let Some(keyexpr) = heap_text_copy(ke) else {
            return Z_EUNAVAILABLE;
        };
        marshal.push_reply(PendingReply::Put {
            keyexpr,
            payload,
            encoding,
            attachment,
            timestamp,
            source_info,
            express,
        })
    })
}

/// Options for `z_query_reply_del` (`zenoh_commons.h:1052-1081`).
///
/// R311y565 — the struct was NOT DECLARED AT ALL until this round, which is a
/// bigger gap than an unread field: `z_query_reply_del` had no signature to take
/// and a C program that wanted to answer a query with a DELETE could not be
/// written against this ABI. Carried as named debt since R311y563.
///
/// Upstream's fields in upstream's order, minus the encoding its Put sibling
/// has — see `PendingReply::Del` for why a Del carries none.
#[repr(C)]
pub struct z_query_reply_del_options_t {
    /// Congestion control. Accepted and ignored, as on the Put reply (and as
    /// upstream does).
    pub congestion_control: c_int,
    /// Priority. Accepted and ignored — deprecated upstream, as on the Put
    /// reply.
    pub priority: c_int,
    /// Express flag. R2947 — HONOURED, as on the Put reply.
    pub is_express: bool,
    /// Explicit timestamp. BORROWED — a concrete struct the caller keeps.
    pub timestamp: *mut crate::timestamp::z_timestamp_t,
    /// Source info — present only under `Z_FEATURE_UNSTABLE_API`. TAKEN.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub source_info: *const crate::source_info::z_source_info_t,
    /// Reply attachment. TAKEN and carried.
    pub attachment: *mut z_moved_bytes_t,
}

/// Fill default del-reply options (zenoh-c `z_query_reply_del_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_del_options_default(
    this_: *mut z_query_reply_del_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), REPLY_DEL_DEFAULTS) };
}

/// The defaults [`z_query_reply_del_options_default`] writes: the levels of a put reply
/// ([`z_query_reply_options_default`]) over null pointers and no express.
const REPLY_DEL_DEFAULTS: Defaults = defaults!(
    z_query_reply_del_options_t,
    &[
        preset!(
            z_query_reply_del_options_t,
            congestion_control: c_int = Z_CONGESTION_CONTROL_BLOCK
        ),
        preset!(z_query_reply_del_options_t, priority: c_int = Z_PRIORITY_DATA),
    ]
);

/// zenoh-c `z_query_reply_err_options_t` (`zenoh_commons.h:1086-1091`) — 8
/// bytes, one field.
///
/// R311y568 — NOT DECLARED AT ALL until this round, the same gap
/// [`z_query_reply_del_options_t`] had at y565: `z_query_reply_err` had no
/// signature to take, so a C program that wanted to answer a query with an
/// application-level ERROR could not be written against this ABI.
#[repr(C)]
pub struct z_query_reply_err_options_t {
    /// The encoding of the ERROR payload. TAKEN — a `z_moved_*` field, consumed
    /// on every path including the error ones.
    pub encoding: *mut crate::abi::z_moved_encoding_t,
}

/// Fill default err-reply options (zenoh-c `z_query_reply_err_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_err_options_default(
    this_: *mut z_query_reply_err_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), REPLY_ERR_DEFAULTS) };
}

/// The defaults [`z_query_reply_err_options_default`] writes: a null encoding.
const REPLY_ERR_DEFAULTS: Defaults = defaults!(z_query_reply_err_options_t);

/// Answer a query with an application-level ERROR (zenoh-c
/// `z_query_reply_err`).
///
/// The third reply form, alongside [`z_query_reply`] and [`z_query_reply_del`],
/// and the only one that takes NO keyexpr — see `PendingReply::Err` for why
/// that is upstream's signature rather than an omission here, and why the
/// coverage gate the other two run has nothing to check.
///
/// Accumulated into the query marshal like its siblings, so an error reply
/// emitted from an ESCAPED query leaves through the same `KeptQuery` route.
///
/// # Safety
/// `this_` must be null or a live loaned query; `payload` must be null or a valid
/// moved bytes, which is consumed; `options` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_err(
    this_: *const z_loaned_query_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_query_reply_err_options_t,
) -> ZResult {
    guarded(|| {
        // Consumed FIRST and on every path, as on the Put arm: upstream's
        // ownership transfer is unconditional.
        // SAFETY: the caller's contract.
        let taken = unsafe { crate::bytes::take_outbound(payload) };
        let encoding = if options.is_null() {
            None
        } else {
            // SAFETY: the caller's contract — a `z_moved_*` field, taken before
            // any early return.
            unsafe { crate::encoding::take_stated_encoding(&mut (*options).encoding) }
        };

        // SAFETY: the caller's contract, delegated.
        let Some(marshal) = (unsafe { query_marshal(this_) }) else {
            return Z_ENULL;
        };
        let Some(payload) = taken else {
            return Z_ENULL;
        };
        marshal.push_reply(PendingReply::Err { payload, encoding })
    })
}

/// The del-reply options' source info, on the arm that declares one.
///
/// # Safety
/// `options` must be a valid del-reply options struct.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
unsafe fn reply_del_source_info(
    options: *mut z_query_reply_del_options_t,
) -> Option<wz_session_core::sample::SourceInfo> {
    // SAFETY: the caller's contract.
    unsafe { crate::source_info::borrowed_source_info((*options).source_info) }
}

/// The no-unstable arm: upstream does not declare the field there.
///
/// # Safety
/// `options` is unused; the signature matches the sibling above.
#[cfg(feature = "zenoh-c-no-unstable-api")]
unsafe fn reply_del_source_info(
    _options: *mut z_query_reply_del_options_t,
) -> Option<wz_session_core::sample::SourceInfo> {
    None
}

/// Answer a query with a DELETE (zenoh-c `z_query_reply_del`).
///
/// The Del half of [`z_query_reply`], sharing its keyexpr-coverage gate and its
/// `ReplyMeta` flush so the two forms cannot answer differently about anything
/// but the kind. The owned options fields are consumed on every path, including
/// the error ones, exactly as on the Put side.
///
/// # Safety
/// `this_` must be null or a valid loaned query; `key_expr` must be null or a
/// valid loaned keyexpr; `options` must be null or a valid del-reply options
/// struct.
#[no_mangle]
pub unsafe extern "C" fn z_query_reply_del(
    this_: *const z_loaned_query_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_query_reply_del_options_t,
) -> ZResult {
    guarded(|| {
        let (attachment, timestamp, source_info) = if options.is_null() {
            (None, None, None)
        } else {
            // SAFETY: the caller's contract. Taken BEFORE any early return, so a
            // refused reply still consumes what upstream would have consumed.
            unsafe {
                (
                    crate::bytes::take_payload((*options).attachment),
                    crate::timestamp::timestamp_hint(
                        (*options).timestamp as *const std::ffi::c_void,
                    ),
                    reply_del_source_info(options),
                )
            }
        };

        // SAFETY: the caller's contract, delegated.
        let Some(marshal) = (unsafe { query_marshal(this_) }) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        let Some(ke) = (unsafe { keyexpr_str(key_expr) }) else {
            return Z_ENULL;
        };
        if reply_is_refused(marshal, ke, timestamp.as_ref()) {
            return crate::result::Z_EGENERIC;
        }
        // R2947 — `is_express`, read only when options were given, as upstream
        // applies it only inside its `if let Some(options)`.
        // SAFETY: the caller's contract — null or a valid options struct.
        let express = (!options.is_null()).then(|| unsafe { (*options).is_express });
        let Some(keyexpr) = heap_text_copy(ke) else {
            return Z_EUNAVAILABLE;
        };
        marshal.push_reply(PendingReply::Del {
            keyexpr,
            attachment,
            timestamp,
            source_info,
            express,
        })
    })
}

// --- the OWNED query --------------------------------------------------------

/// Mutably borrow an owned query (zenoh-c `z_query_loan_mut`).
///
/// The loan is the owned value's own address, as zenoh-c's is, so that
/// [`z_query_take_from_loaned`] can empty the value it takes from (`crate::loan_at`).
///
/// # Safety
/// `this_` must be null or a valid owned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_loan_mut(this_: *mut z_owned_query_t) -> *mut z_loaned_query_t {
    this_ as *mut z_loaned_query_t
}

/// Deep-copy a borrowed query into an owned one (zenoh-c `z_query_clone`).
///
/// ## An ESCAPE, not merely a copy — and that is what makes it correct
///
/// Routed through `escape_query`, the same path `z_fifo_channel_query_new`
/// takes, rather than through a plain field copy. The reason is the
/// `ResponseFinal`: a cloned query can be REPLIED to, so it must carry a
/// `KeptQuery` and hold the query like any escape, or the terminator would go
/// out while the clone still holds an unanswered query and the querier would see
/// the replies truncated.
///
/// A query built OUTSIDE a dispatch has no face session and therefore cannot be
/// escaped; cloning one yields a gravestone rather than a value that would
/// silently fail to answer.
///
/// # Safety
/// `dst` must be null or valid and writable; `this_` must be null or a live
/// loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_clone(dst: *mut z_owned_query_t, this_: *const z_loaned_query_t) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_query_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        let handle = unsafe { escape_query(this_) };
        if !handle.is_null() {
            // SAFETY: as above.
            unsafe { *dst = z_owned_query_t::from_handle(handle) };
        }
    });
}

/// Take ownership of a mutably borrowed query (zenoh-c
/// `z_query_take_from_loaned`).
///
/// A MOVE out of an owned query, a COPY out of a callback's argument, for the reason spelled out
/// at [`crate::sample::z_sample_take_from_loaned`]. For the callback's marshal the copy is
/// additionally the RIGHT shape, because it is an escape that takes its own `ResponseFinal`
/// hold: stealing the borrowed marshal would leave the dispatch with a marshal it still flushes
/// replies from.
///
/// # Safety
/// `dst` must be null or valid and writable; `src` must be null, a live owned query or a live
/// loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_take_from_loaned(
    dst: *mut z_owned_query_t,
    src: *mut z_loaned_query_t,
) {
    if dst.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    match unsafe { crate::loan_at::take_slot(src as *mut c_void, z_owned_query_t::null_value()) } {
        Some(handle) => {
            // SAFETY: the caller's contract — `dst` is writable. The word moved is not followed.
            unsafe { *dst = z_owned_query_t::from_handle(handle) }
        }
        // SAFETY: the caller's contract, delegated.
        None => unsafe { z_query_clone(dst, src as *const z_loaned_query_t) },
    }
}

/// Borrow an owned query (zenoh-c `z_query_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_loan(this_: *const z_owned_query_t) -> *const z_loaned_query_t {
    guard_val(std::ptr::null(), || {
        if this_.is_null() {
            return std::ptr::null();
        }
        // The handle IS the marshal pointer, which is what the accessors read —
        // so a loan is a read of slot 0, not a cast of the owned struct.
        // SAFETY: the caller's contract.
        unsafe { (*this_).handle as *const z_loaned_query_t }
    })
}

/// `true` iff the owned query holds a live marshal (zenoh-c
/// `z_internal_query_check`).
///
/// # Safety
/// `this_` must be null or a valid owned query.
#[no_mangle]
pub unsafe extern "C" fn z_internal_query_check(this_: *const z_owned_query_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned query (zenoh-c `z_internal_query_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned query.
#[no_mangle]
pub unsafe extern "C" fn z_internal_query_null(this_: *mut z_owned_query_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_query_t::null_value() };
    }
}

/// Drop an owned query (zenoh-c `z_query_drop`) — which is what SENDS the
/// `ResponseFinal` for an escaped query, via its `KeptQuery`'s drop.
///
/// # Safety
/// `this_` must be null or a valid moved query.
#[no_mangle]
pub unsafe extern "C" fn z_query_drop(this_: *mut z_moved_query_t) {
    crate::abi::owned_row!(
        drop z_owned_query_t,
        z_moved_query_t,
        z_internal_query_null,
        z_internal_query_check,
        z_query_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<QueryMarshal>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut QueryMarshal))
            })
        };
        Z_OK
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The session of a test's escape, which none of them opens: a reach of no engine, so a keep
    /// released through it finds no session and does nothing.
    #[cfg(all(feature = "os-host", not(feature = "zenoh-c-no-unstable-api")))]
    fn detached_engine() -> EngineReach {
        wz_capi_coop::EngineHandle::vacant()
    }

    /// The marshal of `view`, which the test keeps for longer than it.
    fn lent_marshal(view: &QueryRef<'_>) -> QueryMarshal {
        // SAFETY: each caller's record borrows what outlives the marshal it asks for.
        unsafe { QueryMarshal::lending(view) }
    }

    /// A keep of no session, for a test that reads only what an escaped copy carries.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    fn detached_keep() -> KeptQuery {
        KeptQuery {
            engine: detached_engine(),
            row: QueryRow {
                generation: 0,
                rid: 0,
            },
            queryable: 0,
        }
    }

    /// A query is escaped by the keep the engine answers for the call's row, and the copy
    /// answers by the row of that keep; a keep the engine finds no query for, or refuses, escapes
    /// nothing, and neither does a call whose session is gone. An escaped copy carries no call's
    /// row and is not escaped again, and its replies name the queryable the call named. CONTROL: a marshal built outside a dispatch carries none and
    /// is not escaped. Turned red by an escape that holds the query by anything but the engine's
    /// keep, that hands back a copy the engine did not keep, or that names another queryable.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_query_is_escaped_by_the_keep_of_its_calls_row_and_only_then() {
        let call = QueryCall {
            row: QueryRow {
                generation: wz_capi_port::CALL_ROWS | 1,
                rid: 3,
            },
            queryable: 41,
        };
        let kept = QueryRow {
            generation: 7,
            rid: 3,
        };
        let view = sourced(None);
        let mut marshal = lent_marshal(&view).with_call(call, detached_engine());
        marshal.bind();
        for (answer, escapes) in [
            (Ok(Some(kept)), true),
            (Ok(None), false),
            (Err(Refusal::Closed), false),
            (Err(Refusal::TableFull), false),
        ] {
            let handle = escaped(&marshal, &detached_engine(), call.queryable, answer);
            assert_eq!(!handle.is_null(), escapes, "{answer:?}");
            if escapes {
                // SAFETY: the live `Box<QueryMarshal>` the escape leaked.
                let mut copy = unsafe { Box::from_raw(handle as *mut QueryMarshal) };
                assert!(
                    copy.deferred.as_ref().is_some_and(|held| held.row == kept),
                    "the copy answers by the row of the keep"
                );
                assert_eq!(
                    copy.deferred.as_ref().map(|held| held.queryable),
                    Some(41),
                    "the copy's replies name the queryable"
                );
                assert_eq!(copy.call, None, "the copy carries no call's row");
                copy.bind();
                // SAFETY: as above, for the copy.
                assert!(unsafe { escape_query(copy.as_loaned()) }.is_null());
            }
        }
        // SAFETY: a bound marshal on this frame, as a dispatch hands one to its callback.
        assert!(
            unsafe { escape_query(marshal.as_loaned()) }.is_null(),
            "the call's session is gone"
        );
        let mut bare = lent_marshal(&view);
        bare.bind();
        // SAFETY: as above.
        assert!(
            unsafe { escape_query(bare.as_loaned()) }.is_null(),
            "CONTROL: a marshal no dispatch bound a row to is not escaped"
        );
    }

    /// A `ReplyOut` that records the per-reply QoS override each keyed reply
    /// carried, which is the one value `flush_one`'s `is_express` fold feeds.
    #[derive(Default)]
    struct QosTap {
        seen: Vec<Option<wz_session_core::sample::QosLevel>>,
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

    /// R2947 — a reply's `is_express` overrides ONLY the express bit of the
    /// QoS it inherits from the query; absent options leave the inheritance
    /// whole (`None`), which is what R2594 made every reply do. Both arms.
    #[test]
    fn a_reply_is_express_overrides_only_the_express_bit_it_inherits() {
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::sample::QosLevel;
        let query_qos = QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, false);
        let put = |express| PendingReply::Put {
            keyexpr: "a/b".to_owned(),
            payload: Outbound::Bytes(crate::bytes::Payload::Owned(vec![1])),
            encoding: None,
            attachment: None,
            timestamp: None,
            source_info: None,
            express,
        };
        let del = |express| PendingReply::Del {
            keyexpr: "a/b".to_owned(),
            attachment: None,
            timestamp: None,
            source_info: None,
            express,
        };
        let mut tap = QosTap::default();
        {
            let mut out: &mut dyn ReplyOut = &mut tap;
            flush_one(&mut out, put(Some(true)), query_qos, None);
            flush_one(&mut out, del(Some(true)), query_qos, None);
            flush_one(&mut out, put(None), query_qos, None);
            flush_one(
                &mut out,
                del(Some(false)),
                query_qos.with_express(true),
                None,
            );
        }
        let expressed = query_qos.with_express(true);
        assert_eq!(
            tap.seen[0],
            Some(expressed),
            "Put: express set, rest inherited"
        );
        assert_eq!(
            tap.seen[1],
            Some(expressed),
            "Del: express set, rest inherited"
        );
        assert_eq!(
            tap.seen[2], None,
            "no options: the query's QoS is inherited whole"
        );
        assert_eq!(
            tap.seen[3],
            Some(query_qos),
            "is_express=false clears an express query's bit"
        );
    }

    /// A `ReplyOut` that records, for each keyed Put reply, the bytes of the buffer of shared
    /// memory it was staged from, or `None` for a reply staged as its bytes.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[derive(Default)]
    struct SharedTap {
        seen: Vec<Option<Vec<u8>>>,
    }

    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    impl ReplyOut for SharedTap {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            // What was sent as a buffer of shared memory: its bytes, or `None` for a copied Put.
            if parts.key.is_some() && parts.body.bytes().is_some() {
                self.seen.push(match parts.body {
                    wz_session_core::query_sink::PartsBody::Shared(shared) => {
                        Some(shared.bytes().to_vec())
                    }
                    _ => None,
                });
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

    /// A Put reply of `len` bytes of plain payload.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    fn plain_put_reply(len: usize) -> PendingReply {
        PendingReply::Put {
            keyexpr: "a/b".to_owned(),
            payload: Outbound::Bytes(crate::bytes::Payload::Owned(vec![3u8; len])),
            encoding: None,
            attachment: None,
            timestamp: None,
            source_info: None,
            express: None,
        }
    }

    /// A reply of plain bytes from the threshold up is staged from the session's copy, as
    /// upstream's transport copies a reply; one below the threshold, one whose kind the list does
    /// not name and one for a queryable without a promotion are staged as their bytes.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    fn a_large_reply_is_copied_into_the_sessions_provider_as_the_configuration_says() {
        use wz_open_plan::session_defaults::{PromotedMessages, ShmPromotion};
        let replies = crate::shm::Promotion::ready_for_test(ShmPromotion {
            threshold: 64,
            messages: PromotedMessages::ALL,
        });
        let not_replies = crate::shm::Promotion::ready_for_test(ShmPromotion {
            threshold: 64,
            messages: PromotedMessages {
                put: true,
                query: true,
                reply: false,
            },
        });
        let qos = wz_session_core::sample::QosLevel::default();
        let mut tap = SharedTap::default();
        {
            let mut out: &mut dyn ReplyOut = &mut tap;
            flush_one(&mut out, plain_put_reply(128), qos, Some(&replies));
            flush_one(&mut out, plain_put_reply(64), qos, Some(&replies));
            flush_one(&mut out, plain_put_reply(63), qos, Some(&replies));
            flush_one(&mut out, plain_put_reply(128), qos, Some(&not_replies));
            flush_one(&mut out, plain_put_reply(128), qos, None);
        }
        assert_eq!(
            tap.seen,
            vec![Some(vec![3u8; 128]), Some(vec![3u8; 64]), None, None, None],
            "above and at the threshold copied; below it, with reply off the list and with no \
             promotion, sent as bytes"
        );
    }

    /// A queryable's marshal stages its replies by the promotion the dispatch bound to it, and
    /// an escaped copy keeps it, so that a reply made after the callback is copied too.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    fn a_queryables_marshal_copies_its_large_replies_and_its_escaped_copy_keeps_the_promotion() {
        use wz_open_plan::session_defaults::{PromotedMessages, ShmPromotion};
        let promotion = crate::shm::Promotion::ready_for_test(ShmPromotion {
            threshold: 64,
            messages: PromotedMessages::ALL,
        });
        let view = sourced(None);
        let mut marshal = lent_marshal(&view).with_promotion(Some(promotion));
        assert_eq!(marshal.push_reply(plain_put_reply(128)), Z_OK);
        let mut tap = SharedTap::default();
        marshal.flush(&mut tap);
        assert_eq!(tap.seen, vec![Some(vec![3u8; 128])]);

        let escaped = marshal
            .deep_copy_deferred(detached_keep())
            .expect("room for the copy");
        assert!(
            escaped.promotion.is_some(),
            "the escaped copy must copy its replies as the borrowed one does"
        );
    }

    /// R311y554 — `allowed_origin` reaches the declaration, on every value,
    /// and `complete` still does. Both are asserted at the ONE seam that reads
    /// them, which is why the seam exists.
    #[test]
    fn queryable_options_carry_both_complete_and_allowed_origin() {
        use wz_session_core::locality::Locality;
        // A NULL pointer is upstream's defaults, not an error.
        // SAFETY: null is the documented "use defaults" input.
        let (complete, origin) =
            unsafe { queryable_declare_params(std::ptr::null()) }.expect("the defaults");
        assert!(
            !complete,
            "z_queryable_options_default writes complete=false"
        );
        assert_eq!(
            origin,
            Locality::Any,
            "and allowed_origin = ZC_LOCALITY_ANY, which is what makes an \
             in-process z_get able to reach this session's own queryable"
        );

        for (c_value, expected) in [
            (crate::publisher::ZC_LOCALITY_ANY, Locality::Any),
            (
                crate::publisher::ZC_LOCALITY_SESSION_LOCAL,
                Locality::SessionLocal,
            ),
            (crate::publisher::ZC_LOCALITY_REMOTE, Locality::Remote),
        ] {
            for complete_in in [false, true] {
                let o = z_queryable_options_t {
                    complete: complete_in,
                    allowed_origin: c_value,
                };
                // SAFETY: a live local.
                let (complete, origin) =
                    unsafe { queryable_declare_params(&o) }.expect("a value the enum names");
                assert_eq!(complete, complete_in, "complete must not be disturbed");
                assert_eq!(
                    origin, expected,
                    "z_queryable_options_t.allowed_origin = {c_value} -> {expected:?}",
                );
            }
        }
        // An origin the enum does not name is refused, `Z_EINVAL`.
        let unnamed = z_queryable_options_t {
            complete: false,
            allowed_origin: 3,
        };
        // SAFETY: a live local.
        assert_eq!(
            unsafe { queryable_declare_params(&unnamed) }.err(),
            Some(crate::result::Z_EINVAL)
        );
    }

    /// Options defaults are what upstream's are, and `complete` starts FALSE —
    /// `z_queryable.c` sets it from its own flag immediately after, so a
    /// default of `true` would make an unflagged queryable claim completeness.
    #[test]
    fn the_queryable_options_default_is_incomplete_and_any_origin() {
        let mut opts = z_queryable_options_t {
            complete: true,
            allowed_origin: 99,
        };
        // SAFETY: `opts` is a live local.
        unsafe { z_queryable_options_default(&mut opts) };
        assert!(!opts.complete);
        assert_eq!(opts.allowed_origin, 0);
    }

    /// Every accessor answers a NULL query without dereferencing it.
    #[test]
    fn the_query_accessors_answer_null_without_dereferencing_it() {
        // SAFETY: passing NULL is exactly what these guards exist for.
        unsafe {
            assert!(z_query_keyexpr(std::ptr::null()).is_null());
            assert!(z_query_payload(std::ptr::null()).is_null());
            assert!(z_query_attachment(std::ptr::null()).is_null());
            assert!(z_query_loan(std::ptr::null()).is_null());
            assert!(!z_internal_query_check(std::ptr::null()));
            let mut params = z_view_string_t::null_value();
            z_query_parameters(std::ptr::null(), &mut params);
            assert_eq!(params.len, 0);
            assert_eq!(
                z_query_reply(
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                Z_ENULL
            );
            z_query_drop(std::ptr::null_mut());
        }
    }

    /// A reply stamped by an id of no set byte, which names no clock, is refused at the door with
    /// the one failure zenoh-c's `z_query_reply` answers
    /// (`zenoh-c/src/queryable.rs` @ `if let Err(e) = reply.wait() {`), and nothing of it is queued: no zenoh
    /// reply carries such a timestamp, whose id is a `uhlc::ID`, never zero
    /// (`commons/zenoh-codec/src/core/timestamp.rs` @ `let id = uhlc::ID::try_from(&id[..size]).map_err(|_| DidntRead)?;`).
    /// The CONTROL is the same reply under an id with one byte set. Turned red by a door, a put's
    /// or a delete's, that queues a reply whatever its timestamp names.
    #[test]
    fn a_reply_stamped_by_an_id_that_names_no_clock_is_refused_at_the_door() {
        let view = QueryRef::new(11, "demo/**", wz_session_core::sample::QosLevel::DEFAULT);
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        let key = std::ffi::CString::new("demo/a").unwrap();
        let mut ke = crate::abi::z_view_keyexpr_t::null_value();
        // SAFETY: a live local and a NUL-terminated key.
        assert_eq!(
            unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut ke, key.as_ptr()) },
            Z_OK
        );
        let mut answered = Vec::new();
        for first in [1_u8, 0] {
            let mut stamp = crate::timestamp::z_timestamp_t::from_parts(7, &[first]);
            let text = std::ffi::CString::new("stamped").unwrap();
            // SAFETY: every pointer is a live local; the payload is moved into the reply.
            let code = unsafe {
                let mut payload: crate::abi::z_owned_bytes_t = std::mem::zeroed();
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_str(&mut payload, text.as_ptr()),
                    Z_OK
                );
                let mut options: z_query_reply_options_t = std::mem::zeroed();
                z_query_reply_options_default(&mut options);
                options.timestamp = &mut stamp;
                z_query_reply(
                    marshal.as_loaned(),
                    crate::keyexpr::z_view_keyexpr_loan(&ke),
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    &mut options,
                )
            };
            answered.push((code, marshal.replies.get_mut().len()));
        }
        assert_eq!(
            answered[0],
            (Z_OK, 1),
            "CONTROL: a reply stamped by a named clock is queued"
        );
        assert_eq!(
            answered[1],
            (crate::result::Z_EGENERIC, 1),
            "a reply stamped by no clock is refused, and nothing of it is queued"
        );
        let mut stamp = crate::timestamp::z_timestamp_t::from_parts(7, &[0]);
        // SAFETY: every pointer is a live local.
        let code = unsafe {
            let mut options: z_query_reply_del_options_t = std::mem::zeroed();
            z_query_reply_del_options_default(&mut options);
            options.timestamp = &mut stamp;
            z_query_reply_del(
                marshal.as_loaned(),
                crate::keyexpr::z_view_keyexpr_loan(&ke),
                &mut options,
            )
        };
        assert_eq!(
            (code, marshal.replies.get_mut().len()),
            (crate::result::Z_EGENERIC, 1),
            "nor is a delete stamped by no clock"
        );
    }

    /// R2261 — a query whose source info is whatever the test hands it.
    ///
    /// Written here rather than reused from the pico side because the point is
    /// the SEAM: `QueryMarshal::lending` reads the record's `source_info`.
    ///
    /// Gated with the three tests below: the accessor they grade does not exist
    /// on the no-unstable arms, so neither can a fixture built to reach it.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    fn sourced(source_info: Option<&wz_session_core::sample::SourceInfo>) -> QueryRef<'_> {
        QueryRef {
            source_info: source_info.map(wz_session_core::sample::SourceInfo::view),
            ..QueryRef::new(11, "demo/**", wz_session_core::sample::QosLevel::DEFAULT)
        }
    }

    /// A reply on a key the query's key does not intersect is refused with `Z_EGENERIC`, a Put and
    /// a Del alike, as zenoh-c refuses it (`zenoh-c/src/queryable.rs` @
    /// `if let Err(e) = reply.wait() {`). Turned red by a refusal answered with another code.
    #[test]
    fn a_reply_outside_the_querys_key_is_refused_as_zenoh_c_refuses_it() {
        let view = QueryRef::new(11, "demo/**", wz_session_core::sample::QosLevel::DEFAULT);
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        let loaned = &marshal as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: `loaned` aims at a live, bound marshal on this frame; the key and the payload
        // are locals, the payload moved into the one call that consumes it.
        unsafe {
            let mut key: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_str(&mut key, c"other/thing".as_ptr()),
                Z_OK
            );
            let key = crate::keyexpr::z_view_keyexpr_loan(&key);
            let mut payload: crate::abi::z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, c"v".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply(
                    loaned,
                    key,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast(),
                    core::ptr::null_mut()
                ),
                crate::result::Z_EGENERIC,
                "a Put"
            );
            assert_eq!(
                z_query_reply_del(loaned, key, core::ptr::null_mut()),
                crate::result::Z_EGENERIC,
                "a Del"
            );
        }
    }

    /// The querier's `(zid, eid, sn)` reaches the C accessor.
    ///
    /// The three fields are asserted SEPARATELY and with distinct values: a
    /// marshal that carried the struct but converted it wrong — the zid
    /// re-padding is a real conversion, not a memcpy — would pass a test that
    /// only checked non-NULL.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_querys_source_info_reaches_the_c_accessor() {
        let source = wz_session_core::sample::SourceInfo::new(&[9u8; 16], 5, 77);
        let view = sourced(Some(&source));
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        let loaned = &marshal as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: `loaned` aims at a live, bound marshal on this frame.
        let got = unsafe { z_query_source_info(loaned) };
        assert!(
            !got.is_null(),
            "a query that carried source info must not report NULL"
        );
        // SAFETY: non-null, and it borrows the marshal above.
        let si = unsafe { &*got };
        assert_eq!(si.zid, [9u8; 16]);
        assert_eq!(si.eid, 5);
        assert_eq!(si.sn, 77);
    }

    /// A query with no source-info ext reports NULL, not a zeroed struct.
    ///
    /// Upstream returns `Option<&z_source_info_t>`, so a C program checks the
    /// pointer; a zeroed struct would read as a real querier whose zid is
    /// sixteen zero bytes.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_query_without_source_info_reports_null() {
        let view = sourced(None);
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        let loaned = &marshal as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: as above.
        assert!(unsafe { z_query_source_info(loaned) }.is_null());
    }

    /// A query whose encoding the dispatcher read where it lies, with no hint under it, reports
    /// that encoding and not the default.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_querys_encoding_read_as_parts_reaches_the_c_accessor() {
        let text_plain = wz_codecs::encoding_ids::lookup_id(b"text/plain")
            .map(|id| (id as u32) << 1)
            .expect("text/plain is in the table");
        let view = QueryRef {
            encoding: Some((text_plain | 1, Some(&b"utf8"[..]))),
            ..sourced(None)
        };
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        let loaned = &marshal as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: `loaned` aims at a live, bound marshal on this frame.
        let label = unsafe { crate::encoding::encoding_label(z_query_encoding(loaned)) };
        assert_eq!(label.as_deref(), Some("text/plain;utf8"));
    }

    /// An ESCAPED query keeps the querier's identity.
    ///
    /// ⚠ This drives the REAL `deep_copy_deferred`: a copy written by hand into a struct literal
    /// would assert what the TEST wrote rather than what the escape path does, and a
    /// `deep_copy_deferred` that set `source_info: None` would have passed it.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn an_escaped_query_keeps_its_source_info() {
        let source = wz_session_core::sample::SourceInfo::new(&[4u8; 16], 1, 2);
        let view = sourced(Some(&source));
        let borrowed = lent_marshal(&view);
        let mut escaped = borrowed
            .deep_copy_deferred(detached_keep())
            .expect("room for the copy");
        escaped.bind();
        let loaned = &escaped as *const QueryMarshal as *const z_loaned_query_t;
        // SAFETY: `loaned` aims at a live, bound marshal on this frame.
        let got = unsafe { z_query_source_info(loaned) };
        assert!(!got.is_null(), "the escaped copy must carry it too");
        // SAFETY: non-null.
        assert_eq!(unsafe { &*got }.zid, [4u8; 16]);
        assert_eq!(unsafe { &*got }.eid, 1);
        assert_eq!(unsafe { &*got }.sn, 2);
    }

    /// A query's key is lent from its marshal and its escaped copy alike, and a reply is held to
    /// it: a reply under the key is taken and one outside it refused. The CONTROL is the key the
    /// query was asked on. Turned red by the escaped copy keeping another key, or by the reply's
    /// cover read from anything but the key the marshal lends.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_querys_key_is_lent_and_held_to_by_its_marshal_and_its_escaped_copy() {
        const KEY: &str = "demo/held/**";
        let view = QueryRef::new(11, KEY, wz_session_core::sample::QosLevel::DEFAULT);
        let mut marshal = lent_marshal(&view);
        marshal.bind();
        let mut escaped = marshal
            .deep_copy_deferred(detached_keep())
            .expect("room for the copy");
        escaped.bind();
        let lent = |m: &QueryMarshal| {
            let loaned = m as *const QueryMarshal as *const z_loaned_query_t;
            // SAFETY: `loaned` aims at a live, bound marshal of the caller's frame, whose key
            // outlives the read.
            unsafe { keyexpr_str(z_query_keyexpr(loaned)) }.map(str::to_owned)
        };
        assert_eq!(lent(&marshal).as_deref(), Some(KEY), "CONTROL");
        assert_eq!(lent(&escaped).as_deref(), Some(KEY), "the escaped copy");
        let loaned = &marshal as *const QueryMarshal as *const z_loaned_query_t;
        let reply_on = |text: &core::ffi::CStr| {
            // SAFETY: `loaned` aims at the live, bound marshal above; the key is a local view.
            unsafe {
                let mut key: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    crate::keyexpr::z_view_keyexpr_from_str(&mut key, text.as_ptr()),
                    Z_OK
                );
                z_query_reply_del(
                    loaned,
                    crate::keyexpr::z_view_keyexpr_loan(&key),
                    core::ptr::null_mut(),
                )
            }
        };
        assert_eq!(reply_on(c"demo/held/a"), Z_OK, "under the key");
        assert_eq!(
            reply_on(c"demo/other"),
            crate::result::Z_EGENERIC,
            "outside the key"
        );
    }
}
