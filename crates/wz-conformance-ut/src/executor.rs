// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The upper tester's half of the test management protocol: the answer to each message of the
//! lower tester, and the indication of each thing the implementation was seen to do.
//!
//! [`Executor`] holds the rules every upper tester keeps (the hello, the sequence numbers, the
//! handles, the reset and the compound procedures) and leaves to an [`Adapter`] only the calls of
//! one API family. An adapter is given entities by the executor and never sees a handle it did not
//! make an entity for: a handle of another kind, or of no entity, is answered `unknown-handle`
//! before the adapter is asked. A request the adapter does not implement is answered
//! `unsupported`.
//!
//! The executor holds the protocol's messages on the heap, so that a message is the size of what
//! it carries and not of its bounds; [`read`] and [`write()`] turn one frame into a message and
//! back through the generated codecs ([`crate::tmp`]), and the channel and its framing are the
//! caller's.

use core::fmt::Write as _;

use alloc::vec::Vec;

use sce_forge_runtime::cbor;
use sce_forge_runtime::codec::{CodecError, SceCursor};
use sce_forge_runtime::portable::{Heap, SceBytes, SceString};

use crate::handle::Handles;
use crate::sequence::{Admission, Sequencer};
use crate::tmp::tmp_compound::TmpCompound;
use crate::tmp::tmp_ind_query::TmpIndQueryPayload;
use crate::tmp::tmp_ind_reply::TmpIndReplyPayload;
use crate::tmp::tmp_ind_reply_end::TmpIndReplyEndPayload;
use crate::tmp::tmp_ind_sample::TmpIndSamplePayload;
use crate::tmp::tmp_lower::TmpLower;
use crate::tmp::tmp_lower_pdu::TmpLowerPdu;
use crate::tmp::tmp_msg_confirm::TmpMsgConfirmPayload;
use crate::tmp::tmp_msg_hello::TmpMsgHelloPayload;
use crate::tmp::tmp_msg_hello_reply::TmpMsgHelloReplyPayload;
use crate::tmp::tmp_msg_indication::TmpMsgIndicationPayload;
use crate::tmp::tmp_msg_observations_lost::TmpMsgObservationsLostPayload;
use crate::tmp::tmp_pics::TmpPicsPayload;
use crate::tmp::tmp_proc_periodic_put::TmpProcPeriodicPutPayload;
use crate::tmp::tmp_report::TmpReport;
use crate::tmp::tmp_req_get::TmpReqGetPayload;
use crate::tmp::tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload;
use crate::tmp::tmp_req_publisher_declare::TmpReqPublisherDeclarePayload;
use crate::tmp::tmp_req_publisher_delete::TmpReqPublisherDeletePayload;
use crate::tmp::tmp_req_publisher_put::TmpReqPublisherPutPayload;
use crate::tmp::tmp_req_query_reply::TmpReqQueryReplyPayload;
use crate::tmp::tmp_req_query_reply_sample_kind::TmpReqQueryReplySampleKind;
use crate::tmp::tmp_req_queryable_declare::TmpReqQueryableDeclarePayload;
use crate::tmp::tmp_req_session_delete::TmpReqSessionDeletePayload;
use crate::tmp::tmp_req_session_open::TmpReqSessionOpenPayload;
use crate::tmp::tmp_req_session_put::TmpReqSessionPutPayload;
use crate::tmp::tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload;
use crate::tmp::tmp_req_token_declare::TmpReqTokenDeclarePayload;
use crate::tmp::tmp_request::TmpRequest;
use crate::tmp::tmp_result::TmpResult;
use crate::tmp::tmp_upper::TmpUpper;
use crate::tmp::tmp_upper_pdu::TmpUpperPdu;

/// The version of the protocol this upper tester speaks (`tmp.toml`, `version`).
pub const TMP_VERSION: u64 = 5;

/// A message of the lower tester.
pub type Lower = TmpLowerPdu<Heap>;
/// A message of the upper tester.
pub type Upper = TmpUpperPdu<Heap>;
/// The confirm of a numbered message.
pub type Confirm = TmpMsgConfirmPayload<Heap>;
/// A text of the protocol, at its bound.
pub type Text = SceString<255, Heap>;
/// A byte string of the protocol, at its bound.
pub type Bytes = SceBytes<4096, Heap>;

/// Why a frame of the lower tester is not one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreadable {
    /// The codec refused it.
    Codec(CodecError),
    /// One message was read and `bytes` were left after it.
    Trailing { bytes: usize },
}

/// The message of the lower tester one frame holds, the whole frame read.
pub fn read(frame: &[u8]) -> Result<Lower, Unreadable> {
    let mut cursor = SceCursor::new(frame);
    let message = TmpLower::decode(&mut cursor).map_err(Unreadable::Codec)?;
    match cursor.remaining() {
        0 => Ok(message.pdu.into_storage()),
        bytes => Err(Unreadable::Trailing { bytes }),
    }
}

/// The frame of one message of the upper tester.
pub fn write(message: Upper) -> Result<Vec<u8>, CodecError> {
    TmpUpper {
        pdu: message.into_storage(),
    }
    .encode_to_vec()
}

/// What an entity is, by the primitive that made it; a handle names an entity of one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    Session,
    Keyexpr,
    Publisher,
    Subscriber,
    Queryable,
    /// A query a queryable received, which the upper tester indicated.
    Query,
    /// A query the upper tester sent, until its replies end.
    Get,
    Token,
}

/// Why a request was not carried out: a result other than `ok`, and what the implementation
/// said of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub result: TmpResult,
    pub detail: Option<Text>,
}

impl Failure {
    /// The result alone.
    pub const fn new(result: TmpResult) -> Self {
        Failure {
            result,
            detail: None,
        }
    }

    /// The API family has no counterpart for the request.
    pub const fn unsupported() -> Self {
        Self::new(TmpResult::Unsupported)
    }

    /// The result and what the implementation said; a text past the protocol's bound is cut at
    /// the last character that fits.
    pub fn with_detail(result: TmpResult, detail: &str) -> Self {
        Failure {
            result,
            detail: Some(text(detail)),
        }
    }
}

/// `value` as a text of the protocol, cut at the last character that fits its bound.
pub fn text(value: &str) -> Text {
    let mut end = value.len().min(255);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    Text::from_text(&value[..end]).unwrap_or_default()
}

/// The bytes of a timestamp's id: at most those of a zenoh id.
const TIMESTAMP_ID_LIMIT: usize = 16;

/// `id`, the id of the node that stamped a sample as an implementation gives it, as a
/// `timestamp-id`: an API that gives an id at its full width fills it with zeros at the end, which
/// the wire leaves off. None when it is no id: nothing but zeros, or past an id's bytes.
pub fn timestamp_id(id: &[u8]) -> Option<Bytes> {
    let end = id.iter().rposition(|byte| *byte != 0)? + 1;
    (end <= TIMESTAMP_ID_LIMIT)
        .then(|| Bytes::from_slice(&id[..end]).ok())
        .flatten()
}

/// Holds the timestamp a request carries to its form (`asp.toml`): both fields or neither, and the
/// id as [`timestamp_id`] makes one.
fn timestamp_holds(time: Option<u64>, id: Option<&Bytes>) -> Result<(), Failure> {
    let why = match (time, id) {
        (None, None) => return Ok(()),
        (Some(_), None) => "timestamp-time without a timestamp-id",
        (None, Some(_)) => "timestamp-id without a timestamp-time",
        (Some(_), Some(id)) if timestamp_id(id.as_slice()).as_ref() == Some(id) => return Ok(()),
        (Some(_), Some(_)) => "timestamp-id: 1 to 16 bytes, the last not 0",
    };
    Err(Failure::with_detail(TmpResult::InvalidArgument, why))
}

/// Holds a reply to its form (`asp.toml`): an error is no sample, so it has neither a kind nor an
/// attachment, and a delete has no value.
fn reply_holds(reply: &TmpReqQueryReplyPayload<Heap>) -> Result<(), Failure> {
    let is_error = reply.is_error == Some(true);
    let why = if is_error && reply.sample_kind.is_some() {
        "sample-kind: an error reply is no sample"
    } else if is_error && reply.attachment.is_some() {
        "attachment: an error reply has none"
    } else if reply.sample_kind == Some(TmpReqQueryReplySampleKind::Delete)
        && !reply.payload.as_slice().is_empty()
    {
        "payload: a delete has no value"
    } else {
        return Ok(());
    };
    Err(Failure::with_detail(TmpResult::InvalidArgument, why))
}

