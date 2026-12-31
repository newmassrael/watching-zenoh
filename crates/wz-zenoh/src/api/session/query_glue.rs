//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one, a module of this crate's `session.rs`: the query plane of a
// session as the engine is handed it, which was this crate's `session.rs` until it was read
// apart from the engine.

//! The query plane as the engine is handed it: the options of a get and the one callback its
//! replies go to, consolidated across its legs, and the sink a queryable's queries go to, each
//! answered through the engine that keeps it, and a reply or a value sent from shared memory.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use wz_capi_port::cancellation::TokenRef;
use wz_capi_port::{
    EngineHolder, QueryRow, QueryableSink, Refusal, ReplyCallback, SessionApi, WireKey,
};
use wz_session_core::query_mode::{
    ConsolidationMode as EngineConsolidation, QueryTarget as EngineTarget,
};
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{AnswerParts, ErrParts, QueryRef, ReplyMeta, ReplyOut};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use zenoh_config::wrappers::ZenohId;
use zenoh_protocol::{
    core::{Parameters, Timestamp},
    network::request::ext::QueryTarget,
    zenoh::query::ConsolidationMode,
};
use zenoh_result::ZResult;
#[cfg(feature = "unstable")]
use {
    crate::api::{cancellation::CancellationToken, timestamp_stack::TimestampSource},
    wz_session_core::{reply_sink::ReplyArrival, ts_stack::TsStack},
    zenoh_protocol::network::timestamp_stack::interception_point,
};

use super::port_glue::{
    encoding_hint_of, encoding_of_parts, engine_locality, qos_from, qos_level_of,
    timestamp_hint_of, timestamp_of_parts, wire_key_of,
};
#[cfg(feature = "unstable")]
use super::port_glue::{engine_stack_of, protocol_stack_of, source_info_from, source_info_hint_of};
use super::{GetsOwner, LivelinessRequest, QueryRequest};
use crate::api::{
    bytes::ZBytes,
    cancellation::SyncGroupNotifier,
    encoding::Encoding,
    handlers::{Callback, Ordered},
    key_expr::KeyExpr,
    query::{Reply, ReplyError},
    queryable::{Answer, Query, QueryInner, Replier},
    sample::{peer_zid, QoS, Sample, SampleKind, TargetPeer},
    Id,
};

/// The value of a Put reply, or of an error one, the engine hands up, as [`payload_of_sample`](super::port_glue::payload_of_sample) reads a sample's:
/// the buffer of shared memory it is when the reader of this crate made it, the bytes
/// otherwise.
fn payload_of_reply(reply: &ReplyRef<'_>) -> ZBytes {
    #[cfg(all(feature = "shared-memory", wz_engine))]
    if let Some(shared) = reply
        .payload_shared
        .and_then(crate::api::shm::transport::payload_of)
    {
        return shared;
    }
    ZBytes::from(reply.payload.to_vec())
}

/// The buffer of shared memory a message whose payload is `payload` is sent from: the payload
/// itself when it is one, and otherwise, when the configuration asks for the implicit
/// optimisation of the message (`promotion`: the promoter and the kind of the message), a copy
/// in the provider of a large payload that some peer could read (`peer_shares_memory`, asked
/// only then). A payload that is a buffer goes into the handle, so that the message holds no
/// reference to it beside; the payload given back is a message sent as its bytes.
#[cfg(all(feature = "shared-memory", wz_engine))]
pub(super) fn shm_buffer_of(
    payload: ZBytes,
    #[cfg(feature = "unstable")] promotion: Option<(
        &crate::api::shm::transport::Promoter,
        zenoh_config::DataMessage,
    )>,
    peer_shares_memory: impl FnOnce() -> bool,
) -> Result<wz_session_core::extshm::ShmSendHandle, ZBytes> {
    let payload = match crate::api::shm::transport::send_handle_of(payload) {
        Ok(handle) => return Ok(handle),
        Err(payload) => payload,
    };
    #[cfg(feature = "unstable")]
    if let Some((promoter, message)) = promotion {
        if let Some(copy) = promoter.promote(message, &payload, peer_shares_memory) {
            return Ok(copy);
        }
    }
    #[cfg(not(feature = "unstable"))]
    let _ = peer_shares_memory;
    Err(payload)
}

/// The implicit optimisation of the replies of a queryable: the promoter the configuration
/// asks for, and whether some peer of the engine could read a reply in shared memory, asked
/// as each reply is made. The engine is held weakly, because the queryable lives in it.
#[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
#[derive(Clone)]
pub(super) struct ReplyPromotion {
    promoter: Arc<crate::api::shm::transport::Promoter>,
    peer_shares_memory: Arc<dyn Fn() -> bool + Send + Sync>,
}

#[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
impl ReplyPromotion {
    pub(super) fn new(
        promoter: Arc<crate::api::shm::transport::Promoter>,
        peer_shares_memory: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            promoter,
            peer_shares_memory: Arc::new(peer_shares_memory),
        }
    }

    /// The promotion of a queryable of the engine `engine` holds, which asks the engine whether
    /// some peer could read a reply in shared memory; held weakly, as the queryable lives in it.
    #[cfg(feature = "engine-coop")]
    pub(super) fn of_held<H: EngineHolder>(
        promoter: Arc<crate::api::shm::transport::Promoter>,
        engine: &H,
    ) -> Self
    where
        H::Handle: 'static,
    {
        let handle = H::downgrade(engine);
        Self::new(promoter, move || {
            H::upgrade(&handle).is_some_and(|engine| SessionApi::has_shm_peer(&*engine))
        })
    }
}

/// [`shm_buffer_of`] for a reply whose payload is `payload`, promoted as `promotion` says: the
/// buffer the reply is given to the engine with, and the payload it goes with as bytes, which is
/// empty beside a buffer.
#[cfg(all(feature = "shared-memory", wz_engine))]
fn reply_buffer(
    payload: ZBytes,
    #[cfg(feature = "unstable")] promotion: Option<&ReplyPromotion>,
) -> (Option<wz_session_core::extshm::ShmSendHandle>, ZBytes) {
    #[cfg(feature = "unstable")]
    let shares = || promotion.is_some_and(|promotion| (promotion.peer_shares_memory)());
    #[cfg(not(feature = "unstable"))]
    let shares = || false;
    match shm_buffer_of(
        payload,
        #[cfg(feature = "unstable")]
        promotion.map(|promotion| (&*promotion.promoter, zenoh_config::DataMessage::Reply)),
        shares,
    ) {
        Ok(buffer) => (Some(buffer), ZBytes::default()),
        Err(payload) => (None, payload),
    }
}

/// The value of a query the engine hands up, as [`payload_of_sample`](super::port_glue::payload_of_sample) reads a sample's: the
/// buffer of shared memory it is when the reader of this crate made it, the bytes otherwise.
fn value_of_query(query: &QueryRef<'_>) -> Option<ZBytes> {
    #[cfg(all(feature = "shared-memory", wz_engine))]
    if let Some(shared) = query
        .payload_shared
        .and_then(crate::api::shm::transport::payload_of)
    {
        return Some(shared);
    }
    query.payload.map(|payload| ZBytes::from(payload.to_vec()))
}

/// What the engine hands the queries of a queryable to: the callback, called once for each
/// query, from whichever thread the engine delivers on. The engine `engine` holds is reached
/// without being kept standing ([`EngineHolder::Handle`]), as the queryable lives in it.
///
/// The engine asks for a callback of its own for each face, so they share what the queryable
/// holds, and the notifier is let go with the last of them (and with a call that is still
/// running). A query is handed over as a `Query` that holds the engine's hold on it, so it may
/// be answered after the callback has returned, from any thread; the query is over, and its
/// final goes out, when the last copy of it is dropped. Each query names the queryable by the id
/// the engine hands with it, the one the engine declared the queryable under, as upstream's
/// dispatch sets it (`zenoh/src/api/session.rs` @ `query.eid = eid;`).
pub(super) fn queryable_sink<H: EngineHolder>(
    engine: &H,
    callback: Callback<Query>,
    notifier: Option<SyncGroupNotifier>,
    zid: ZenohId,
    #[cfg(feature = "unstable")] timestamps: Arc<TimestampSource>,
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))] promotion: Option<
        ReplyPromotion,
    >,
) -> QueryableSink
where
    H::Handle: 'static,
{
    struct Delivery<H: EngineHolder> {
        engine: H::Handle,
        ordered: Arc<Ordered<Query>>,
        zid: ZenohId,
        #[cfg(feature = "unstable")]
        timestamps: Arc<TimestampSource>,
        #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
        promotion: Option<ReplyPromotion>,
    }
    let delivery = Arc::new(Delivery::<H> {
        engine: H::downgrade(engine),
        ordered: Ordered::new(callback, notifier),
        zid,
        #[cfg(feature = "unstable")]
        timestamps,
        #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
        promotion,
    });
    QueryableSink::shared(move |view: &QueryRef<'_>, row: QueryRow, queryable: Id| {
        let answered_by = |row, kept| AnsweredQuery::<H> {
            engine: delivery.engine.clone(),
            row,
            kept,
            key: view.keyexpr.into(),
        };
        // A closed or gone session keeps nothing, and a reply on it would send nothing.
        let answered = match H::upgrade(&delivery.engine)
            .map_or(Err(Refusal::Closed), |engine| engine.keep_query(row))
        {
            Ok(kept) => kept.map(|row| answered_by(row, true)),
            Err(Refusal::Closed) => None,
            // The callback's own call holds the query yet, so a reply made in it goes out; one made
            // once nothing holds the query is refused to its maker by the engine.
            Err(refusal) => {
                tracing::error!(
                    "a query on {} could not be kept past its callback: {refusal}",
                    view.keyexpr
                );
                Some(answered_by(row, false))
            }
        };
        match query_of(
            view,
            answered,
            delivery.zid,
            queryable,
            #[cfg(feature = "unstable")]
            &delivery.timestamps,
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            delivery.promotion.clone(),
        ) {
            Ok(query) => delivery.ordered.deliver(query),
            Err(error) => tracing::error!("a query could not be delivered: {error}"),
        }
    })
}

/// A query answered by the row its engine names it by: replies go out through the engine, and the
/// keep of the query, where the engine gave one, is released when its last copy is dropped, which
/// is when its final goes out. The engine is held weakly, since it holds the queryable whose sink
/// made this.
struct AnsweredQuery<H: EngineHolder> {
    engine: H::Handle,
    row: QueryRow,
    /// Whether the engine keeps the query for this one: not where its row counts no more keeps.
    kept: bool,
    /// The query's key, which the engine reads each reply under: an engine that keeps a query
    /// by row keeps no key of it.
    key: Box<str>,
}

impl<H: EngineHolder> AnsweredQuery<H> {
    /// Answer the query with what `answer` writes; one of an engine that has gone is answered
    /// with nothing.
    fn reply(&self, answer: &mut dyn FnMut(&mut dyn ReplyOut)) {
        if let Some(engine) = H::upgrade(&self.engine) {
            // An engine that finds no query by the row refuses each answer to its writer.
            let _ = wz_capi_port::answer_query(&*engine, self.row, &self.key, answer);
        }
    }
}