/// Whether `locator` (`<protocol>/<address>[?<metadata>][#<configuration>]`) is of a protocol whose
/// address ends with a port, and that port is 0.
fn names_port_0(locator: &str) -> bool {
    let Some((protocol, address)) = locator.split_once('/') else {
        return false;
    };
    let address = address.split(['?', '#']).next().unwrap_or_default();
    let port = address.rsplit_once(':').map(|(_, port)| port);
    matches!(protocol, "tcp" | "udp" | "tls" | "quic" | "ws")
        && port.is_some_and(|port| !port.is_empty() && port.bytes().all(|digit| digit == b'0'))
}

/// Why a request to end an entity failed, and the entity, when it is there still.
///
/// None where the entity is over all the same: an API whose undeclaration takes its entity
/// whatever it answers leaves nothing to hand back.
pub type Kept<E> = (Option<E>, Failure);

/// What the upper tester says of itself in a `hello-reply`.
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    /// The implementation under test, as its builder names it.
    pub implementation: Text,
    /// The ABI the upper tester calls the implementation through, when it calls one.
    pub abi: Option<Text>,
    /// The digest of the implementation's conformance statement, when the build states one.
    pub statement_digest: Option<Text>,
    /// The answers to the PICS the build gives.
    pub pics: Option<TmpPicsPayload>,
    /// Whether the build the upper tester runs on is the one its statement describes.
    pub statement_holds: bool,
}

/// One API family's calls: what the executor asks of the implementation.
///
/// A request that makes an entity is given the handle the entity will have, so that what the
/// adapter observes of it later (a sample, a query, a reply) names it. A request that ends an
/// entity is given the entity, and either ends it, and its handle is gone, or says why not
/// ([`Kept`]): an entity it hands back stays under its handle, as `unsupported` leaves it, and
/// the handle of one that is over all the same is gone.
/// Every request but
/// [`Adapter::identity`], [`Adapter::release`] and the clock is answered `unsupported` where
/// the adapter does not implement it.
pub trait Adapter {
    /// What the adapter keeps of one entity the implementation made.
    type Entity;

    /// What the upper tester says of itself in a `hello-reply`.
    fn identity(&self) -> Identity;

    /// Returns an entity a `reset` or a new `hello` takes back, as its close or its
    /// undeclaration would; the implementation keeps nothing of it. A session is returned before
    /// what was made on it.
    fn release(&mut self, entity: Self::Entity);

    /// The upper tester's monotonic clock, in nanoseconds.
    fn now_ns(&self) -> u64;

    /// Waits until [`Adapter::now_ns`] reads `instant` or later.
    fn wait_until_ns(&mut self, instant: u64);

    fn session_open(
        &mut self,
        _request: &TmpReqSessionOpenPayload<Heap>,
        _handle: u64,
    ) -> Result<Self::Entity, Failure> {
        Err(Failure::unsupported())
    }

    fn session_close(&mut self, session: Self::Entity) -> Result<(), Kept<Self::Entity>> {
        Err((Some(session), Failure::unsupported()))
    }

    /// The session's zenoh id, which the confirm carries as its answer.
    fn session_zid(&mut self, _session: &mut Self::Entity) -> Result<Bytes, Failure> {
        Err(Failure::unsupported())
    }

    /// A timestamp of the session's clock, which the confirm carries: its time, and the id of its
    /// node as the implementation gives it, which the executor reads by [`timestamp_id`].
    fn timestamp_new(&mut self, _session: &mut Self::Entity) -> Result<(u64, Bytes), Failure> {
        Err(Failure::unsupported())
    }