impl<H: EngineHolder> Drop for AnsweredQuery<H> {
    fn drop(&mut self) {
        if !self.kept {
            return;
        }
        if let Some(engine) = H::upgrade(&self.engine) {
            engine.release_query(self.row);
        }
    }
}

/// The query the engine's view of a request is, answered through `answered` (none for a query of a
/// closed session, which answers nothing), its large replies copied into shared memory as
/// `promotion` says.
fn query_of<H: EngineHolder>(
    query: &QueryRef<'_>,
    answered: Option<AnsweredQuery<H>>,
    zid: ZenohId,
    eid: Id,
    #[cfg(feature = "unstable")] timestamps: &Arc<TimestampSource>,
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))] promotion: Option<
        ReplyPromotion,
    >,
) -> ZResult<Query>
where
    H::Handle: 'static,
{
    // A reply to a query of the session itself crosses no link, and nothing is copied for it.
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
    let promotion = promotion.filter(|_| !query.is_local);
    let key_expr = KeyExpr::try_from(query.keyexpr.to_owned())?;
    let parameters = Parameters::from(
        query
            .parameters
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default(),
    );
    let value = value_of_query(query).map(|payload| (payload, encoding_of_parts(query.encoding)));
    let attachment = query.attachment.map(|bytes| ZBytes::from(bytes.to_vec()));
    // The stack the query arrives with: what the nodes it crossed recorded on it, and what
    // this node records on receiving it (its routing first, when the query came in over a
    // link). Every reply starts from it.
    #[cfg(feature = "unstable")]
    let wire_query = !query.is_local;
    #[cfg(feature = "unstable")]
    let received = query.ts_stack.map(|stack| {
        let mut stack = protocol_stack_of(stack);
        if wire_query {
            timestamps.record(&mut stack, interception_point::ROUTE);
        }
        timestamps.record(&mut stack, interception_point::RECEIVE);
        stack
    });
    #[cfg(feature = "unstable")]
    let timestamp_stack = received
        .as_ref()
        .and_then(|stack| crate::api::timestamp_stack::TimestampStack::try_from(stack).ok());
    #[cfg(feature = "unstable")]
    let reply_timestamps = Arc::clone(timestamps);
    let replier: Replier = Box::new(move |answer| {
        let Some(answered) = &answered else {
            return Ok(());
        };
        // A reply starts from the stack of its query and records its send, and its routing
        // when it goes out over a link, at the time it is made.
        #[cfg(feature = "unstable")]
        let reply_stack = received.as_ref().map(|base| {
            let mut stack = base.clone();
            reply_timestamps.record(&mut stack, interception_point::SEND);
            if wire_query {
                reply_timestamps.record(&mut stack, interception_point::ROUTE);
            }
            engine_stack_of(&stack)
        });
        let mut outcome = Ok(());
        // Written once, by value: a buffer of shared memory it holds is the engine's to give on.
        let mut answer = Some(answer);
        answered.reply(&mut |out: &mut dyn ReplyOut| {
            let Some(answer) = answer.take() else {
                return;
            };
            outcome = write_answer(
                out,
                answer,
                zid,
                eid,
                #[cfg(feature = "unstable")]
                reply_stack.as_ref(),
                #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
                promotion.as_ref(),
            );
        });
        outcome
    });
    Ok(Query {
        inner: Arc::new(QueryInner {
            key_expr: key_expr.into_owned(),
            parameters: parameters.into_owned(),
            qos: qos_from(query.qos),
            #[cfg(feature = "unstable")]
            source_info: query.source_info.and_then(source_info_from),
            #[cfg(feature = "unstable")]
            timestamp_stack,
            replier,
        }),
        value,
        attachment,
    })
}

/// Write what `answer` says into the engine's responder of a query, as the queryable `eid` of
/// the session `zid`, a large reply copied into shared memory as `promotion` says.
fn write_answer(
    out: &mut dyn ReplyOut,
    answer: Answer,
    zid: ZenohId,
    eid: Id,
    #[cfg(feature = "unstable")] stack: Option<&TsStack>,
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))] promotion: Option<
        &ReplyPromotion,
    >,
) -> ZResult<()> {
    let zid = zenoh_protocol::core::ZenohIdProto::from(zid);
    out.with_responder(&zid.to_le_bytes()[..zid.size()], eid);
    // The reply goes out with the timestamp stack it was given, when its query was
    // instrumented.
    #[cfg(feature = "unstable")]
    if let Some(stack) = stack {
        out.with_ts_stack(stack);
    }
    match answer {
        Answer::Err { payload, encoding } => {
            // An error whose payload is a buffer of shared memory is given as the buffer too, which a
            // getter of this session is handed; a link is sent its bytes, as upstream's is.
            #[cfg(all(feature = "shared-memory", wz_engine))]
            let (buffer, payload) = reply_buffer(
                payload,
                #[cfg(feature = "unstable")]
                None,
            );
            let hint = encoding_hint_of(&encoding);
            let bytes = payload.to_bytes();
            let parts = ErrParts::new(
                hint.as_ref().map(|hint| hint.packed_id >> 1),
                hint.as_ref().and_then(|hint| hint.schema.as_deref()),
                &bytes,
            );
            #[cfg(all(feature = "shared-memory", wz_engine))]
            let sent = match buffer {
                Some(buffer) => out.send_buffer((&parts).into(), buffer),
                None => out.send_err(parts),
            };
            #[cfg(not(all(feature = "shared-memory", wz_engine)))]
            let sent = out.send_err(parts);
            sent.map_err(|refusal| {
                zerror!(refusal => "the error reply was refused: {refusal}").into()
            })
        }
        Answer::Sample(mut sample) => {
            let payload = std::mem::take(&mut sample.payload);
            // A reply whose payload is a buffer of shared memory is given as the buffer, as a put of
            // one is published: its descriptor goes to a querier whose link negotiated shared memory,
            // its bytes to any other, and a getter of this session is handed the buffer, which no one
            // here holds beside it, as upstream moves the sample. A large one the configuration asks to
            // be optimised goes as a copy in the provider.
            #[cfg(all(feature = "shared-memory", wz_engine))]
            let (buffer, payload) = match sample.kind {
                SampleKind::Put => reply_buffer(
                    payload,
                    #[cfg(feature = "unstable")]
                    promotion,
                ),
                SampleKind::Delete => (None, payload),
            };
            let hint = encoding_hint_of(&sample.encoding);
            let timestamp = sample.timestamp.as_ref().map(timestamp_hint_of);
            #[cfg(feature = "unstable")]
            let source_info = sample.source_info.as_ref().map(source_info_hint_of);
            #[cfg(not(feature = "unstable"))]
            let source_info = None;
            let attachment = sample.attachment.as_ref().map(|bytes| bytes.to_bytes());
            let meta = ReplyMeta::new()
                .with_encoding(hint.as_ref().map(|hint| hint.view()))
                .with_timestamp(timestamp.as_ref())
                .with_source_info(source_info.as_ref())
                .with_attachment(attachment.as_deref())
                .with_qos(Some(qos_level_of(sample.qos)));
            let key = sample.key_expr.as_str();
            let bytes = payload.to_bytes();
            let parts = match sample.kind {
                SampleKind::Put => AnswerParts::keyed_meta(key, &bytes, meta),
                SampleKind::Delete => AnswerParts::keyed_del_meta(key, meta),
            }
            .of_program();
            #[cfg(all(feature = "shared-memory", wz_engine))]
            let sent = match buffer {
                Some(buffer) => out.send_buffer((&parts).into(), buffer),
                None => out.send(parts),
            };
            #[cfg(not(all(feature = "shared-memory", wz_engine)))]
            let sent = out.send(parts);
            // The refusal is the error's source, so a caller that answers through a sink of the engine's
            // (a storage hosted on this session) hands its kernel the refusal and not a text.
            sent.map_err(|refusal| {
                zerror!(refusal => "the reply to {key} was refused: {refusal}").into()
            })
        }
    }
}

/// Ask the query `request` says of `engine`, handing each reply to its callback.
///
/// The engine is handed the query's one callback, which every leg of it (one to each peer it
/// reaches and one to the queryables of the session) hands its replies to: the engine drops it
/// once the query is over, and that is what ends the channel of a handler. A query that no leg
/// was issued for, or that the engine refused, ends at once.
pub(super) fn ask(engine: &wz_capi_port::PortEngine, request: QueryRequest<'_>) -> ZResult<()> {
    let Asked {
        key,
        wire,
        options,
        #[cfg(all(feature = "shared-memory", wz_engine))]
        shm_value,
        callback,
        query_token,
        owner,
        consolidation,
    } = asked_of(
        request,
        #[cfg(all(feature = "shared-memory", wz_engine))]
        || engine.has_shm_peer(),
    )?;
    let reply = reply_callback(callback, consolidation);
    // Asked for its owner, the session or the querier, whose end ends it by its row.
    let query = wz_session_core::query_parts::QueryAsk {
        owner: Some(owner),
        ..options.ask()
    };
    let token = query_token;
    // A value that is a buffer of shared memory is asked with as the buffer, as a put of one
    // is published.
    #[cfg(all(feature = "shared-memory", wz_engine))]
    let issued = match shm_value {
        Some(value) => engine.get_shm_on_wire(key, &wire, &query, value, token, reply),
        None => engine.issue_get(
            &wz_capi_port::GetOrder::plain(key, &wire, wz_capi_port::GetOf::Query(query)),
            token,
            reply,
        ),
    };
    #[cfg(not(all(feature = "shared-memory", wz_engine)))]
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(key, &wire, wz_capi_port::GetOf::Query(query)),
        token,
        reply,
    );
    issued
        .map(|_| ())
        .map_err(|refused| zerror!("the engine refused the query: {refused}").into())
}

/// What issues the legs of a liveliness query: the key, the key as the wire names it, the
/// timeout in milliseconds, the token that cancels the legs, and the query's one callback.
/// The number of legs issued, or `None` from an engine that asks no liveliness queries.
pub(super) type IssueLiveliness<'a> = dyn FnOnce(
        &str,
        &WireKey,
        u32,
        Option<wz_capi_port::cancellation::TokenRef>,
        ReplyCallback,
    ) -> Result<usize, wz_capi_port::Refusal>
    + 'a;

/// Ask the liveliness query `request` says through `issue`, handing each token that is alive
/// to its callback as a reply, as [`ask`] does for a query. `issue` is the engine's own door:
/// the router node's, which reads no set of links, or the one of an engine that does.
pub(super) fn ask_liveliness(
    request: LivelinessRequest<'_>,
    issue: Box<IssueLiveliness<'_>>,
) -> ZResult<()> {
    let LivelinessRequest {
        key,
        scope,
        suffix,
        timeout,
        links: _,
        callback,
        #[cfg(feature = "unstable")]
        cancellation_token,
        notifier,
    } = request;
    let mut callback = callback;
    #[cfg(feature = "unstable")]
    let query_token = tie_to_end(cancellation_token, notifier, &mut callback)?;
    #[cfg(not(feature = "unstable"))]
    let query_token = tie_to_end(notifier, &mut callback);
    let wire = wire_key_of(scope, suffix);
    // As for a query, `0` is the default timeout of the engine and a timeout of nothing is an
    // instant one.
    let timeout_ms = u32::try_from(timeout.as_millis().max(1)).unwrap_or(u32::MAX);
    let reply = reply_callback(callback, ConsolidationMode::None);
    issue(key, &wire, timeout_ms, query_token, reply)
        .map(|_| ())
        .map_err(|refused| zerror!("the engine refused the liveliness query: {refused}").into())
}