    fn keyexpr_declare(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqKeyexprDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Self::Entity, Failure> {
        Err(Failure::unsupported())
    }

    fn keyexpr_undeclare(&mut self, keyexpr: Self::Entity) -> Result<(), Kept<Self::Entity>> {
        Err((Some(keyexpr), Failure::unsupported()))
    }

    fn publisher_declare(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqPublisherDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Self::Entity, Failure> {
        Err(Failure::unsupported())
    }

    fn publisher_undeclare(&mut self, publisher: Self::Entity) -> Result<(), Kept<Self::Entity>> {
        Err((Some(publisher), Failure::unsupported()))
    }

    fn publisher_put(
        &mut self,
        _publisher: &mut Self::Entity,
        _request: &TmpReqPublisherPutPayload<Heap>,
    ) -> Result<(), Failure> {
        Err(Failure::unsupported())
    }

    fn publisher_delete(
        &mut self,
        _publisher: &mut Self::Entity,
        _request: &TmpReqPublisherDeletePayload<Heap>,
    ) -> Result<(), Failure> {
        Err(Failure::unsupported())
    }

    fn session_put(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqSessionPutPayload<Heap>,
    ) -> Result<(), Failure> {
        Err(Failure::unsupported())
    }

    fn session_delete(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqSessionDeletePayload<Heap>,
    ) -> Result<(), Failure> {
        Err(Failure::unsupported())
    }

    fn subscriber_declare(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqSubscriberDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Self::Entity, Failure> {
        Err(Failure::unsupported())
    }

    fn subscriber_undeclare(&mut self, subscriber: Self::Entity) -> Result<(), Kept<Self::Entity>> {
        Err((Some(subscriber), Failure::unsupported()))
    }

    fn queryable_declare(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqQueryableDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Self::Entity, Failure> {
        Err(Failure::unsupported())
    }

    fn queryable_undeclare(&mut self, queryable: Self::Entity) -> Result<(), Kept<Self::Entity>> {
        Err((Some(queryable), Failure::unsupported()))
    }

    fn query_reply(
        &mut self,
        _query: &mut Self::Entity,
        _request: &TmpReqQueryReplyPayload<Heap>,
    ) -> Result<(), Failure> {
        Err(Failure::unsupported())
    }

    /// Ends a query with its final reply; the query is gone after it.
    fn query_end(&mut self, query: Self::Entity) -> Result<(), Kept<Self::Entity>> {
        Err((Some(query), Failure::unsupported()))
    }

    fn get(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqGetPayload<Heap>,
        _handle: u64,
    ) -> Result<Self::Entity, Failure> {
        Err(Failure::unsupported())
    }

    fn token_declare(
        &mut self,
        _session: &mut Self::Entity,
        _request: &TmpReqTokenDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Self::Entity, Failure> {
        Err(Failure::unsupported())
    }

    fn token_undeclare(&mut self, token: Self::Entity) -> Result<(), Kept<Self::Entity>> {
        Err((Some(token), Failure::unsupported()))
    }
}

/// What the adapter saw the implementation do, which the executor indicates to the lower tester.
#[derive(Debug)]
pub enum Observation<E> {
    /// A subscriber received a sample; `subscriber` is the handle it was declared with.
    Sample(TmpIndSamplePayload<Heap>),
    /// A queryable received a query, which the executor gives a handle.
    Query {
        queryable: u64,
        query: E,
        selector: Text,
        payload: Option<Bytes>,
    },
    /// A query the upper tester sent received a reply.
    Reply(TmpIndReplyPayload<Heap>),
    /// A query the upper tester sent ended: the executor takes its entity back.
    ReplyEnd { get: u64 },
}

/// The compound procedure `periodic-put`: the payload of the put numbered `index`, the
/// number as 8 bytes big-endian and the rest zero, or why the procedure's parameters give none.
pub fn periodic_put_payload(
    procedure: &TmpProcPeriodicPutPayload,
    index: u64,
) -> Result<Bytes, Failure> {
    let size = usize::try_from(procedure.payload_size)
        .ok()
        .filter(|size| (PERIODIC_PUT_NUMBER..=4096).contains(size))
        .ok_or_else(|| {
            Failure::with_detail(
                TmpResult::InvalidArgument,
                "payload-size is below 8 or above 4096",
            )
        })?;
    let mut payload = Bytes::new();
    payload
        .extend_from_slice(&index.to_be_bytes())
        .and_then(|()| (PERIODIC_PUT_NUMBER..size).try_for_each(|_| payload.push(0)))
        .map_err(|_| Failure::new(TmpResult::ResourcesExhausted))?;
    Ok(payload)
}

/// The bytes of a `periodic-put` payload its number takes.
const PERIODIC_PUT_NUMBER: usize = 8;

/// What a request carried out gives its confirm.
#[derive(Debug, Default)]
struct Done {
    handle: Option<u64>,
    answer: Option<Bytes>,
    timestamp: Option<(u64, Bytes)>,
}

/// The upper tester's state between messages: whether a hello was accepted, the sequence
/// numbers, and the entities alive.
pub struct Executor<A: Adapter> {
    adapter: A,
    open: bool,
    sequencer: Sequencer<Confirm>,
    entities: Handles<(EntityKind, A::Entity)>,
}

impl<A: Adapter> Executor<A> {
    /// No hello yet: every numbered message is answered `sequence` until one is accepted.
    pub fn new(adapter: A) -> Self {
        Executor {
            adapter,
            open: false,
            sequencer: Sequencer::new(),
            entities: Handles::new(),
        }
    }

    /// The adapter, to drive what it observes.
    pub fn adapter(&mut self) -> &mut A {
        &mut self.adapter
    }

    /// The answer to one message of the lower tester: a `hello-reply` to a `hello`, and one
    /// `confirm` to every other.
    pub fn receive(&mut self, message: &Lower) -> Upper {
        match message {
            TmpLowerPdu::Hello(hello) => TmpUpperPdu::HelloReply(self.hello(hello)),
            TmpLowerPdu::Command(command) => {
                let request = &command.request;
                TmpUpperPdu::Confirm(self.numbered(command.sequence_number, |executor| {
                    executor.carry_out(request)
                }))
            }
            TmpLowerPdu::Reset(reset) => {
                TmpUpperPdu::Confirm(self.numbered(reset.sequence_number, |executor| {
                    executor.release_all();
                    Ok(Done::default())
                }))
            }
            TmpLowerPdu::RunProcedure(run) => {
                let compound = &run.compound;
                TmpUpperPdu::Confirm(self.numbered(run.sequence_number, |executor| {
                    executor.run_procedure(compound)
                }))
            }
        }
    }

    /// The indication of what the adapter observed, stamped `at_ns`; none before a hello was
    /// accepted, and none of an entity whose handle is no longer held, since a callback can run
    /// after its subscriber, queryable or get ended. A query that is not indicated, for that or
    /// because no handle is left for it, is released.
    pub fn observed(&mut self, at_ns: u64, observation: Observation<A::Entity>) -> Option<Upper> {
        if !self.open {
            if let Observation::Query { query, .. } = observation {
                self.adapter.release(query);
            }
            return None;
        }
        let report = match observation {
            Observation::Sample(sample) => {
                if !self.alive(sample.subscriber, EntityKind::Subscriber) {
                    return None;
                }
                TmpReport::SAMPLE(sample)
            }
            Observation::Query {
                queryable,
                query,
                selector,
                payload,
            } => {
                if !self.alive(queryable, EntityKind::Queryable) {
                    self.adapter.release(query);
                    return None;
                }
                TmpReport::QUERY(TmpIndQueryPayload {
                    queryable,
                    query: self.give(EntityKind::Query, query)?,
                    selector,
                    payload,
                })
            }
            Observation::Reply(reply) => {
                if !self.alive(reply.get, EntityKind::Get) {
                    return None;
                }
                TmpReport::REPLY(reply)
            }
            Observation::ReplyEnd { get } => {
                let entity = take(&mut self.entities, get, EntityKind::Get).ok()?;
                self.adapter.release(entity);
                TmpReport::REPLYEND(TmpIndReplyEndPayload { get })
            }
        };
        Some(TmpUpperPdu::Indication(TmpMsgIndicationPayload {
            at_ns,
            report,
        }))
    }

    /// The answer to `frame`, which [`read`] refused as `why`; it changes nothing. When a hello
    /// was accepted and the frame's sequence number can be read, it is a `confirm` of that number
    /// with the result `malformed`, which the sequence numbers do not record; otherwise there is
    /// none, and the TMP connection is to be closed.
    pub fn unreadable(&self, frame: &[u8], why: &Unreadable) -> Option<Upper> {
        if !self.open {
            return None;
        }
        let number = sequence_number_of(frame)?;
        let mut detail = Text::new();
        // The bound holds every sentence and number below, so the write cannot fail.
        let _ = match why {
            Unreadable::Codec(error) => write!(detail, "{error:?}"),
            Unreadable::Trailing { bytes } => write!(detail, "{bytes} bytes past the message"),
        };
        Some(TmpUpperPdu::Confirm(refusal(
            number,
            Failure {
                result: TmpResult::Malformed,
                detail: Some(detail),
            },
        )))
    }

    /// The `observations-lost` of `count` observations the queue could not hold, sent `at_ns`;
    /// none of none, and none before a hello was accepted.
    pub fn lost(&self, at_ns: u64, count: u64) -> Option<Upper> {
        (self.open && count > 0).then_some(TmpUpperPdu::ObservationsLost(
            TmpMsgObservationsLostPayload { at_ns, count },
        ))
    }

    /// The TMP connection closed: every entity is taken back, and nothing is answered or
    /// indicated until a new hello is accepted.
    pub fn close(&mut self) {
        self.release_all();
        self.open = false;
    }

    /// Whether `handle` holds an entity of `kind`.
    fn alive(&self, handle: u64, kind: EntityKind) -> bool {
        matches!(self.entities.get(handle), Some((found, _)) if *found == kind)
    }

    fn hello(&mut self, hello: &TmpMsgHelloPayload<Heap>) -> TmpMsgHelloReplyPayload<Heap> {
        // A hello starts a run: what the last one left is taken back and the numbers and the
        // handles start again.
        self.release_all();
        self.entities = Handles::new();
        self.sequencer.restart();
        let identity = self.adapter.identity();
        let refusal = if hello.tmp_version != TMP_VERSION {
            Some(TmpResult::TmpVersion)
        } else if !identity.statement_holds {
            Some(TmpResult::StatementMismatch)
        } else {
            None
        };
        self.open = refusal.is_none();
        TmpMsgHelloReplyPayload {
            tmp_version: TMP_VERSION,
            implementation: identity.implementation,
            abi: identity.abi,
            statement_digest: identity.statement_digest,
            pics: identity.pics,
            refusal,
        }
    }

    /// The confirm of the message numbered `number`, carried out by `run` at most once.
    fn numbered(
        &mut self,
        number: u64,
        run: impl FnOnce(&mut Self) -> Result<Done, Failure>,
    ) -> Confirm {
        if !self.open {
            return refusal(
                number,
                Failure::with_detail(TmpResult::Sequence, "no hello was accepted"),
            );
        }
        match self.sequencer.admit(number) {
            Admission::Replay(confirm) => return confirm.clone(),
            Admission::Refuse { expected } => {
                let mut detail = Text::new();
                // The bound holds the sentence and every u64, so the write cannot fail.
                let _ = write!(detail, "expected {expected}");
                return refusal(
                    number,
                    Failure {
                        result: TmpResult::Sequence,
                        detail: Some(detail),
                    },
                );
            }
            Admission::Run => {}
        }
        let confirm = match run(self) {
            Ok(done) => {
                let (timestamp_time, timestamp_id) = done.timestamp.unzip();
                Confirm {
                    sequence_number: number,
                    result: TmpResult::Ok,
                    handle: done.handle,
                    detail: None,
                    answer: done.answer,
                    timestamp_time,
                    timestamp_id,
                }
            }
            Err(failure) => refusal(number, failure),
        };
        // `admit` let the number run, so it is the next and the record holds.
        let _ = self.sequencer.record(number, confirm.clone());
        confirm
    }

    fn carry_out(&mut self, request: &TmpRequest<Heap>) -> Result<Done, Failure> {
        use EntityKind as K;
        let adapter = &mut self.adapter;
        let entities = &mut self.entities;
        match request {
            TmpRequest::SESSIONOPEN(r) => {
                if r.listen_on
                    .as_ref()
                    .is_some_and(|on| names_port_0(on.as_str()))
                {
                    return Err(Failure::with_detail(
                        TmpResult::InvalidArgument,
                        "listen-on: port 0 is none the lower tester can dial",
                    ));
                }
                let handle = entities.next().map_err(|_| exhausted())?;
                let session = adapter.session_open(r, handle)?;
                self.made(K::Session, session)
            }
            TmpRequest::SESSIONCLOSE(r) => end(entities, r.session, K::Session, |made| {
                adapter.session_close(made)
            }),
            TmpRequest::SESSIONZID(r) => {
                let answer = adapter.session_zid(entity(entities, r.session, K::Session)?)?;
                Ok(Done {
                    answer: Some(answer),
                    ..Done::default()
                })
            }
            TmpRequest::TIMESTAMPNEW(r) => {
                let (time, id) = adapter.timestamp_new(entity(entities, r.session, K::Session)?)?;
                let id = timestamp_id(id.as_slice()).ok_or_else(|| {
                    Failure::with_detail(TmpResult::Failed, "the timestamp made names no node")
                })?;
                Ok(Done {
                    timestamp: Some((time, id)),
                    ..Done::default()
                })
            }
            TmpRequest::KEYEXPRDECLARE(r) => {
                let handle = entities.next().map_err(|_| exhausted())?;
                let made =
                    adapter.keyexpr_declare(entity(entities, r.session, K::Session)?, r, handle)?;
                self.made(K::Keyexpr, made)
            }
            TmpRequest::KEYEXPRUNDECLARE(r) => end(entities, r.keyexpr, K::Keyexpr, |made| {
                adapter.keyexpr_undeclare(made)
            }),
            TmpRequest::PUBLISHERDECLARE(r) => {
                let handle = entities.next().map_err(|_| exhausted())?;
                let made = adapter.publisher_declare(
                    entity(entities, r.session, K::Session)?,
                    r,
                    handle,
                )?;
                self.made(K::Publisher, made)
            }
            TmpRequest::PUBLISHERUNDECLARE(r) => end(entities, r.publisher, K::Publisher, |made| {
                adapter.publisher_undeclare(made)
            }),
            TmpRequest::PUBLISHERPUT(r) => {
                timestamp_holds(r.timestamp_time, r.timestamp_id.as_ref())?;
                adapter.publisher_put(entity(entities, r.publisher, K::Publisher)?, r)?;
                Ok(Done::default())
            }
            TmpRequest::PUBLISHERDELETE(r) => {
                timestamp_holds(r.timestamp_time, r.timestamp_id.as_ref())?;
                adapter.publisher_delete(entity(entities, r.publisher, K::Publisher)?, r)?;
                Ok(Done::default())
            }
            TmpRequest::SESSIONPUT(r) => {
                adapter.session_put(entity(entities, r.session, K::Session)?, r)?;
                Ok(Done::default())
            }
            TmpRequest::SESSIONDELETE(r) => {
                adapter.session_delete(entity(entities, r.session, K::Session)?, r)?;
                Ok(Done::default())
            }
            TmpRequest::SUBSCRIBERDECLARE(r) => {
                let handle = entities.next().map_err(|_| exhausted())?;
                let made = adapter.subscriber_declare(
                    entity(entities, r.session, K::Session)?,
                    r,
                    handle,
                )?;
                self.made(K::Subscriber, made)
            }
            TmpRequest::SUBSCRIBERUNDECLARE(r) => {
                end(entities, r.subscriber, K::Subscriber, |made| {
                    adapter.subscriber_undeclare(made)
                })
            }
            TmpRequest::QUERYABLEDECLARE(r) => {
                let handle = entities.next().map_err(|_| exhausted())?;
                let made = adapter.queryable_declare(
                    entity(entities, r.session, K::Session)?,
                    r,
                    handle,
                )?;
                self.made(K::Queryable, made)
            }
            TmpRequest::QUERYABLEUNDECLARE(r) => end(entities, r.queryable, K::Queryable, |made| {
                adapter.queryable_undeclare(made)
            }),
            TmpRequest::QUERYREPLY(r) => {
                reply_holds(r)?;
                adapter.query_reply(entity(entities, r.query, K::Query)?, r)?;
                Ok(Done::default())
            }
            TmpRequest::QUERYEND(r) => {
                end(entities, r.query, K::Query, |made| adapter.query_end(made))
            }
            TmpRequest::GET(r) => {
                let handle = entities.next().map_err(|_| exhausted())?;
                let made = adapter.get(entity(entities, r.session, K::Session)?, r, handle)?;
                self.made(K::Get, made)
            }
            TmpRequest::TOKENDECLARE(r) => {
                let handle = entities.next().map_err(|_| exhausted())?;
                let made =
                    adapter.token_declare(entity(entities, r.session, K::Session)?, r, handle)?;
                self.made(K::Token, made)
            }
            TmpRequest::TOKENUNDECLARE(r) => end(entities, r.token, K::Token, |made| {
                adapter.token_undeclare(made)
            }),
        }
    }

    /// Runs a compound procedure to its end; its one confirm follows the last step it hands the
    /// implementation, or the first that fails, which its detail names.
    fn run_procedure(&mut self, compound: &TmpCompound) -> Result<Done, Failure> {
        match compound {
            TmpCompound::PeriodicPut(procedure) => {
                if procedure.count == 0 {
                    return Err(Failure::with_detail(
                        TmpResult::InvalidArgument,
                        "count is 0",
                    ));
                }
                periodic_put_payload(procedure, 0)?;
                entity(
                    &mut self.entities,
                    procedure.publisher,
                    EntityKind::Publisher,
                )?;
                let period_ns = procedure.period_us.saturating_mul(1_000);
                let start = self.adapter.now_ns();
                for index in 0..procedure.count {
                    let due = start.saturating_add(index.saturating_mul(period_ns));
                    self.adapter.wait_until_ns(due);
                    let put = TmpReqPublisherPutPayload {
                        publisher: procedure.publisher,
                        payload: periodic_put_payload(procedure, index)?,
                        encoding: None,
                        attachment: None,
                        timestamp_time: None,
                        timestamp_id: None,
                    };
                    let publisher = entity(
                        &mut self.entities,
                        procedure.publisher,
                        EntityKind::Publisher,
                    )?;
                    if let Err(failure) = self.adapter.publisher_put(publisher, &put) {
                        let mut detail = Text::new();
                        let _ = write!(detail, "put {index}");
                        if let Some(said) = &failure.detail {
                            let _ = write!(detail, ": {said}");
                        }
                        return Err(Failure {
                            result: failure.result,
                            detail: Some(detail),
                        });
                    }
                }
                Ok(Done::default())
            }
        }
    }

    /// Gives a made entity its handle, which [`Handles::next`] named to the adapter.
    fn made(&mut self, kind: EntityKind, made: A::Entity) -> Result<Done, Failure> {
        let handle = self.give(kind, made).ok_or_else(exhausted)?;
        Ok(Done {
            handle: Some(handle),
            ..Done::default()
        })
    }

    fn give(&mut self, kind: EntityKind, made: A::Entity) -> Option<u64> {
        match self.entities.next() {
            Ok(_) => self.entities.give((kind, made)).ok(),
            Err(_) => {
                self.adapter.release(made);
                None
            }
        }
    }

    /// Takes every entity back: the sessions, then what was declared on them, the newest first
    /// of each. The close of a session waits for the implementation's own threads to be done with
    /// it, so nothing is asked of a session one of them is still taking apart, as zenoh-pico's is
    /// when its peer's Close and the reset meet: its undeclarations send on the transport that
    /// thread frees (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_send_n_msg(ztc, z_msg, reliability, cong_ctrl, NULL);`).
    fn release_all(&mut self) {
        let (sessions, declared): (Vec<_>, Vec<_>) = self
            .entities
            .take_all()
            .into_iter()
            .partition(|(_, (kind, _))| *kind == EntityKind::Session);
        for (_, (_, made)) in sessions.into_iter().chain(declared) {
            self.adapter.release(made);
        }
    }
}

/// The sequence number of a frame that is no message, read where a message holds it: the field
/// `sequence_number` of the record of the case of `pdu`. Any other shape reads none.
fn sequence_number_of(frame: &[u8]) -> Option<u64> {
    let mut cursor = SceCursor::new(frame);
    let c = &mut cursor;
    for _ in 0..cbor::read_map_len(c).ok()? {
        if cbor::read_uint(c).ok()? != PDU_KEY {
            cbor::skip(c).ok()?;
            continue;
        }
        if cbor::read_map_len(c).ok()? != 1 {
            return None;
        }
        cbor::read_text(c, None).ok()?;
        for _ in 0..cbor::read_map_len(c).ok()? {
            if cbor::read_text(c, None).ok()? == "sequence_number" {
                return cbor::read_uint(c).ok();
            }
            cbor::skip(c).ok()?;
        }
        return None;
    }
    None
}

/// The key of `pdu` in the map of a frame (`tmp_lower`).
const PDU_KEY: u64 = 0;

fn exhausted() -> Failure {
    Failure::with_detail(TmpResult::ResourcesExhausted, "no handle is left to give")
}

fn refusal(number: u64, failure: Failure) -> Confirm {
    Confirm {
        sequence_number: number,
        result: failure.result,
        handle: None,
        detail: failure.detail,
        answer: None,
        timestamp_time: None,
        timestamp_id: None,
    }
}

/// The entity of `handle`, which must be of `kind`.
fn entity<E>(
    entities: &mut Handles<(EntityKind, E)>,
    handle: u64,
    kind: EntityKind,
) -> Result<&mut E, Failure> {
    match entities.get_mut(handle) {
        Some((found, made)) if *found == kind => Ok(made),
        _ => Err(unknown(handle, kind)),
    }
}

/// Hands the entity of `handle`, which must be of `kind`, to `ending`: its handle is gone once it
/// is over, and names it still when `ending` hands it back.
fn end<E>(
    entities: &mut Handles<(EntityKind, E)>,
    handle: u64,
    kind: EntityKind,
    ending: impl FnOnce(E) -> Result<(), Kept<E>>,
) -> Result<Done, Failure> {
    match entities.get(handle) {
        Some((found, _)) if *found == kind => {}
        _ => return Err(unknown(handle, kind)),
    }
    entities
        .end_with(handle, |(kind, made)| {
            ending(made).map_err(|(kept, failure)| (kept.map(|made| (kind, made)), failure))
        })
        .ok_or_else(|| unknown(handle, kind))??;
    Ok(Done::default())
}

/// The entity of `handle`, which must be of `kind`, taken out: its handle is gone.
fn take<E>(
    entities: &mut Handles<(EntityKind, E)>,
    handle: u64,
    kind: EntityKind,
) -> Result<E, Failure> {
    match entities.get(handle) {
        Some((found, _)) if *found == kind => {}
        _ => return Err(unknown(handle, kind)),
    }
    entities
        .take(handle)
        .map(|(_, made)| made)
        .ok_or_else(|| unknown(handle, kind))
}

fn unknown(handle: u64, kind: EntityKind) -> Failure {
    let mut detail = Text::new();
    let _ = write!(detail, "no {kind:?} has the handle {handle}");
    Failure {
        result: TmpResult::UnknownHandle,
        detail: Some(detail),
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;

    use super::*;
    use crate::tmp::tmp_ind_sample_sample_kind::TmpIndSampleSampleKind;
    use crate::tmp::tmp_msg_command::TmpMsgCommandPayload;
    use crate::tmp::tmp_msg_reset::TmpMsgResetPayload;
    use crate::tmp::tmp_msg_run_procedure::TmpMsgRunProcedurePayload;
    use crate::tmp::tmp_req_publisher_undeclare::TmpReqPublisherUndeclarePayload;
    use crate::tmp::tmp_req_session_close::TmpReqSessionClosePayload;
    use crate::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode;
    use crate::tmp::tmp_req_timestamp_new::TmpReqTimestampNewPayload;

    #[derive(Debug, Clone, PartialEq)]
    enum Made {
        Session(u64),
        Publisher(u64),
        Subscriber(u64),
        Queryable(u64),
        Query(u64),
        Get(u64),
    }

    #[derive(Default)]
    struct Fake {
        calls: Vec<&'static str>,
        released: Vec<Made>,
        statement_breaks: bool,
        now: u64,
        put_fails_at: Option<usize>,
        deletes: usize,
        /// The id of the timestamps made; none, and the adapter makes no timestamp.
        stamps: Option<&'static [u8]>,
        close_fails: bool,
        puts: Vec<(Vec<u8>, u64)>,
    }

    impl Adapter for Fake {
        type Entity = Made;

        fn identity(&self) -> Identity {
            Identity {
                implementation: text("fake"),
                abi: None,
                statement_digest: None,
                pics: None,
                statement_holds: !self.statement_breaks,
            }
        }

        fn release(&mut self, entity: Made) {
            self.released.push(entity);
        }

        fn now_ns(&self) -> u64 {
            self.now
        }

        fn wait_until_ns(&mut self, instant: u64) {
            self.now = self.now.max(instant);
        }

        fn session_open(
            &mut self,
            _request: &TmpReqSessionOpenPayload<Heap>,
            handle: u64,
        ) -> Result<Made, Failure> {
            self.calls.push("open");
            Ok(Made::Session(handle))
        }

        fn session_close(&mut self, session: Made) -> Result<(), Kept<Made>> {
            assert!(matches!(session, Made::Session(_)));
            self.calls.push("close");
            if self.close_fails {
                return Err((None, Failure::with_detail(TmpResult::Failed, "link down")));
            }
            Ok(())
        }

        fn publisher_declare(
            &mut self,
            session: &mut Made,
            _request: &TmpReqPublisherDeclarePayload<Heap>,
            handle: u64,
        ) -> Result<Made, Failure> {
            assert!(matches!(session, Made::Session(_)));
            self.calls.push("publisher");
            Ok(Made::Publisher(handle))
        }

        fn publisher_put(
            &mut self,
            publisher: &mut Made,
            request: &TmpReqPublisherPutPayload<Heap>,
        ) -> Result<(), Failure> {
            assert!(matches!(publisher, Made::Publisher(_)));
            if self.put_fails_at == Some(self.puts.len()) {
                return Err(Failure::with_detail(TmpResult::Failed, "link down"));
            }
            self.puts
                .push((request.payload.as_slice().to_vec(), self.now));
            Ok(())
        }

        fn publisher_delete(
            &mut self,
            publisher: &mut Made,
            _request: &TmpReqPublisherDeletePayload<Heap>,
        ) -> Result<(), Failure> {
            assert!(matches!(publisher, Made::Publisher(_)));
            self.deletes += 1;
            Ok(())
        }

        fn timestamp_new(&mut self, session: &mut Made) -> Result<(u64, Bytes), Failure> {
            assert!(matches!(session, Made::Session(_)));
            let id = self.stamps.ok_or_else(Failure::unsupported)?;
            Ok((9, Bytes::from_slice(id).unwrap()))
        }

        fn subscriber_declare(
            &mut self,
            session: &mut Made,
            _request: &TmpReqSubscriberDeclarePayload<Heap>,
            handle: u64,
        ) -> Result<Made, Failure> {
            assert!(matches!(session, Made::Session(_)));
            self.calls.push("subscriber");
            Ok(Made::Subscriber(handle))
        }

        fn queryable_declare(
            &mut self,
            session: &mut Made,
            _request: &TmpReqQueryableDeclarePayload<Heap>,
            handle: u64,
        ) -> Result<Made, Failure> {
            assert!(matches!(session, Made::Session(_)));
            self.calls.push("queryable");
            Ok(Made::Queryable(handle))
        }

        fn query_reply(
            &mut self,
            query: &mut Made,
            _request: &TmpReqQueryReplyPayload<Heap>,
        ) -> Result<(), Failure> {
            assert!(matches!(query, Made::Query(_)));
            self.calls.push("reply");
            Ok(())
        }

        fn get(
            &mut self,
            _session: &mut Made,
            _request: &TmpReqGetPayload<Heap>,
            handle: u64,
        ) -> Result<Made, Failure> {
            self.calls.push("get");
            Ok(Made::Get(handle))
        }
    }

    fn hello(version: u64) -> Lower {
        TmpLowerPdu::Hello(TmpMsgHelloPayload {
            tmp_version: version,
            suite: text("zenoh"),
        })
    }

    fn command(number: u64, request: TmpRequest<Heap>) -> Lower {
        TmpLowerPdu::Command(TmpMsgCommandPayload {
            sequence_number: number,
            request,
        })
    }

    fn open() -> TmpRequest<Heap> {
        TmpRequest::SESSIONOPEN(TmpReqSessionOpenPayload {
            session_mode: TmpReqSessionOpenSessionMode::Peer,
            connect_to: None,
            listen_on: None,
            max_message_size: None,
        })
    }

    fn publisher(session: u64) -> TmpRequest<Heap> {
        TmpRequest::PUBLISHERDECLARE(TmpReqPublisherDeclarePayload {
            session,
            keyexpr: SceString::from_text("a/b").unwrap(),
            priority: None,
            congestion: None,
            express: None,
            reliability: None,
            advanced: None,
        })
    }

    fn subscriber(session: u64) -> TmpRequest<Heap> {
        TmpRequest::SUBSCRIBERDECLARE(TmpReqSubscriberDeclarePayload {
            session,
            keyexpr: SceString::from_text("a/b").unwrap(),
            locality: None,
        })
    }

    fn queryable(session: u64) -> TmpRequest<Heap> {
        TmpRequest::QUERYABLEDECLARE(TmpReqQueryableDeclarePayload {
            session,
            keyexpr: SceString::from_text("a/b").unwrap(),
            complete: None,
        })
    }

    fn sample(subscriber: u64) -> TmpIndSamplePayload<Heap> {
        TmpIndSamplePayload {
            subscriber,
            sample_kind: TmpIndSampleSampleKind::Put,
            keyexpr: SceString::from_text("a/b").unwrap(),
            payload: Bytes::from_slice(b"x").unwrap(),
            encoding: None,
            attachment: None,
            timestamp_time: None,
            timestamp_id: None,
            priority: None,
        }
    }

    fn put(publisher: u64) -> TmpRequest<Heap> {
        TmpRequest::PUBLISHERPUT(TmpReqPublisherPutPayload {
            publisher,
            payload: Bytes::from_slice(b"x").unwrap(),
            encoding: None,
            attachment: None,
            timestamp_time: None,
            timestamp_id: None,
        })
    }

    fn periodic(number: u64, publisher: u64, count: u64, size: u64) -> Lower {
        TmpLowerPdu::RunProcedure(TmpMsgRunProcedurePayload {
            sequence_number: number,
            compound: TmpCompound::PeriodicPut(TmpProcPeriodicPutPayload {
                publisher,
                count,
                period_us: 10,
                payload_size: size,
            }),
        })
    }

    fn confirm(upper: Upper) -> Confirm {
        match upper {
            TmpUpperPdu::Confirm(confirm) => confirm,
            other => panic!("not a confirm: {other:?}"),
        }
    }

    fn reply(upper: Upper) -> TmpMsgHelloReplyPayload<Heap> {
        match upper {
            TmpUpperPdu::HelloReply(reply) => reply,
            other => panic!("not a hello-reply: {other:?}"),
        }
    }

    fn detail(confirm: &Confirm) -> String {
        confirm
            .detail
            .as_ref()
            .map(|d| d.as_str().into())
            .unwrap_or_default()
    }

    /// An executor a hello was accepted by, a session opened (handle 1) and a publisher on it
    /// declared (handle 2), numbers 1 and 2 used.
    fn with_publisher() -> Executor<Fake> {
        let mut executor = Executor::new(Fake::default());
        reply(executor.receive(&hello(TMP_VERSION)));
        assert_eq!(
            confirm(executor.receive(&command(1, open()))).handle,
            Some(1)
        );
        assert_eq!(
            confirm(executor.receive(&command(2, publisher(1)))).handle,
            Some(2)
        );
        executor
    }

    #[test]
    fn a_hello_of_this_version_is_answered_with_the_identity() {
        let mut executor = Executor::new(Fake::default());
        let answer = reply(executor.receive(&hello(TMP_VERSION)));
        assert_eq!(answer.refusal, None);
        assert_eq!(answer.tmp_version, TMP_VERSION);
        assert_eq!(answer.implementation.as_str(), "fake");
        assert_eq!(
            confirm(executor.receive(&command(1, open()))).result,
            TmpResult::Ok
        );
    }

    #[test]
    fn a_hello_of_another_version_is_refused_and_opens_nothing() {
        let mut executor = Executor::new(Fake::default());
        let answer = reply(executor.receive(&hello(TMP_VERSION + 1)));
        assert_eq!(answer.refusal, Some(TmpResult::TmpVersion));
        let refused = confirm(executor.receive(&command(1, open())));
        assert_eq!(refused.result, TmpResult::Sequence);
        assert!(executor.adapter().calls.is_empty());
    }

    #[test]
    fn a_build_its_statement_does_not_describe_is_refused() {
        let mut executor = Executor::new(Fake {
            statement_breaks: true,
            ..Fake::default()
        });
        let answer = reply(executor.receive(&hello(TMP_VERSION)));
        assert_eq!(answer.refusal, Some(TmpResult::StatementMismatch));
        assert_eq!(
            confirm(executor.receive(&command(1, open()))).result,
            TmpResult::Sequence
        );
    }

    #[test]
    fn a_command_before_any_hello_is_not_run() {
        let mut executor = Executor::new(Fake::default());
        let refused = confirm(executor.receive(&command(1, open())));
        assert_eq!(refused.result, TmpResult::Sequence);
        assert_eq!(detail(&refused), "no hello was accepted");
        assert!(executor.adapter().calls.is_empty());
    }

    #[test]
    fn an_entity_has_the_handle_its_adapter_was_told() {
        let mut executor = with_publisher();
        assert_eq!(executor.adapter().calls, ["open", "publisher"]);
        let done = confirm(executor.receive(&command(3, put(2))));
        assert_eq!(done.result, TmpResult::Ok);
        assert_eq!(executor.adapter().puts, vec![(b"x".to_vec(), 0)]);
    }

    #[test]
    fn the_last_number_again_is_answered_with_its_confirm_and_not_run() {
        let mut executor = Executor::new(Fake::default());
        reply(executor.receive(&hello(TMP_VERSION)));
        let first = confirm(executor.receive(&command(1, open())));
        let again = confirm(executor.receive(&command(1, open())));
        assert_eq!(first, again);
        assert_eq!(executor.adapter().calls, ["open"]);
    }

    #[test]
    fn a_number_out_of_turn_is_refused_and_not_run() {
        let mut executor = Executor::new(Fake::default());
        reply(executor.receive(&hello(TMP_VERSION)));
        let refused = confirm(executor.receive(&command(2, open())));
        assert_eq!(refused.result, TmpResult::Sequence);
        assert_eq!(refused.sequence_number, 2);
        assert_eq!(detail(&refused), "expected 1");
        assert!(executor.adapter().calls.is_empty());
        assert_eq!(
            confirm(executor.receive(&command(1, open()))).result,
            TmpResult::Ok
        );
    }

    #[test]
    fn a_handle_of_no_entity_or_of_another_kind_is_unknown() {
        let mut executor = with_publisher();
        let none = confirm(executor.receive(&command(3, publisher(9))));
        assert_eq!(none.result, TmpResult::UnknownHandle);
        let session = confirm(executor.receive(&command(4, put(1))));
        assert_eq!(session.result, TmpResult::UnknownHandle);
        assert_eq!(detail(&session), "no Publisher has the handle 1");
        assert_eq!(executor.adapter().calls, ["open", "publisher"]);
        assert!(executor.adapter().puts.is_empty());
    }

    #[test]
    fn an_ending_the_adapter_does_not_implement_keeps_the_entity() {
        let mut executor = with_publisher();
        let undeclare =
            TmpRequest::PUBLISHERUNDECLARE(TmpReqPublisherUndeclarePayload { publisher: 2 });
        assert_eq!(
            confirm(executor.receive(&command(3, undeclare))).result,
            TmpResult::Unsupported
        );
        assert_eq!(
            confirm(executor.receive(&command(4, put(2)))).result,
            TmpResult::Ok
        );
        assert!(executor.adapter().released.is_empty());
    }

    #[test]
    fn an_ended_entity_has_no_handle_after() {
        let mut executor = with_publisher();
        let close = TmpRequest::SESSIONCLOSE(TmpReqSessionClosePayload { session: 1 });
        assert_eq!(
            confirm(executor.receive(&command(3, close.clone()))).result,
            TmpResult::Ok
        );
        assert_eq!(executor.adapter().calls, ["open", "publisher", "close"]);
        let again = confirm(executor.receive(&command(4, close)));
        assert_eq!(again.result, TmpResult::UnknownHandle);
        assert!(executor.adapter().released.is_empty());
    }

    #[test]
    fn a_failed_ending_that_took_the_entity_leaves_no_handle() {
        let mut executor = with_publisher();
        executor.adapter().close_fails = true;
        let close = TmpRequest::SESSIONCLOSE(TmpReqSessionClosePayload { session: 1 });
        let failed = confirm(executor.receive(&command(3, close.clone())));
        assert_eq!(
            (failed.result, detail(&failed).as_str()),
            (TmpResult::Failed, "link down")
        );
        let again = confirm(executor.receive(&command(4, close)));
        assert_eq!(again.result, TmpResult::UnknownHandle);
        executor.close();
        assert_eq!(executor.adapter().released, [Made::Publisher(2)]);
    }

    #[test]
    fn a_session_that_would_listen_on_port_0_is_refused_before_it_is_asked_for() {
        let mut executor = Executor::new(Fake::default());
        reply(executor.receive(&hello(TMP_VERSION)));
        let TmpRequest::SESSIONOPEN(mut asked) = open() else {
            unreachable!("an open");
        };
        asked.listen_on = Some(text("tcp/127.0.0.1:0"));
        let refused = confirm(executor.receive(&command(1, TmpRequest::SESSIONOPEN(asked))));
        assert_eq!(refused.result, TmpResult::InvalidArgument);
        assert!(detail(&refused).starts_with("listen-on: "));
        assert!(executor.adapter().calls.is_empty());
    }

    #[test]
    fn a_port_0_is_read_where_the_protocol_has_a_port() {
        for locator in [
            "tcp/127.0.0.1:0",
            "udp/[::1]:0",
            "tls/localhost:00#root=a:1",
            "quic/h:0?rel=1",
            "ws/h:0",
        ] {
            assert!(names_port_0(locator), "{locator}");
        }
        for locator in [
            "tcp/127.0.0.1:7447",
            "tcp/[::0]:10",
            "tcp/h",
            "tcp/h:",
            "tcp/h:1#a:0",
            "unixsock-stream//tmp/a:0",
            "no locator:0",
        ] {
            assert!(!names_port_0(locator), "{locator}");
        }
    }

    #[test]
    fn a_put_whose_timestamp_is_not_of_the_form_never_reaches_the_adapter() {
        let mut executor = Executor::new(Fake::default());
        reply(executor.receive(&hello(TMP_VERSION)));
        confirm(executor.receive(&command(1, open())));
        confirm(executor.receive(&command(2, publisher(1))));
        let stamped = |time: Option<u64>, id: Option<&[u8]>| {
            let TmpRequest::PUBLISHERPUT(mut asked) = put(2) else {
                unreachable!("a put");
            };
            asked.timestamp_time = time;
            asked.timestamp_id = id.map(|id| Bytes::from_slice(id).unwrap());
            TmpRequest::PUBLISHERPUT(asked)
        };
        let refused = [
            stamped(Some(1), None),
            stamped(None, Some(&[1])),
            stamped(Some(1), Some(&[])),
            stamped(Some(1), Some(&[1, 0])),
            stamped(Some(1), Some(&[1; 17])),
        ];
        let mut number = 2;
        for request in refused {
            number += 1;
            let answer = confirm(executor.receive(&command(number, request)));
            assert_eq!(
                answer.result,
                TmpResult::InvalidArgument,
                "command {number}"
            );
            assert!(detail(&answer).starts_with("timestamp-"));
        }
        assert!(executor.adapter().puts.is_empty());
        for id in [&[1][..], &[0, 1], &[1; 16]] {
            number += 1;
            let answer = confirm(executor.receive(&command(number, stamped(Some(0), Some(id)))));
            assert_eq!(answer.result, TmpResult::Ok, "command {number}");
        }
        assert_eq!(executor.adapter().puts.len(), 3);
    }

    #[test]
    fn a_delete_whose_timestamp_is_not_of_the_form_never_reaches_the_adapter() {
        let mut executor = with_publisher();
        let stamped = |time: Option<u64>, id: Option<&[u8]>| {
            TmpRequest::PUBLISHERDELETE(TmpReqPublisherDeletePayload {
                publisher: 2,
                attachment: None,
                timestamp_time: time,
                timestamp_id: id.map(|id| Bytes::from_slice(id).unwrap()),
            })
        };
        let refused = confirm(executor.receive(&command(3, stamped(Some(1), None))));
        assert_eq!(refused.result, TmpResult::InvalidArgument);
        assert_eq!(executor.adapter().deletes, 0);
        let done = confirm(executor.receive(&command(4, stamped(Some(1), Some(&[1])))));
        assert_eq!(done.result, TmpResult::Ok);
        assert_eq!(executor.adapter().deletes, 1);
    }

    #[test]
    fn a_timestamp_made_is_the_confirms_in_the_form_of_the_wire() {
        let mut executor = with_publisher();
        let made = |session| TmpRequest::TIMESTAMPNEW(TmpReqTimestampNewPayload { session });
        let unsupported = confirm(executor.receive(&command(3, made(1))));
        assert_eq!(unsupported.result, TmpResult::Unsupported);
        executor.adapter().stamps = Some(&[7, 0, 5, 0, 0]);
        let answer = confirm(executor.receive(&command(4, made(1))));
        assert_eq!((answer.result, answer.handle), (TmpResult::Ok, None));
        let id = answer.timestamp_id.as_ref().map(|id| id.as_slice());
        assert_eq!((answer.timestamp_time, id), (Some(9), Some(&[7, 0, 5][..])));
        executor.adapter().stamps = Some(&[0; 16]);
        let of_no_node = confirm(executor.receive(&command(5, made(1))));
        assert_eq!(of_no_node.result, TmpResult::Failed);
        assert!(of_no_node.timestamp_time.is_none() && of_no_node.timestamp_id.is_none());
        let of_no_session = confirm(executor.receive(&command(6, made(2))));
        assert_eq!(of_no_session.result, TmpResult::UnknownHandle);
    }

    #[test]
    fn a_reply_that_is_not_of_the_form_is_refused_by_what_breaks_it() {
        use TmpReqQueryReplySampleKind::{Delete, Put};
        let holds = |is_error, sample_kind, attachment: Option<&[u8]>, payload: &[u8]| {
            let asked = TmpReqQueryReplyPayload {
                query: 1,
                keyexpr: None,
                payload: Bytes::from_slice(payload).unwrap(),
                is_error,
                sample_kind,
                attachment: attachment.map(|bytes| Bytes::from_slice(bytes).unwrap()),
            };
            reply_holds(&asked).map_err(|failure| {
                assert_eq!(failure.result, TmpResult::InvalidArgument);
                String::from(failure.detail.expect("why").as_str())
            })
        };
        let refused = |why: &str| Err(String::from(why));
        assert_eq!(holds(None, None, Some(b"a"), b"x"), Ok(()));
        assert_eq!(holds(Some(false), Some(Put), Some(b"a"), b"x"), Ok(()));
        assert_eq!(holds(None, Some(Delete), Some(b"a"), b""), Ok(()));
        assert_eq!(holds(Some(true), None, None, b"x"), Ok(()));
        assert_eq!(
            holds(None, Some(Delete), None, b"x"),
            refused("payload: a delete has no value")
        );
        assert_eq!(
            holds(Some(true), Some(Put), None, b"x"),
            refused("sample-kind: an error reply is no sample")
        );
        assert_eq!(
            holds(Some(true), None, Some(b"a"), b"x"),
            refused("attachment: an error reply has none")
        );
    }

    #[test]
    fn an_id_at_its_full_width_loses_the_zeros_at_its_end_alone() {
        let id = |bytes: &[u8]| timestamp_id(bytes).map(|id| id.as_slice().to_vec());
        assert_eq!(id(&[0, 1, 0, 2, 0, 0]), Some(vec![0, 1, 0, 2]));
        assert_eq!(id(&[3; 16]), Some(vec![3; 16]));
        assert_eq!(id(&[3; 17]), None);
        assert_eq!(id(&[0; 16]), None);
        assert_eq!(id(&[]), None);
    }

    #[test]
    fn a_request_the_adapter_does_not_implement_is_unsupported() {
        let mut executor = with_publisher();
        let token = TmpRequest::TOKENDECLARE(TmpReqTokenDeclarePayload {
            session: 1,
            keyexpr: SceString::from_text("a/b").unwrap(),
        });
        let answer = confirm(executor.receive(&command(3, token)));
        assert_eq!(answer.result, TmpResult::Unsupported);
        assert_eq!(answer.handle, None);
    }

    #[test]
    fn a_reset_closes_the_session_before_it_takes_what_was_declared_on_it() {
        let mut executor = with_publisher();
        let reset = TmpLowerPdu::Reset(TmpMsgResetPayload { sequence_number: 3 });
        assert_eq!(confirm(executor.receive(&reset)).result, TmpResult::Ok);
        assert_eq!(
            executor.adapter().released,
            [Made::Session(1), Made::Publisher(2)]
        );
        assert_eq!(
            confirm(executor.receive(&command(4, put(2)))).result,
            TmpResult::UnknownHandle
        );
        assert_eq!(
            confirm(executor.receive(&command(5, open()))).handle,
            Some(3)
        );
    }

    #[test]
    fn a_new_hello_takes_every_entity_back_and_starts_again() {
        let mut executor = with_publisher();
        reply(executor.receive(&hello(TMP_VERSION)));
        assert_eq!(executor.adapter().released.len(), 2);
        assert_eq!(
            confirm(executor.receive(&command(1, open()))).handle,
            Some(1)
        );
    }

    #[test]
    fn a_periodic_put_sends_its_numbered_payloads_on_its_period() {
        let mut executor = with_publisher();
        executor.adapter().now = 1_000;
        assert_eq!(
            confirm(executor.receive(&periodic(3, 2, 3, 9))).result,
            TmpResult::Ok
        );
        let numbered = |n: u8| vec![0, 0, 0, 0, 0, 0, 0, n, 0];
        assert_eq!(
            executor.adapter().puts,
            vec![
                (numbered(0), 1_000),
                (numbered(1), 11_000),
                (numbered(2), 21_000)
            ]
        );
    }

    #[test]
    fn a_periodic_put_out_of_its_bounds_sends_nothing() {
        let mut executor = with_publisher();
        for (number, count, size) in [(3, 0, 8), (4, 1, 7), (5, 1, 4097)] {
            let refused = confirm(executor.receive(&periodic(number, 2, count, size)));
            assert_eq!(refused.result, TmpResult::InvalidArgument, "{count} {size}");
        }
        let session = confirm(executor.receive(&periodic(6, 1, 1, 8)));
        assert_eq!(session.result, TmpResult::UnknownHandle);
        assert!(executor.adapter().puts.is_empty());
    }

    #[test]
    fn a_periodic_put_stops_at_the_put_that_fails() {
        let mut executor = with_publisher();
        executor.adapter().put_fails_at = Some(1);
        let failed = confirm(executor.receive(&periodic(3, 2, 3, 8)));
        assert_eq!(failed.result, TmpResult::Failed);
        assert_eq!(detail(&failed), "put 1: link down");
        assert_eq!(executor.adapter().puts.len(), 1);
    }

    #[test]
    fn a_query_is_indicated_under_a_handle_a_reply_names() {
        let mut executor = with_publisher();
        assert_eq!(
            confirm(executor.receive(&command(3, queryable(1)))).handle,
            Some(3)
        );
        let query = Observation::Query {
            queryable: 3,
            query: Made::Query(0),
            selector: text("a/b"),
            payload: None,
        };
        let indicated = executor.observed(42, query).expect("an indication");
        let TmpUpperPdu::Indication(indication) = indicated else {
            panic!("not an indication");
        };
        assert_eq!(indication.at_ns, 42);
        let TmpReport::QUERY(query) = indication.report else {
            panic!("not a query");
        };
        assert_eq!((query.queryable, query.query), (3, 4));
        let answer = TmpRequest::QUERYREPLY(TmpReqQueryReplyPayload {
            query: 4,
            keyexpr: None,
            payload: Bytes::new(),
            is_error: None,
            sample_kind: None,
            attachment: None,
        });
        assert_eq!(
            confirm(executor.receive(&command(4, answer))).result,
            TmpResult::Ok
        );
        assert_eq!(
            executor.adapter().calls,
            ["open", "publisher", "queryable", "reply"]
        );
    }

    #[test]
    fn a_sample_of_a_subscriber_alive_is_indicated() {
        let mut executor = with_publisher();
        assert_eq!(
            confirm(executor.receive(&command(3, subscriber(1)))).handle,
            Some(3)
        );
        let indicated = executor.observed(7, Observation::Sample(sample(3)));
        assert!(matches!(
            indicated,
            Some(TmpUpperPdu::Indication(TmpMsgIndicationPayload {
                at_ns: 7,
                report: TmpReport::SAMPLE(TmpIndSamplePayload { subscriber: 3, .. }),
            }))
        ));
        let reset = TmpLowerPdu::Reset(TmpMsgResetPayload { sequence_number: 4 });
        assert_eq!(confirm(executor.receive(&reset)).result, TmpResult::Ok);
        assert!(executor
            .observed(8, Observation::Sample(sample(3)))
            .is_none());
    }

    #[test]
    fn nothing_is_indicated_of_an_entity_that_is_not_alive() {
        let mut executor = with_publisher();
        assert!(executor
            .observed(1, Observation::Sample(sample(2)))
            .is_none());
        assert!(executor
            .observed(1, Observation::Sample(sample(9)))
            .is_none());
        let query = Observation::Query {
            queryable: 2,
            query: Made::Query(0),
            selector: text("a/b"),
            payload: None,
        };
        assert!(executor.observed(1, query).is_none());
        let reply = TmpIndReplyPayload {
            get: 9,
            keyexpr: None,
            payload: Bytes::new(),
            is_error: false,
        };
        assert!(executor.observed(1, Observation::Reply(reply)).is_none());
        assert!(executor
            .observed(1, Observation::ReplyEnd { get: 9 })
            .is_none());
        assert_eq!(executor.adapter().released, [Made::Query(0)]);
        assert_eq!(executor.adapter().calls, ["open", "publisher"]);
    }

    #[test]
    fn nothing_is_indicated_before_a_hello_and_a_query_is_released() {
        let mut executor = Executor::new(Fake::default());
        let query = Observation::Query {
            queryable: 1,
            query: Made::Query(0),
            selector: text("a/b"),
            payload: None,
        };
        assert!(executor.observed(1, query).is_none());
        assert_eq!(executor.adapter().released, [Made::Query(0)]);
    }

    #[test]
    fn the_end_of_a_get_takes_its_entity_back() {
        let mut executor = with_publisher();
        let get = TmpRequest::GET(TmpReqGetPayload {
            session: 1,
            selector: text("a/b"),
            target: None,
            consolidation: None,
            query_timeout: None,
            payload: None,
        });
        assert_eq!(confirm(executor.receive(&command(3, get))).handle, Some(3));
        let end = executor.observed(5, Observation::ReplyEnd { get: 3 });
        assert!(matches!(
            end,
            Some(TmpUpperPdu::Indication(TmpMsgIndicationPayload {
                report: TmpReport::REPLYEND(TmpIndReplyEndPayload { get: 3 }),
                ..
            }))
        ));
        assert_eq!(executor.adapter().released, [Made::Get(3)]);
        assert!(executor
            .observed(6, Observation::ReplyEnd { get: 3 })
            .is_none());
        assert_eq!(executor.adapter().released, [Made::Get(3)]);
    }

    #[test]
    fn a_frame_is_read_and_its_answer_written() {
        let frame = TmpLower {
            pdu: hello(TMP_VERSION).into_storage(),
        }
        .encode_to_vec()
        .expect("encode");
        let mut executor = Executor::new(Fake::default());
        let answer = write(executor.receive(&read(&frame).expect("read"))).expect("write");
        let mut cursor = SceCursor::new(&answer);
        let upper = TmpUpper::decode(&mut cursor).expect("decode");
        let reply = upper.pdu.as_hello_reply().expect("a hello-reply");
        assert_eq!((reply.tmp_version, reply.refusal), (TMP_VERSION, None));
        assert_eq!(cursor.remaining(), 0);
    }

    #[test]
    fn a_frame_with_bytes_past_its_message_is_unreadable() {
        let mut frame = TmpLower {
            pdu: hello(TMP_VERSION).into_storage(),
        }
        .encode_to_vec()
        .expect("encode");
        frame.push(0);
        assert_eq!(read(&frame), Err(Unreadable::Trailing { bytes: 1 }));
        assert_eq!(
            read(&[0xa0]),
            Err(Unreadable::Codec(CodecError::CborRequiredKeyMissing))
        );
    }

    /// The frame of `command(number, put(2))` with its request's case renamed, so that it is no
    /// message and its sequence number still reads.
    fn renamed_put(number: u64) -> Vec<u8> {
        let mut frame = TmpLower {
            pdu: command(number, put(2)).into_storage(),
        }
        .encode_to_vec()
        .expect("encode");
        let name = b"PUBLISHER_PUT";
        let at = frame
            .windows(name.len())
            .position(|window| window == name)
            .expect("the case is named");
        frame[at] = b'Q';
        frame
    }

    #[test]
    fn a_frame_that_is_no_message_is_answered_malformed_and_changes_nothing() {
        let mut executor = with_publisher();
        let frame = renamed_put(3);
        let why = read(&frame).expect_err("no message");
        assert_eq!(why, Unreadable::Codec(CodecError::CborUnknownVariant));
        let answer = confirm(executor.unreadable(&frame, &why).expect("an answer"));
        assert_eq!(
            (answer.sequence_number, answer.result),
            (3, TmpResult::Malformed)
        );
        assert_eq!(detail(&answer), "CborUnknownVariant");
        assert!(executor.adapter().puts.is_empty());
        assert_eq!(
            confirm(executor.receive(&command(3, put(2)))).result,
            TmpResult::Ok
        );
    }

    #[test]
    fn a_frame_whose_number_cannot_be_read_has_no_answer() {
        let executor = with_publisher();
        for frame in [&[0xa0][..], &[0xff], &[0xa1, 0x00, 0xa0]] {
            let why = read(frame).expect_err("no message");
            assert!(executor.unreadable(frame, &why).is_none(), "{frame:?}");
        }
        let hello = TmpLower {
            pdu: hello(TMP_VERSION).into_storage(),
        }
        .encode_to_vec()
        .expect("encode");
        let trailing = [hello.as_slice(), &[0]].concat();
        let why = read(&trailing).expect_err("no message");
        assert!(executor.unreadable(&trailing, &why).is_none());
        let before = Executor::new(Fake::default());
        let frame = renamed_put(1);
        let why = read(&frame).expect_err("no message");
        assert!(before.unreadable(&frame, &why).is_none());
    }

    #[test]
    fn what_was_lost_is_sent_only_after_a_hello_and_only_when_some_was() {
        let mut executor = Executor::new(Fake::default());
        assert!(executor.lost(1, 3).is_none());
        reply(executor.receive(&hello(TMP_VERSION)));
        assert!(executor.lost(1, 0).is_none());
        assert!(matches!(
            executor.lost(9, 3),
            Some(TmpUpperPdu::ObservationsLost(
                TmpMsgObservationsLostPayload { at_ns: 9, count: 3 }
            ))
        ));
    }

    #[test]
    fn a_closed_connection_takes_every_entity_back_and_answers_nothing_more() {
        let mut executor = with_publisher();
        executor.close();
        assert_eq!(
            executor.adapter().released,
            [Made::Session(1), Made::Publisher(2)]
        );
        assert_eq!(
            confirm(executor.receive(&command(3, put(2)))).result,
            TmpResult::Sequence
        );
        assert!(executor.lost(1, 1).is_none());
    }

    #[test]
    fn a_text_past_its_bound_is_cut_at_a_character() {
        let long = "é".repeat(200);
        assert_eq!(text(&long).as_str().len(), 254);
    }
}