/// What a query asks of an engine, in the engine's own types: the key, how the wire names
/// it, the options of the query, the callback its replies go to, what stops it, and how
/// its replies are consolidated across the legs.
pub(super) struct Asked<'a> {
    pub(super) key: &'a str,
    pub(super) wire: WireKey,
    pub(super) options: QueryOptions,
    /// The buffer of shared memory the value is, when it is one: the engine sends its
    /// descriptor to a peer that negotiated shared memory, as a put's is sent, and the bytes
    /// in `options` to any other.
    #[cfg(all(feature = "shared-memory", wz_engine))]
    pub(super) shm_value: Option<wz_session_core::extshm::ShmSendHandle>,
    pub(super) callback: Callback<Reply>,
    /// The query's own token, which the cancellation token it was made with cancels.
    pub(super) query_token: Option<TokenRef>,
    pub(super) owner: GetsOwner,
    pub(super) consolidation: ConsolidationMode,
}

/// `options` addressed to the node `peer` names, or as they are when it names none: the
/// engine takes the identity as the bytes the node's link handshake gave it.
pub(super) fn with_peer(options: QueryOptions, peer: TargetPeer) -> QueryOptions {
    match peer {
        Some(zid) => options.with_target_peer(peer_zid(zid)),
        None => options,
    }
}

/// Read the query `request` says into what an engine is asked. `peer_shares_memory` says
/// whether some peer of the engine could read a value in shared memory, which decides
/// whether a large value is copied into the provider for the links.
pub(super) fn asked_of(
    request: QueryRequest<'_>,
    #[cfg(all(feature = "shared-memory", wz_engine))] peer_shares_memory: impl FnOnce() -> bool,
) -> ZResult<Asked<'_>> {
    let QueryRequest {
        key,
        scope,
        suffix,
        parameters,
        target,
        consolidation,
        qos,
        destination,
        links,
        peer,
        timeout,
        value,
        attachment,
        #[cfg(feature = "unstable")]
        source_info,
        #[cfg(feature = "unstable")]
        ts_stack,
        #[cfg(feature = "unstable")]
        wire_ts_stack,
        #[cfg(feature = "unstable")]
        timestamps,
        callback,
        #[cfg(feature = "unstable")]
        cancellation_token,
        owner,
        querier_notifier,
        #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
        shm_promoter,
    } = request;
    // What must know when the query is over is told by its callback, when it is dropped: the
    // token the query was made with, and the querier whose undeclaration may wait on it.
    let mut callback = callback;
    #[cfg(feature = "unstable")]
    let query_token = tie_to_end(cancellation_token, querier_notifier, &mut callback)?;
    #[cfg(not(feature = "unstable"))]
    let query_token = tie_to_end(querier_notifier, &mut callback);
    let wire = wire_key_of(scope, suffix);
    let mut options = QueryOptions::get()
        .with_allowed_destination(engine_locality(destination))
        .with_links(links)
        .with_consolidation(match consolidation {
            ConsolidationMode::None => EngineConsolidation::None,
            ConsolidationMode::Monotonic => EngineConsolidation::Monotonic,
            // The session resolves `Auto` before it asks.
            ConsolidationMode::Latest | ConsolidationMode::Auto => EngineConsolidation::Latest,
        })
        .with_qos(qos_level_of(qos))
        // A timeout of nothing is an instant one upstream, and `0` for the engine is the
        // default timeout: the shortest the engine can be told is a millisecond.
        .with_timeout_ms(u32::try_from(timeout.as_millis().max(1)).unwrap_or(u32::MAX));
    match target {
        QueryTarget::BestMatching => {}
        QueryTarget::All => options = options.with_target(EngineTarget::All),
        QueryTarget::AllComplete => options = options.with_target(EngineTarget::AllComplete),
    }
    options = with_peer(options, peer);
    if !parameters.is_empty() {
        options = options.with_parameters(parameters.as_bytes().to_vec());
    }
    if let Some((payload, encoding)) = &value {
        options = options.with_payload(payload.to_bytes().into_owned());
        if let Some(hint) = encoding_hint_of(encoding) {
            options = options.with_encoding(hint);
        }
    }
    if let Some(attachment) = &attachment {
        options = options.with_attachment(attachment.to_bytes().into_owned());
    }
    #[cfg(feature = "unstable")]
    if let Some(info) = &source_info {
        options = options.with_source_info(source_info_hint_of(info));
    }
    #[cfg(feature = "unstable")]
    if ts_stack.is_some() {
        options = options
            .with_ts_stack(
                ts_stack.as_ref().map(engine_stack_of),
                wire_ts_stack.as_ref().map(engine_stack_of),
            )
            // The node records on a reply when it arrives, ahead of the consolidation that
            // may hold it until the query is final: its routing first, when the reply came
            // in over a link, then its receive.
            .with_reply_arrival(ReplyArrival::new(move |stack, routed| {
                let mut arrived = protocol_stack_of(stack);
                if routed {
                    timestamps.record(&mut arrived, interception_point::ROUTE);
                }
                timestamps.record(&mut arrived, interception_point::RECEIVE);
                *stack = engine_stack_of(&arrived);
            }));
    }
    // A value that is a buffer of shared memory goes as the buffer, and a large one the
    // configuration asks to be optimised goes from a copy in the provider, whose bytes a
    // queryable of the session itself is handed.
    #[cfg(all(feature = "shared-memory", wz_engine))]
    let shm_value = value.and_then(|(payload, _)| {
        shm_buffer_of(
            payload,
            #[cfg(feature = "unstable")]
            shm_promoter.map(|promoter| (promoter, zenoh_config::DataMessage::Query)),
            peer_shares_memory,
        )
        .ok()
    });
    Ok(Asked {
        key,
        wire,
        options,
        #[cfg(all(feature = "shared-memory", wz_engine))]
        shm_value,
        callback,
        query_token,
        owner,
        consolidation,
    })
}

/// The one callback of a query: it holds what the query delivers through (its callback,
/// ordered and consolidated), and its drop at the query's end is what ends the channel of a
/// handler.
pub(super) fn reply_callback(
    callback: Callback<Reply>,
    consolidation: ConsolidationMode,
) -> ReplyCallback {
    let delivery = ReplyDelivery {
        ordered: Ordered::new(callback, None),
        consolidator: Consolidator::new(consolidation),
    };
    ReplyCallback::shared(move |view: &ReplyRef<'_>| match reply_of(view) {
        Ok(reply) => {
            #[cfg(all(feature = "shared-memory", wz_engine))]
            if let (true, Some(payload)) = (view.last_call, view.payload_shared) {
                // SAFETY: the engine says this call is the last that reads the payload, and `view`
                // is read no more here.
                unsafe { crate::api::shm::transport::let_go(payload) };
            }
            delivery.deliver(reply);
        }
        Err(error) => tracing::error!("a reply could not be delivered: {error}"),
    })
}

/// What the legs of a query are handed their replies to.
struct ReplyDelivery {
    ordered: Arc<Ordered<Reply>>,
    /// What the replies of every leg are consolidated by, when the query asks for it.
    consolidator: Option<Consolidator>,
}

impl ReplyDelivery {
    /// Hand on what the consolidation of the query lets through of `reply`.
    fn deliver(&self, reply: Reply) {
        let Some(consolidator) = &self.consolidator else {
            self.ordered.deliver(reply);
            return;
        };
        // The replies a `Latest` query holds come before the timeout that ends it, as upstream
        // calls them: data first, then the reason the stream stopped.
        if is_timeout(&reply) {
            self.release();
        }
        if let Some(reply) = consolidator.admit(reply) {
            self.ordered.deliver(reply);
        }
    }

    /// Hand on the replies a `Latest` query holds.
    fn release(&self) {
        if let Some(consolidator) = &self.consolidator {
            for held in consolidator.release() {
                self.ordered.deliver(held);
            }
        }
    }
}

/// The last leg's end is the end of the query: the replies that a `Latest` query held are its
/// result.
impl Drop for ReplyDelivery {
    fn drop(&mut self) {
        self.release();
    }
}

/// Whether `reply` is the one that ends a query by its timeout.
fn is_timeout(reply: &Reply) -> bool {
    reply.result.as_ref().err().is_some_and(|error| {
        error.encoding() == &Encoding::ZENOH_STRING
            && error
                .payload()
                .try_to_string()
                .is_ok_and(|text| text == "Timeout")
    })
}

/// What upstream's session does with the replies of a query across every peer that answers: one
/// leg of the engine consolidates the replies of its own face, and these are the replies of all
/// of them, so the consolidation is done here once more, over what the legs hand on. `Latest`
/// holds the most recent reply of each key and hands them on when the query ends; `Monotonic`
/// hands on a reply when it is at least as recent as the last one of its key.
struct Consolidator {
    mode: ConsolidationMode,
    last: Mutex<BTreeMap<String, LastReply>>,
}

/// What a query knows of the last reply of a key.
struct LastReply {
    timestamp: Option<Timestamp>,
    /// The reply itself, when `Latest` holds it for the end of the query.
    held: Option<Reply>,
}

impl Consolidator {
    fn new(mode: ConsolidationMode) -> Option<Self> {
        matches!(
            mode,
            ConsolidationMode::Monotonic | ConsolidationMode::Latest | ConsolidationMode::Auto
        )
        .then(|| Self {
            mode,
            last: Mutex::new(BTreeMap::new()),
        })
    }

    fn last(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, LastReply>> {
        self.last
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The reply to hand on at once, if any: an error always, a sample when `Monotonic` finds
    /// it at least as recent as its key's last, and none when `Latest` keeps it.
    fn admit(&self, reply: Reply) -> Option<Reply> {
        let Ok(sample) = &reply.result else {
            return Some(reply);
        };
        let key = sample.key_expr.as_str().to_owned();
        let timestamp = sample.timestamp;
        let latest = self.mode != ConsolidationMode::Monotonic;
        let mut last = self.last();
        if last
            .get(&key)
            .is_some_and(|last| timestamp < last.timestamp)
        {
            return None;
        }
        if latest {
            last.insert(
                key,
                LastReply {
                    timestamp,
                    held: Some(reply),
                },
            );
            None
        } else {
            last.insert(
                key,
                LastReply {
                    timestamp,
                    held: None,
                },
            );
            Some(reply)
        }
    }

    /// The replies a `Latest` query holds, which it no longer does.
    fn release(&self) -> Vec<Reply> {
        std::mem::take(&mut *self.last())
            .into_values()
            .filter_map(|last| last.held)
            .collect()
    }
}

/// Have the callback of the query tell, when it is dropped with the last leg, whoever waits on
/// its end: the `token` it was made with, and the querier that asks it, through `notifier`.
/// The query is tied to `token` through a token of the engine's of its own, which it is to be
/// asked under and which is answered here: `token`'s cancel cancels it, ending every leg
/// (`token`'s wait for the query is the notifier's, let go of with the callback); a token
/// that was cancelled refuses the query. A query of no token is asked under none.
#[cfg(feature = "unstable")]
pub(super) fn tie_to_end(
    token: Option<CancellationToken>,
    notifier: Option<SyncGroupNotifier>,
    callback: &mut Callback<Reply>,
) -> ZResult<Option<TokenRef>> {
    let Some(token) = token else {
        return Ok(tie_to_end_of_none(notifier, callback));
    };
    if let Some(token_notifier) = token.notifier() {
        let query_token = wz_capi_port::cancellation::CancellationToken::new()
            .map_err(|_| zerror!("no token could be made for the query"))?;
        let on_cancel = {
            let query_token = query_token.clone();
            move || {
                query_token.cancel_without_waiting();
                Ok(())
            }
        };
        if let Ok(handler_id) = token.add_on_cancel_handler(on_cancel) {
            callback.set_on_drop(move || {
                token.remove_on_cancel_handler(handler_id);
                drop(token_notifier);
                drop(notifier);
            });
            return Ok(Some(TokenRef::shared(query_token)));
        }
    }
    bail!("Query was cancelled")
}

/// [`tie_to_end`] of a build with no cancellation token: the querier's notifier alone.
#[cfg(not(feature = "unstable"))]
pub(super) fn tie_to_end(
    notifier: Option<SyncGroupNotifier>,
    callback: &mut Callback<Reply>,
) -> Option<TokenRef> {
    tie_to_end_of_none(notifier, callback)
}

/// A query of no token: its callback lets go of `notifier`, and it is asked under no token.
fn tie_to_end_of_none(
    notifier: Option<SyncGroupNotifier>,
    callback: &mut Callback<Reply>,
) -> Option<TokenRef> {
    if let Some(notifier) = notifier {
        callback.set_on_drop(move || drop(notifier));
    }
    None
}

/// The reply the engine's view of a response is.
///
/// As with a sample, the payload is copied out of the frame. The qualities a response does
/// not carry read as upstream reads them: the default quality of service, and no timestamp.
pub(super) fn reply_of(view: &ReplyRef<'_>) -> ZResult<Reply> {
    let reply = *view;
    // The stack of the response as the application is given it: what the nodes it crossed
    // recorded, and what this node recorded when the response arrived (the query's
    // `ReplyArrival` did, ahead of any consolidation).
    #[cfg(feature = "unstable")]
    let timestamp_stack = reply.ts_stack.and_then(|stack| {
        crate::api::timestamp_stack::TimestampStack::try_from(&protocol_stack_of(stack)).ok()
    });
    let reply_encoding = reply.encoding.map(|(packed_id, schema)| {
        (
            packed_id,
            schema.map(wz_session_core::byte_run::ReplyRun::as_put),
        )
    });
    let result = match reply.kind {
        ReplyKind::Err => {
            #[allow(unused_mut)] // only an instrumented reply sets the stack
            let mut error =
                ReplyError::new(payload_of_reply(&reply), encoding_of_parts(reply_encoding));
            #[cfg(feature = "unstable")]
            {
                error.timestamp_stack = timestamp_stack;
            }
            Err(error)
        }
        kind => Ok(Sample {
            key_expr: KeyExpr::try_from(reply.keyexpr.to_owned())?,
            payload: payload_of_reply(&reply),
            kind: match kind {
                ReplyKind::Del => SampleKind::Delete,
                _ => SampleKind::Put,
            },
            encoding: encoding_of_parts(reply_encoding),
            timestamp: reply
                .timestamp
                .and_then(|stamp| timestamp_of_parts(stamp.time, stamp.zid)),
            qos: reply.qos.map_or_else(QoS::default, qos_from),
            #[cfg(feature = "unstable")]
            reliability: zenoh_protocol::core::Reliability::Reliable,
            #[cfg(feature = "unstable")]
            source_info: reply.source_info.and_then(source_info_from),
            attachment: reply.attachment.map(|bytes| ZBytes::from(bytes.to_vec())),
            #[cfg(feature = "unstable")]
            timestamp_stack,
        }),
    };
    Ok(Reply {
        result,
        #[cfg(feature = "unstable")]
        replier_id: reply.responder.and_then(|(zid, eid)| {
            let zid = zenoh_protocol::core::ZenohIdProto::try_from(zid).ok()?;
            Some(zenoh_protocol::core::EntityGlobalIdProto { zid, eid })
        }),
    })
}

#[cfg(test)]
mod answer_tests {
    use wz_session_core::query_sink::ReplyError as Refused;

    use super::*;
    use crate::api::builders::sample::SampleBuilder;

    /// A responder that answers every answer it is handed with `told`.
    struct Telling {
        told: Result<(), Refused>,
        handed: usize,
    }

    impl ReplyOut for Telling {
        fn send(&mut self, _: AnswerParts<'_>) -> Result<(), Refused> {
            self.handed += 1;
            self.told
        }

        fn send_err(&mut self, _: ErrParts<'_>) -> Result<(), Refused> {
            self.handed += 1;
            self.told
        }

        fn with_responder(&mut self, _: &[u8], _: Id) {}

        fn clear_responder(&mut self) {}

        fn responder(&self) -> Option<(&[u8], Id)> {
            None
        }
    }

    /// What the maker of `answer` is told where the engine answers `told`.
    fn answered(answer: Answer, told: Result<(), Refused>) -> ZResult<()> {
        let mut out = Telling { told, handed: 0 };
        let went = write_answer(
            &mut out,
            answer,
            ZenohId::default(),
            1,
            #[cfg(feature = "unstable")]
            None,
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            None,
        );
        assert_eq!(out.handed, 1, "the engine was handed the answer");
        went
    }

    /// An answer of either kind the engine refuses is an error to the one who made it, the refusal
    /// its source: a queryable whose error reply never left knows its requester was not told.
    /// CONTROL: the same answers taken. Turned red by an error reply whose refusal is dropped.
    #[test]
    fn an_answer_the_engine_refuses_is_an_error_to_its_maker() {
        let sample = SampleBuilder::put(KeyExpr::try_from("demo/a").expect("a key"), "body");
        let sample: Sample = sample.into();
        let of_each_kind = || {
            let error = Answer::Err {
                payload: ZBytes::from("why"),
                encoding: Encoding::default(),
            };
            [Answer::Sample(sample.clone()), error]
        };
        for (taken, refused) in of_each_kind().into_iter().zip(of_each_kind()) {
            assert!(answered(taken, Ok(())).is_ok(), "CONTROL");
            let refused = answered(refused, Err(Refused::NoRoom)).expect_err("refused");
            let source = refused.source().map(ToString::to_string);
            assert_eq!(source, Some(Refused::NoRoom.to_string()));
        }
    }
}

#[cfg(all(test, feature = "shared-memory"))]
mod last_call_tests {
    use wz_session_core::link::RxBytes;

    use super::*;

    /// A reply whose bytes the engine reads no more leaves them to whoever else holds them, and lets
    /// go of nothing in a storage that is no buffer of shared memory; the program is told it once.
    /// Turned red by a let-go that takes any storage for a buffer.
    #[test]
    fn the_last_call_of_a_reply_lets_go_of_no_storage_but_a_buffer() {
        for held_elsewhere in [true, false] {
            let told = Arc::new(Mutex::new(Vec::new()));
            let heard = told.clone();
            let callback = Callback::from(move |reply: Reply| {
                let sample = reply.into_result().expect("a sample");
                heard
                    .lock()
                    .expect("a test's lock")
                    .push(sample.payload().to_bytes().into_owned());
            });
            let callback = reply_callback(callback, ConsolidationMode::None);
            let bytes = RxBytes::shared(Arc::new(b"_body".to_vec()), 1..5).expect("a range of it");
            let other = held_elsewhere.then(|| bytes.clone());
            let reply = ReplyRef {
                payload_shared: Some(&bytes),
                last_call: true,
                ..ReplyRef::new(7, "demo/a", ReplyKind::Put, bytes.as_slice())
            };
            callback.call(&reply);
            assert_eq!(*told.lock().expect("a test's lock"), [b"body"]);
            assert_eq!(bytes.as_slice(), b"body");
            assert!(other.is_none_or(|other| other.as_slice() == b"body"));
        }
    }
}

#[cfg(test)]
mod consolidation_tests {
    use zenoh_protocol::core::{ZenohIdProto, NTP64};

    use super::*;
    use crate::api::builders::sample::SampleBuilder;

    fn reply(key: &'static str, payload: &str, time: Option<u64>) -> Reply {
        let id = ZenohIdProto::try_from([1u8].as_slice()).expect("an id");
        let sample = SampleBuilder::put(KeyExpr::try_from(key).expect("a key"), payload)
            .timestamp(time.map(|time| Timestamp::new(NTP64(time), id.into())));
        Reply {
            result: Ok(sample.into()),
            #[cfg(feature = "unstable")]
            replier_id: None,
        }
    }

    fn payload_of(reply: &Reply) -> String {
        reply
            .result()
            .expect("a sample")
            .payload()
            .try_to_string()
            .expect("a text")
            .into_owned()
    }

    #[test]
    fn latest_holds_the_most_recent_reply_of_each_key_until_the_end() {
        let consolidator = Consolidator::new(ConsolidationMode::Latest).expect("consolidates");
        assert!(consolidator.admit(reply("a", "old", Some(1))).is_none());
        assert!(consolidator.admit(reply("a", "new", Some(2))).is_none());
        assert!(consolidator.admit(reply("a", "stale", Some(1))).is_none());
        assert!(consolidator.admit(reply("b", "only", None)).is_none());
        let released: Vec<String> = consolidator.release().iter().map(payload_of).collect();
        assert_eq!(released, ["new", "only"]);
        assert!(consolidator.release().is_empty(), "released once");
    }

    #[test]
    fn replies_without_a_timestamp_tie_and_the_later_one_is_kept() {
        let consolidator = Consolidator::new(ConsolidationMode::Auto).expect("consolidates");
        assert!(consolidator.admit(reply("a", "first", None)).is_none());
        assert!(consolidator.admit(reply("a", "second", None)).is_none());
        let released: Vec<String> = consolidator.release().iter().map(payload_of).collect();
        assert_eq!(released, ["second"]);
    }

    #[test]
    fn monotonic_hands_on_a_reply_at_least_as_recent_as_the_last_of_its_key() {
        let consolidator = Consolidator::new(ConsolidationMode::Monotonic).expect("consolidates");
        let told = |reply| consolidator.admit(reply).map(|reply| payload_of(&reply));
        assert_eq!(told(reply("a", "one", Some(2))), Some("one".to_owned()));
        assert_eq!(told(reply("a", "stale", Some(1))), None);
        assert_eq!(told(reply("a", "same", Some(2))), Some("same".to_owned()));
        assert_eq!(told(reply("b", "other", Some(1))), Some("other".to_owned()));
        assert!(consolidator.release().is_empty(), "monotonic holds nothing");
    }

    #[test]
    fn a_query_that_asks_for_none_consolidates_nothing() {
        assert!(Consolidator::new(ConsolidationMode::None).is_none());
    }
}
