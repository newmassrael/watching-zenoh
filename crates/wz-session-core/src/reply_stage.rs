// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a queryable's reply is described and where it goes: the borrowed parts every `send_*` of
//! a responder builds ([`ReplyParts`]), the one seam a responder writes them through
//! ([`StagesReplies`]), the bounds the session holds a reply to ([`ReplyBounds`], what they
//! refused counted in [`ReplyRefusals`]) and what each query owes once its replies are written
//! ([`RequestFinals`]).
//!
//! A reply is written where its queryable makes it ([`crate::reply_pass::ReplyPass`]): nothing
//! keeps it past the call, so no count of rows bounds how many replies one query may have, and a
//! peer that asks faster than the session answers holds nothing of the session's memory by its
//! replies. What a peer's queries can still make the session owe is bounded and refused, never
//! grown for:
//!
//! - a reply whose payload, or attachment, is longer than the payload bound the session states
//!   (`MAX_REPLY_PAYLOAD_BYTES`, [`ReplyBounds`]) is an `Err` to the queryable's handler
//!   ([`crate::query_sink::ReplyError::PayloadTooLarge`]) and is counted in [`ReplyRefusals`].
//!   It is never truncated;
//! - a `Request` whose `Final` the session's rows could not hold is refused BEFORE its queryables
//!   run ([`crate::query_rows::FinalHolds::arrive`]) and counted: a reply that cannot be followed
//!   by its `Final` leaves the peer's `get` open until its own timeout, and running the handler
//!   for it would spend the application's work on an answer nobody can be told is complete.

use crate::bounded::Storage;
use crate::byte_run::ReplyRun;
use crate::caps;
use crate::limit_binding::Quota;
use crate::query_sink::ReplyError;
use crate::sample::QosLevel;
#[cfg(feature = "alloc")]
use crate::sample::TimestampHint;
use crate::sip_hash::Sip128;

/// A reply's encoding as borrowed parts: the wire `packed_id` and the optional schema, read
/// where their holder keeps them. The one borrowed encoding of the crate, so a reply's encoding
/// and a publication's are the same value.
pub type EncodingParts<'a> = crate::sample::EncodingRef<'a>;

/// A reply's encoding as it goes out: the wire `packed_id` and the schema, read where the
/// responder keeps it, in one slice or in several it walks ([`ReplyRun`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplyEncoding<'a> {
    /// The packed wire word.
    pub packed_id: u32,
    /// The schema's bytes.
    pub schema: Option<ReplyRun<'a>>,
}

impl<'a> ReplyEncoding<'a> {
    /// The encoding `encoding` names, its schema in one slice.
    pub const fn of(encoding: EncodingParts<'a>) -> Self {
        Self {
            packed_id: encoding.packed_id,
            schema: match encoding.schema {
                Some(schema) => Some(ReplyRun::of(schema)),
                None => None,
            },
        }
    }

    /// Whether this is the default encoding, which no message carries ([`EncodingParts::is_default`]).
    pub const fn is_default(&self) -> bool {
        self.packed_id >> 1 == 0 && self.schema.is_none()
    }

    /// [`Self::of`] of an encoding that may be absent.
    pub const fn of_some(encoding: Option<EncodingParts<'a>>) -> Option<Self> {
        match encoding {
            Some(encoding) => Some(Self::of(encoding)),
            None => None,
        }
    }
}

impl<'a> From<EncodingParts<'a>> for ReplyEncoding<'a> {
    fn from(encoding: EncodingParts<'a>) -> Self {
        Self::of(encoding)
    }
}

/// A reply's value timestamp as borrowed parts: the time and the identity bytes
/// of the clock that stamped it, a slice of the caller's own buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimestampParts<'a> {
    /// The timestamp's time value.
    pub time: u64,
    /// The identity of the clock, as the wire carries it.
    pub zid: &'a [u8],
}

#[cfg(feature = "alloc")]
impl<'a> TimestampParts<'a> {
    /// The parts of an owned hint, borrowing its identity.
    pub fn of(hint: &'a TimestampHint) -> Self {
        Self {
            time: hint.time,
            zid: &hint.zid,
        }
    }
}

/// [`TimestampParts::of`], for an answer that names an owned hint.
#[cfg(feature = "alloc")]
impl<'a> From<&'a TimestampHint> for TimestampParts<'a> {
    fn from(hint: &'a TimestampHint) -> Self {
        Self::of(hint)
    }
}

/// A timestamp a node minted for a reply its handler did not stamp: the time and the node's
/// identity, held inline (a zid is at most 16 bytes on the wire), so minting one allocates nothing
/// and a build without a heap can mint it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyStamp {
    /// The timestamp's time value.
    pub time: u64,
    /// The identity of the node's clock, as the wire carries it.
    pub zid: heapless::Vec<u8, 16>,
}

impl ReplyStamp {
    /// A stamp of `time` under the identity `zid`, or `None` for an identity longer than the 16
    /// bytes a Timestamp carries on the wire.
    pub fn new(time: u64, zid: &[u8]) -> Option<Self> {
        Some(Self {
            time,
            zid: heapless::Vec::from_slice(zid).ok()?,
        })
    }

    /// The stamp as the borrowed parts a reply carries.
    pub fn parts(&self) -> TimestampParts<'_> {
        TimestampParts {
            time: self.time,
            zid: &self.zid,
        }
    }
}

/// What mints the timestamp of a reply whose handler gave it none, under the
/// `reply-auto-timestamp` policy: the node's own clock.
///
/// An answer of `None` is a node that does not stamp (no clock, a clock that does not know the
/// date, a clock its quality policy does not trust), and the reply goes out as it would with the
/// policy off. Each `Some` is a new time, so two replies never carry the same stamp.
pub trait ReplyClock {
    /// The next stamp of this node's clock, or `None` when the node stamps nothing.
    fn next_stamp(&self) -> Option<ReplyStamp>;
}

/// The answer a reply is made from, of either kind, and the body of a data reply's.
pub use crate::query_sink::{AnswerParts, ErrParts, PartsBody};

/// What kind of reply is written: the answer it was made from, read where its answerer laid it.
#[derive(Clone, Copy)]
pub enum PartsKind<'a> {
    /// A successful reply, Put or Del.
    Reply {
        /// The answer. Its key, its QoS and whether it asks for a stamp were read as it was staged
        /// ([`ReplyParts::keyexpr`], [`ReplyParts::qos`], `stamp`).
        answer: &'a AnswerParts<'a>,
        /// The timestamp minted for an answer that states none and asks for one.
        stamp: Option<&'a ReplyStamp>,
    },
    /// An Err reply.
    #[cfg(feature = "query-reply-err")]
    Err {
        /// The error.
        error: &'a ErrParts<'a>,
    },
}

impl<'a> PartsKind<'a> {
    /// The timestamp the reply goes with: its answer's own, or the one minted for it. An Err goes
    /// with none.
    pub fn timestamp(&self) -> Option<TimestampParts<'a>> {
        match *self {
            Self::Reply { answer, stamp } => {
                answer.timestamp.or_else(|| stamp.map(ReplyStamp::parts))
            }
            #[cfg(feature = "query-reply-err")]
            Self::Err { .. } => None,
        }
    }
}

impl PartsKind<'_> {
    /// What stands in the place of a reply of this kind whose own bytes cannot be written, in a
    /// session of `form` ([`ReplyParts::err_in_place`]).
    fn err_in_place(&self, form: crate::policy::ErrForm) -> Option<&'static PartsKind<'static>> {
        #[cfg(not(feature = "query-reply-err"))]
        let _ = form;
        #[cfg(feature = "query-reply-err")]
        if form.answers_unwritable() && matches!(self, PartsKind::Reply { .. }) {
            return Some(
                const {
                    &PartsKind::Err {
                        error: &ErrParts {
                            encoding: None,
                            payload: ReplyParts::UNWRITABLE_PAYLOAD,
                        },
                    }
                },
            );
        }
        None
    }

    /// The key and the QoS a reply of this kind, made under `keyexpr` at `qos`, goes with under
    /// `form` ([`ReplyParts::with_err_form`]).
    fn named_under<'k>(
        &self,
        keyexpr: &'k str,
        qos: QosLevel,
        form: crate::policy::ErrForm,
    ) -> (&'k str, QosLevel) {
        #[cfg(feature = "query-reply-err")]
        if matches!(self, PartsKind::Err { .. }) {
            let keyless =
                crate::policy_binding::in_build(form.key) == crate::policy::ReplyErrKey::Empty;
            let data_block =
                crate::policy_binding::in_build(form.qos) == crate::policy::ReplyErrQos::DataBlock;
            return (
                if keyless { "" } else { keyexpr },
                if data_block {
                    ReplyParts::DATA_BLOCK_ERR_QOS
                } else {
                    qos
                },
            );
        }
        #[cfg(not(feature = "query-reply-err"))]
        let _ = form;
        (keyexpr, qos)
    }
}

/// A reply as the wire carries it, over the parts its queryable described, which stay where they
/// lie: what the wire's form or an Err in the reply's place states of its own (the key, the QoS,
/// what the reply is) beside the parts that hold the rest.
#[derive(Clone, Copy)]
pub struct WireReply<'a> {
    /// The request, the responder and the timestamp stack are read here; the three below in place
    /// of the parts' own.
    pub parts: &'a ReplyParts<'a>,
    /// The key the reply names, empty for an Err that names none.
    pub keyexpr: &'a str,
    /// The `ext_qos` the reply goes out with.
    pub qos: QosLevel,
    /// What the reply is.
    pub kind: &'a PartsKind<'a>,
}

impl<'a> WireReply<'a> {
    /// The reply of `parts`, as they are.
    pub const fn of(parts: &'a ReplyParts<'a>) -> Self {
        Self {
            parts,
            keyexpr: parts.keyexpr,
            qos: parts.qos,
            kind: &parts.kind,
        }
    }

    /// The reply of `parts` made one of `kind`, as the wire carries it under `form`.
    fn of_kind(
        parts: &'a ReplyParts<'a>,
        kind: &'a PartsKind<'a>,
        form: crate::policy::ErrForm,
    ) -> Self {
        let (keyexpr, qos) = kind.named_under(parts.keyexpr, parts.qos, form);
        Self {
            parts,
            keyexpr,
            qos,
            kind,
        }
    }

    /// Whether the reply is an Err that names no key ([`ReplyParts::with_err_form`]): the one reply
    /// a writer writes with no key.
    pub fn is_keyless_err(&self) -> bool {
        #[cfg(feature = "query-reply-err")]
        if matches!(self.kind, PartsKind::Err { .. }) {
            return self.keyexpr.is_empty();
        }
        false
    }

    /// The parts of the reply as the wire carries it, for a sender that builds the owned record.
    #[cfg(feature = "alloc")]
    pub fn whole(&self) -> ReplyParts<'a> {
        ReplyParts {
            keyexpr: self.keyexpr,
            qos: self.qos,
            kind: *self.kind,
            ..*self.parts
        }
    }
}

/// One reply as the queryable describes it, every field BORROWED: the one shape
/// every `send_*` arm of the responder builds and every writer of replies takes
/// ([`StagesReplies`]), so there is one place that turns a described reply into
/// the bytes it is written as on each backing.
#[derive(Clone, Copy)]
pub struct ReplyParts<'a> {
    /// The request id the reply answers.
    pub rid: crate::wire_id::RequestId,
    /// The keyexpr the reply is stamped with.
    pub keyexpr: &'a str,
    /// The responder identity (`zid` bytes, entity id) stamped on the response, if
    /// one was attached.
    pub responder: Option<(&'a [u8], u32)>,
    /// The `ext_qos` the response goes out with.
    pub qos: QosLevel,
    /// The timestamp stack the response goes out with (extension `0x7`), when it is
    /// instrumented: the stack of the query it answers, and the interception of the node that
    /// replies.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
    /// What the reply is.
    pub kind: PartsKind<'a>,
}

impl<'a> ReplyParts<'a> {
    /// A reply's parts with no timestamp stack, whatever the build carries: what a caller
    /// outside this crate builds them by, since it cannot name a field its own features do
    /// not decide.
    pub const fn new(
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
        responder: Option<(&'a [u8], u32)>,
        qos: QosLevel,
        kind: PartsKind<'a>,
    ) -> Self {
        Self {
            rid,
            keyexpr,
            responder,
            qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind,
        }
    }

    /// The parts as the wire carries them under `form`: an Err names no key under
    /// `reply-err-key` = `empty` (an empty `keyexpr`, which every writer of a reply writes as id 0
    /// and no text), and goes at [`Self::DATA_BLOCK_ERR_QOS`] under `reply-err-qos` = `data-block`;
    /// every other reply, and an Err under `query-key` and `query`, is as it is.
    pub fn with_err_form(mut self, form: crate::policy::ErrForm) -> Self {
        (self.keyexpr, self.qos) = self.kind.named_under(self.keyexpr, self.qos, form);
        self
    }

    /// The reply as the wire carries it under `form` ([`Self::with_err_form`]), read where these
    /// parts lie.
    pub fn on_wire(&self, form: crate::policy::ErrForm) -> WireReply<'_> {
        WireReply::of_kind(self, &self.kind, form)
    }

    /// The Err in the place of this reply ([`Self::err_in_place`]) as the wire carries it under
    /// `form`, read where these parts lie.
    pub fn err_on_wire(&self, form: crate::policy::ErrForm) -> Option<WireReply<'_>> {
        Some(WireReply::of_kind(
            self,
            self.kind.err_in_place(form)?,
            form,
        ))
    }

    /// The QoS every Err goes at under `reply-err-qos` = `data-block`: the data priority,
    /// blocking, not express.
    pub const DATA_BLOCK_ERR_QOS: QosLevel = QosLevel::from_parts(
        crate::qos::Priority::DEFAULT,
        crate::qos::CongestionControl::Block,
        false,
    );

    /// The payload of the Err a session sends in the place of a reply whose own bytes it could not
    /// write ([`Self::err_in_place`]).
    #[cfg(feature = "query-reply-err")]
    pub const UNWRITABLE_PAYLOAD: &'static [u8] = b"the reply could not be written";

    /// The payload of the Err that answers a query refused at a limit of the session
    /// ([`Self::refusal`]): the rows of the queries it keeps, or the longest key it reads. Its log
    /// names which.
    #[cfg(feature = "query-reply-err")]
    pub const REFUSAL_PAYLOAD: &'static [u8] = b"query past the limits";

    /// The payload of the Err before the Final of an answer cut short ([`Self::cut`]).
    #[cfg(feature = "query-reply-err")]
    pub const CUT_PAYLOAD: &'static [u8] = crate::reply_sink::ANSWER_CUT;

    /// Call `read` with these parts, whose payload is `buffer`, where there is one, read where it lies in
    /// place of the one they name: how a reply whose maker gave its buffer
    /// ([`ReplyOut::send_buffer`](crate::query_sink::ReplyOut::send_buffer)) is lent to all that reads
    /// it before it returns.
    #[cfg(feature = "transport-shm")]
    #[inline(always)]
    pub fn over<R>(
        &self,
        buffer: Option<&crate::extshm::ShmSendHandle>,
        read: impl FnOnce(&ReplyParts<'_>) -> R,
    ) -> R {
        let (answer_over, over);
        #[cfg(feature = "query-reply-err")]
        let error_over;
        let parts = match (buffer, self.kind) {
            (None, _) => self,
            (Some(buffer), PartsKind::Reply { answer, stamp }) => {
                answer_over = answer.over(buffer);
                let answer = &answer_over;
                over = ReplyParts {
                    kind: PartsKind::Reply { answer, stamp },
                    ..*self
                };
                &over
            }
            #[cfg(feature = "query-reply-err")]
            (Some(buffer), PartsKind::Err { error }) => {
                error_over = error.over(buffer);
                let error = &error_over;
                over = ReplyParts {
                    kind: PartsKind::Err { error },
                    ..*self
                };
                &over
            }
        };
        read(parts)
    }

    /// The Err that answers the query `rid`, of `qos`, which a session refused for want of a row
    /// to hold it by: it names no key, as the Err zenoh's router answers a query it ends itself
    /// with names none (`zenoh/src/net/routing/dispatcher/queries.rs` @
    /// `wire_expr: WireExpr::empty(),`), and no responder. `None` in a build that writes no Err
    /// (`query-reply-err`).
    pub const fn refusal(rid: crate::wire_id::RequestId, qos: QosLevel) -> Option<Self> {
        #[cfg(feature = "query-reply-err")]
        return Some(Self::of_session(
            rid,
            qos,
            &ErrParts {
                encoding: None,
                payload: Self::REFUSAL_PAYLOAD,
            },
        ));
        #[cfg(not(feature = "query-reply-err"))]
        {
            let _ = (rid, qos);
            None
        }
    }

    /// The Err a session sends before the Final of the query `rid`, of `qos`, whose answer it could
    /// not send whole, so its requester does not take what came for the whole: it names what
    /// [`Self::refusal`] names. `None` in a build that writes no Err (`query-reply-err`).
    pub const fn cut(rid: crate::wire_id::RequestId, qos: QosLevel) -> Option<Self> {
        #[cfg(feature = "query-reply-err")]
        return Some(Self::of_session(
            rid,
            qos,
            &ErrParts {
                encoding: None,
                payload: Self::CUT_PAYLOAD,
            },
        ));
        #[cfg(not(feature = "query-reply-err"))]
        {
            let _ = (rid, qos);
            None
        }
    }

    /// The Err of the session's own to the query `rid`, of `qos`: no key and no responder.
    #[cfg(feature = "query-reply-err")]
    const fn of_session(
        rid: crate::wire_id::RequestId,
        qos: QosLevel,
        error: &'a ErrParts<'a>,
    ) -> Self {
        Self::new(rid, "", None, qos, PartsKind::Err { error })
    }

    /// The Err that stands in the place of this reply where its own bytes cannot be written: of
    /// the same envelope (request, key, responder, QoS), its payload
    /// `Self::UNWRITABLE_PAYLOAD`, so the query's requester reads a failure rather than a reply
    /// that never comes. `None` where the session refuses such a reply to its replier instead
    /// (`form`, by its `unwritable-reply`), for an Err, in whose place nothing stands, and in a
    /// build that writes no Err (`query-reply-err`).
    pub fn err_in_place(self, form: crate::policy::ErrForm) -> Option<Self> {
        let kind = *self.kind.err_in_place(form)?;
        Some(Self { kind, ..self })
    }

    /// The Err that stands in the place of this reply where a session refuses it for its length: of
    /// the same request, key and QoS, and of no responder, whose own length may be the one refused.
    /// Its payload says that the answer was cut short, so the query's requester does not take what
    /// came for the whole. `None` in a build that writes no Err (`query-reply-err`).
    pub const fn cut_in_place(&self) -> Option<Self> {
        #[cfg(feature = "query-reply-err")]
        return Some(Self {
            responder: None,
            kind: PartsKind::Err {
                error: &ErrParts {
                    encoding: None,
                    payload: Self::CUT_PAYLOAD,
                },
            },
            ..*self
        });
        #[cfg(not(feature = "query-reply-err"))]
        None
    }

    /// What tells this reply from another its responder makes, whichever turn it makes it in: a print,
    /// under the session's `key`, of its key, its kind and all it states, by which a session knows one
    /// it refused as it is made again ([`crate::query_rows::FinalHolds::reply_went`]). A stamp the
    /// session minted for it is none of it, each turn being given one of its own.
    // Out of line: every reply refused, and each made after one, is told apart by this one body.
    #[inline(never)]
    pub fn print(&self, key: ReplyKey) -> ReplyPrint {
        let mut of = Fields(Sip128::new(key.0));
        of.bytes(self.keyexpr.as_bytes());
        of.number(u32::from(self.qos.raw));
        match &self.kind {
            PartsKind::Reply { answer, .. } => {
                of.number(0);
                of.run(answer.body.payload());
                of.run(answer.attachment);
                #[cfg(feature = "storage-profile")]
                {
                    if let Some(encoding) = &answer.encoding {
                        of.number(encoding.packed_id);
                        of.run(encoding.schema);
                    }
                    if let Some(stamp) = &answer.timestamp {
                        of.bytes(&stamp.time.to_le_bytes());
                        of.bytes(stamp.zid);
                    }
                    if let Some(source) = answer.source_info {
                        of.bytes(source.zid());
                        of.number(source.eid());
                        of.number(source.sn());
                    }
                }
            }
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err { error } => {
                of.number(1);
                of.bytes(error.payload);
                if let Some((id, schema)) = error.encoding {
                    of.number(id);
                    of.run(schema.map(ReplyRun::of));
                }
            }
        }
        ReplyPrint::of(of.0.finish())
    }

    /// The lengths a reply's payload bound (`MAX_REPLY_PAYLOAD_BYTES`) is read on: its payload's,
    /// none for a Del or for a buffer of shared memory, which is not copied, and its attachment's.
    /// What a reply is refused by as too large ([`ReplyBounds`]).
    pub fn bounded_lengths(&self) -> (usize, usize) {
        match &self.kind {
            PartsKind::Reply {
                answer: AnswerParts {
                    body, attachment, ..
                },
                ..
            } => (
                match body {
                    PartsBody::Put(payload) => payload.len(),
                    PartsBody::Del => 0,
                    #[cfg(feature = "transport-shm")]
                    PartsBody::Shared(_) => 0,
                },
                attachment.map_or(0, |attachment| attachment.len()),
            ),
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: ErrParts { payload, .. },
            } => (payload.len(), 0),
        }
    }
}

/// The key a session's reply prints are taken under ([`ReplyParts::print`]), its own for its life: which
/// replies would share a print is then nothing a program or a peer can choose.
#[derive(Clone, Copy, Default)]
pub struct ReplyKey([u64; 2]);

impl ReplyKey {
    /// The key of a session that drew none.
    pub const NONE: Self = Self([0; 2]);

    /// A key of `entropy`, or [`Self::NONE`] where the source gives none: a print of 128 bits tells the
    /// replies of a program that means no harm apart under any key, so no open is refused for it.
    pub fn draw(entropy: &mut dyn crate::entropy::EntropySource) -> Self {
        let mut half = || entropy.try_next_u64();
        match (half(), half()) {
            (Ok(low), Ok(high)) => Self([low, high]),
            _ => Self::NONE,
        }
    }
}

/// A print of 128 bits of all a reply states ([`ReplyParts::print`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyPrint([u32; 4]);

impl ReplyPrint {
    /// The print of no reply.
    pub(crate) const NONE: Self = Self([0; 4]);

    pub(crate) const fn of([low, high]: [u64; 2]) -> Self {
        if low == 0 && high == 0 {
            return Self([1, 0, 0, 0]);
        }
        Self([
            low as u32,
            low.wrapping_shr(32) as u32,
            high as u32,
            high.wrapping_shr(32) as u32,
        ])
    }
}

/// The fields a reply's print is taken of ([`ReplyParts::print`]), each behind what tells it from the
/// next.
struct Fields(Sip128);

impl Fields {
    fn number(&mut self, number: u32) {
        self.0.write(&number.to_le_bytes());
    }

    /// `run`, behind its length, and nothing told apart from an empty one.
    fn run(&mut self, run: Option<ReplyRun<'_>>) {
        self.number(run.map_or(u32::MAX, |run| run.len() as u32));
        if let Some(run) = run {
            run.each(crate::thin_call::OnBytes::new(&mut |bytes| {
                self.0.write(bytes)
            }));
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.run(Some(ReplyRun::of(bytes)));
    }
}

/// The longest `zid` a timestamp or a responder identity carries on the wire.
const ZID_BYTES: usize = 16;

/// What a query's dispatch tells of the `Final` each Request owes to the rows of the queries a
/// session answers ([`FinalHolds`](crate::query_rows::FinalHolds)), however its keeper reaches
/// them: directly ([`LinkRows`](crate::query_rows::LinkRows)), behind an engine's lock of its
/// plane, or with a release a runtime stages behind the handlers. Each Request that may owe one
/// arrives once, before anything runs for it, and leaves owing it or closed ([`Arrival`]).
pub trait RequestFinals {
    /// A request `rid` that may owe a `Final` arrives: whether it is taken, `false` with its
    /// refusal counted, before anything runs for it. One asked again (its owned projection
    /// dispatched after its lent form was refused) is taken again and holds nothing more.
    fn arrive(&mut self, rid: crate::wire_id::RequestId) -> bool;

    /// [`Self::arrive`] for a request whose `Final` would carry `qos`, a query's with the replies
    /// it accepts (`accept`, none for a publication): a keeper that keeps what each reply is built
    /// from in the request's row writes it in the hold that takes the row. Provided as
    /// [`Self::arrive`], which keeps nothing of it.
    fn arrive_asked(
        &mut self,
        rid: crate::wire_id::RequestId,
        accept: Option<crate::reply_acceptance::ReplyKeyExpr>,
        qos: QosLevel,
    ) -> bool {
        let _ = (accept, qos);
        self.arrive(rid)
    }

    /// The request `rid`, taken by [`Self::arrive`], owes its `Final`, carrying `qos`.
    fn owe_final(&mut self, rid: crate::wire_id::RequestId, qos: QosLevel);

    /// The query `rid`, taken by [`Self::arrive`], names a key the session does not know and was asked
    /// of nobody; it owes its `Final`, carrying `qos`, all the same ([`Self::owe_final`]). Where the
    /// requester may have declared that key, `missed` as the tables say
    /// (`PeerSpaceView::may_miss_an_id`) or as the link that may lose a declaration does, a keeper that
    /// can tells it so ahead of that `Final`, which alone reads as an answer of nothing. A key it never
    /// declared is ended by the `Final` alone, as zenoh ends it.
    fn unread(&mut self, rid: crate::wire_id::RequestId, qos: QosLevel, missed: bool) {
        let _ = missed;
        self.owe_final(rid, qos);
    }

    /// The request `rid`, taken by [`Self::arrive`], owes no `Final` after all: dropped whole
    /// (a value that cannot be read, a Request the codec refuses) or not answered by the
    /// session's rule for a key that resolves nowhere.
    fn close(&mut self, rid: crate::wire_id::RequestId);

    /// The request `rid`, taken by [`Self::arrive`], left its dispatch neither owing its `Final`
    /// nor closed ([`Arrival`]): a defect of the dispatch, counted where the keeper counts, and the
    /// `Final` owed with the default QoS so the requester is answered rather than left to time out.
    fn forget(&mut self, rid: crate::wire_id::RequestId);

    /// The request `rid`, whose `Final` would carry `qos`, was refused ([`Self::arrive`]
    /// answered `false`): whether the dispatch goes on with it ([`Arrival::answering`]), for a
    /// keeper that answers it once its key was read and what it reaches is known. It holds no
    /// row, and is told owing or closed as one taken is. Provided as `false`: the query is refused
    /// unanswered, as zenoh-pico refuses one it cannot build.
    fn refused(&mut self, rid: crate::wire_id::RequestId, qos: QosLevel) -> bool {
        let _ = (rid, qos);
        false
    }
}

/// A request a dispatch took ([`RequestFinals::arrive`]), which the dispatch must leave owing its
/// `Final` or closed: one dropped with neither is forgotten ([`RequestFinals::forget`]), counted
/// and owed its `Final`, and a debug build stops at the defect. A walk that holds the query past
/// the dispatch takes the obligation with it ([`Self::hand_on`]).
#[must_use = "a request taken owes its Final or is closed; dropping it forgets it"]
pub struct Arrival<'f, F: RequestFinals + ?Sized> {
    finals: &'f mut F,
    rid: crate::wire_id::RequestId,
}

impl<'f, F: RequestFinals + ?Sized> Arrival<'f, F> {
    /// The request `rid` arrives at `finals`: its arrival, `None` with its refusal counted.
    pub fn of(finals: &'f mut F, rid: crate::wire_id::RequestId) -> Option<Self> {
        if !finals.arrive(rid) {
            return None;
        }
        Some(Self { finals, rid })
    }

    /// [`Self::of`] for a request whose `Final` would carry `qos`: one refused is told to
    /// `finals` with that QoS ([`RequestFinals::refused`]), and arrives all the same for a keeper
    /// that answers it.
    pub fn answering(
        finals: &'f mut F,
        rid: crate::wire_id::RequestId,
        qos: QosLevel,
    ) -> Option<Self> {
        Self::asked(finals, rid, None, qos)
    }

    /// [`Self::answering`] taken by [`RequestFinals::arrive_asked`], a query's with the replies it
    /// accepts (`accept`): one body for every request a dispatch takes, so a dispatch of both
    /// kinds inlines one.
    pub fn asked(
        finals: &'f mut F,
        rid: crate::wire_id::RequestId,
        accept: Option<crate::reply_acceptance::ReplyKeyExpr>,
        qos: QosLevel,
    ) -> Option<Self> {
        if !finals.arrive_asked(rid, accept, qos) && !finals.refused(rid, qos) {
            return None;
        }
        Some(Self { finals, rid })
    }

    /// The request `rid`, of a body that takes nothing as it arrives, which its dispatch still
    /// leaves owing its `Final` or closed as one taken is.
    pub fn untaken(finals: &'f mut F, rid: crate::wire_id::RequestId) -> Self {
        Self { finals, rid }
    }

    // Each of the four below ends the arrival with its drop left out, so a dispatch that ends
    // every arrival it takes holds no body of one forgotten.

    /// The request owes its `Final`, carrying `qos`.
    pub fn owe_final(self, qos: QosLevel) {
        let mut ended = core::mem::ManuallyDrop::new(self);
        let rid = ended.rid;
        ended.finals.owe_final(rid, qos);
    }

    /// The query names a key the session does not know, and owes its `Final`, carrying `qos`
    /// ([`RequestFinals::unread`]).
    #[cold]
    pub fn unread(self, qos: QosLevel, missed: bool) {
        let mut ended = core::mem::ManuallyDrop::new(self);
        let rid = ended.rid;
        ended.finals.unread(rid, qos, missed);
    }

    /// The request owes no `Final` after all.
    pub fn close(self) {
        let mut ended = core::mem::ManuallyDrop::new(self);
        let rid = ended.rid;
        ended.finals.close(rid);
    }

    /// The request leaves this dispatch still owing what it owes: to the walk of a query held
    /// past it, which owes the `Final` once the walk is over, or to the owned projection of a
    /// Request the lent form refused, which arrives again and owes it there.
    pub fn hand_on(self) {
        core::mem::forget(self);
    }
}

impl<F: RequestFinals + ?Sized> Drop for Arrival<'_, F> {
    fn drop(&mut self) {
        self.finals.forget(self.rid);
        // A drop while a panic unwinds is not the dispatch's defect, and a second panic would
        // abort the unwinding. Only `std` unwinds a panic, so where one can unwind `std` is there
        // to say whether one is; where a panic aborts none ever unwinds, and a release build
        // asserts nothing.
        #[cfg(all(debug_assertions, panic = "unwind"))]
        let unwinding = std::thread::panicking();
        #[cfg(not(all(debug_assertions, panic = "unwind")))]
        let unwinding = false;
        debug_assert!(
            unwinding,
            "a dispatch left request {} neither owing its Final nor closed",
            self.rid
        );
    }
}

/// What the bounds of [`ReplyBounds`] refused since they were held, by why.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReplyRefusals {
    /// Replies whose payload, or attachment, was longer than the payload bound
    /// (`MAX_REPLY_PAYLOAD_BYTES`, [`ReplyBounds`]).
    pub payload_too_large: u32,
}

/// The bound a reply is held to: how many bytes the payload of one, and its attachment, may take
/// (`MAX_REPLY_PAYLOAD_BYTES`), as the creator of the session resolved it. Taken out of the
/// session's snapshot once ([`Self::of`]), so a reply a runtime writes outside the session's lock
/// is held as one written under it is. Where the build allows the limit one value it holds no
/// byte.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReplyBounds {
    payload: crate::limits::MaxReplyPayloadBytesHeld,
}

impl ReplyBounds {
    /// The build's bound: what a session that no snapshot reached holds.
    pub const BUILD: Self = Self {
        payload: crate::limits::MaxReplyPayloadBytesHeld::build_default(),
    };

    /// No bound stated yet: all zero bytes, which admit no reply where the build leaves a bound
    /// to be stated. What a session slot in a `static` holds until its creator states the
    /// session's.
    pub const UNSTATED: Self = Self {
        payload: crate::limits::MaxReplyPayloadBytesHeld::UNSTATED,
    };

    /// The bound `limits` states.
    pub const fn of(limits: &crate::limits::SessionLimits) -> Self {
        Self {
            payload: limits.max_reply_payload_bytes_held(),
        }
    }

    /// The most bytes of payload, and of attachment, one reply written on the policy `P` may
    /// take: the stated bound, and on a policy that enforces its capacity no more than the
    /// build's value as well, since what that policy holds a reply in (a held reply's row, a
    /// batch it is encoded into) is sized for the build's value whatever the profile lets a
    /// statement raise the bound to.
    const fn payload_most<P: Storage>(self) -> Quota {
        let stated = self.payload.get();
        if P::ENFORCES_CAPACITY {
            stated.tighter(Quota::at_most(caps::MAX_REPLY_PAYLOAD_BYTES))
        } else {
            stated
        }
    }

    /// Whether the reply `parts` describes is within these bounds as the policy `P` holds it,
    /// or [`ReplyError::PayloadTooLarge`]: the bounds a peer's query must not be able to move,
    /// the payload and attachment lengths the session states, on every policy, and the identity
    /// lengths the wire can carry, on the fixed one. The growable policy has no identity cap, and
    /// no payload cap until one is stated. The one check a reply's length is refused by
    /// ([`crate::reply_pass::ReplyPass`]).
    pub(crate) fn admit<P: Storage>(self, parts: &ReplyParts<'_>) -> Result<(), ReplyError> {
        let (payload_len, attachment_len) = parts.bounded_lengths();
        let payload_most = self.payload_most::<P>();
        let identity_too_long = parts
            .responder
            .is_some_and(|(zid, _)| zid.len() > ZID_BYTES)
            || parts
                .kind
                .timestamp()
                .is_some_and(|stamp| stamp.zid.len() > ZID_BYTES);
        if !payload_most.admits(payload_len)
            || !payload_most.admits(attachment_len)
            || (P::ENFORCES_CAPACITY && identity_too_long)
        {
            return Err(ReplyError::PayloadTooLarge);
        }
        Ok(())
    }
}

/// Where a responder writes each reply it is handed: the one seam a queryable's answer leaves
/// through, so a responder holds whatever its session writes replies with behind one reference
/// (a pass that writes each onward as it is made, [`crate::reply_pass::ReplyPass`], or one that
/// refuses every reply made where none may leave, [`crate::reply_pass::NoReplyUnderLock`]).
pub trait StagesReplies {
    /// Write one reply, or refuse it: a payload past the bound
    /// ([`ReplyError::PayloadTooLarge`]), or a reply with no route from where it was made.
    /// Asked with the reply still BORROWED, so a refusal costs nothing, not even a record that
    /// is then dropped, and by reference, so no writer on the way to the link holds a copy of the
    /// parts in its frame.
    fn stage_reply(&mut self, parts: &ReplyParts<'_>) -> Result<(), ReplyError>;

    /// Whether the queryable a dispatch comes to next is asked, one that may be asked the same query
    /// again where `again` ([`QuerySink::answers_again`](crate::query_sink::QuerySink::answers_again)):
    /// always but where an earlier dispatch of the query, or this one, left it at an answer
    /// (`answer_place`).
    #[cfg(wz_requests_stay)]
    fn asks(&mut self, again: bool) -> bool {
        let _ = again;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::Static;

    /// A reply of two bytes.
    const OK: &AnswerParts<'static> = &AnswerParts::put(b"ok");

    /// `answer` on `"a/b"`, answered by `responder`.
    fn put<'a>(answer: &'a AnswerParts<'a>, responder: Option<(&'a [u8], u32)>) -> ReplyParts<'a> {
        ReplyParts::new(
            1,
            "a/b",
            responder,
            QosLevel::DEFAULT,
            PartsKind::Reply {
                answer,
                stamp: None,
            },
        )
    }

    /// A reply made twice has one print, the stamp minted for it aside, and any field of it that is
    /// another another print, as has the same reply under another session's key. Turned red by a print
    /// that leaves out one of them, or that reads the minted stamp.
    #[test]
    fn a_reply_is_told_from_another_by_each_thing_it_states() {
        const KEY: ReplyKey = ReplyKey([1, 2]);
        let stamped = |answer, time| {
            let stamp = ReplyStamp::new(time, &[1]).expect("a zid of one byte");
            let mut parts = put(answer, None);
            parts.kind = PartsKind::Reply {
                answer,
                stamp: Some(&stamp),
            };
            parts.print(KEY)
        };
        let of = put(OK, None).print(KEY);
        assert_ne!(of, put(OK, None).print(ReplyKey::NONE), "another key");
        assert_eq!(of, stamped(OK, 1), "made again, its stamp another");
        assert_eq!(stamped(OK, 1), stamped(OK, 2));
        let mut others = std::vec![of];
        let mut elsewhere = put(OK, None);
        elsewhere.keyexpr = "a/c";
        others.push(elsewhere.print(KEY));
        let mut express = put(OK, None);
        express.qos.raw ^= 0x10;
        others.push(express.print(KEY));
        let with = |change: &dyn Fn(&mut AnswerParts<'static>)| {
            let mut answer = *OK;
            change(&mut answer);
            put(&answer, None).print(KEY)
        };
        others.push(with(&|a| a.body = PartsBody::Put(ReplyRun::of(b"on"))));
        others.push(with(&|a| a.body = PartsBody::Put(ReplyRun::of(b""))));
        others.push(with(&|a| a.body = PartsBody::Del));
        others.push(with(&|a| a.attachment = Some(ReplyRun::of(b""))));
        others.push(with(&|a| {
            a.body = PartsBody::Put(ReplyRun::of(b"o"));
            a.attachment = Some(ReplyRun::of(b"k"));
        }));
        #[cfg(feature = "storage-profile")]
        {
            const ZID: &[u8] = &[1];
            let typed = |schema| ReplyEncoding {
                packed_id: 4,
                schema,
            };
            others.push(with(&|a| a.encoding = Some(typed(None))));
            others.push(with(&|a| {
                a.encoding = Some(typed(Some(ReplyRun::of(b"s"))))
            }));
            for time in [1, 2] {
                others.push(with(&|a| {
                    a.timestamp = Some(TimestampParts { time, zid: ZID });
                }));
            }
            let sources = [(1, 1), (1, 2), (2, 1)];
            let sources = sources.map(|(eid, sn)| crate::sample::SourceInfo::new(ZID, eid, sn));
            for source in &sources {
                let mut answer = *OK;
                answer.source_info = Some(source);
                others.push(put(&answer, None).print(KEY));
            }
        }
        #[cfg(feature = "query-reply-err")]
        for encoding in [None, Some((4, None)), Some((4, Some(&b"s"[..])))] {
            let error = ErrParts {
                encoding,
                payload: b"ok",
            };
            let mut parts = put(OK, None);
            parts.kind = PartsKind::Err { error: &error };
            others.push(parts.print(KEY));
        }
        for (at, print) in others.iter().enumerate() {
            assert!(!others[..at].contains(print), "each is told from the rest");
        }
    }

    /// An Err goes at the QoS its form states: under `data-block` at the data priority, blocking
    /// and not express whatever the query asked, under `query` at the query's; a reply that is not
    /// an Err goes at the query's under either. A value the build's domain leaves out is read as
    /// the build's. Turned red by `with_err_form` leaving an Err's QoS
    /// under `data-block`, or setting it on a reply.
    #[cfg(feature = "query-reply-err")]
    #[test]
    fn an_err_goes_at_the_qos_its_form_states() {
        use crate::policy::{ErrForm, ReplyErrKey, ReplyErrQos};
        use crate::qos::{CongestionControl, Priority};
        let asked = QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true);
        let err = ReplyParts::new(
            1,
            "a/b",
            None,
            asked,
            PartsKind::Err {
                error: &ErrParts {
                    encoding: None,
                    payload: b"no",
                },
            },
        );
        let form = |qos| ErrForm {
            key: ReplyErrKey::QueryKey,
            qos,
            ..ErrForm::default()
        };
        for qos in [ReplyErrQos::DataBlock, ReplyErrQos::Query] {
            let went = err.with_err_form(form(qos)).qos;
            if crate::policy_binding::in_build(qos) == ReplyErrQos::DataBlock {
                assert_eq!(went.priority(), Priority::DEFAULT, "{qos:?}");
                assert_eq!(went.congestion(), CongestionControl::Block, "{qos:?}");
                assert!(!went.is_express(), "{qos:?}");
            } else {
                assert_eq!(went, asked, "{qos:?}");
            }
        }
        let reply = ReplyParts {
            qos: asked,
            ..put(OK, None)
        };
        assert_eq!(reply.with_err_form(form(ReplyErrQos::DataBlock)).qos, asked);
    }

    /// The wire's form read where the parts lie is the one `with_err_form` copies them into, and an
    /// Err in a reply's place is the one `err_in_place` makes: the same key, QoS and kind, over the
    /// request the parts state. An Err has none in its place, nor has a reply where the session
    /// refuses the one it cannot write. Turned red by an `on_wire` or an `err_on_wire` that reads the
    /// key or the QoS of the parts, or the reply's kind for its Err's, or by an Err under `refuse`.
    #[cfg(feature = "query-reply-err")]
    #[test]
    fn the_wire_form_read_in_place_is_the_copied_one() {
        use crate::policy::{ErrForm, ReplyErrKey, ReplyErrQos, UnwritableReply};
        use crate::policy_binding::PolicyValue as _;
        use crate::qos::{CongestionControl, Priority};
        let same = |read: WireReply<'_>, copied: ReplyParts<'_>| {
            assert_eq!(read.parts.rid, copied.rid);
            assert_eq!(read.keyexpr, copied.keyexpr);
            assert_eq!(read.qos, copied.qos);
            match (read.kind, &copied.kind) {
                (
                    PartsKind::Err {
                        error: ErrParts { encoding, payload },
                    },
                    PartsKind::Err {
                        error:
                            ErrParts {
                                encoding: copied_encoding,
                                payload: copied_payload,
                            },
                    },
                ) => {
                    assert_eq!(encoding.is_some(), copied_encoding.is_some());
                    assert_eq!(payload, copied_payload);
                }
                (PartsKind::Reply { .. }, PartsKind::Reply { .. }) => {}
                _ => panic!("one is an Err and the other is not"),
            }
        };
        let reply = ReplyParts {
            qos: QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true),
            ..put(OK, None)
        };
        let err = ReplyParts {
            kind: PartsKind::Err {
                error: &ErrParts {
                    encoding: None,
                    payload: b"no",
                },
            },
            ..reply
        };
        for key in [ReplyErrKey::QueryKey, ReplyErrKey::Empty] {
            for qos in [ReplyErrQos::DataBlock, ReplyErrQos::Query] {
                for unwritable in UnwritableReply::ALL.iter().copied() {
                    if !UnwritableReply::DOMAIN.contains(unwritable) {
                        continue;
                    }
                    let form = ErrForm {
                        key,
                        qos,
                        unwritable,
                    };
                    same(reply.on_wire(form), reply.with_err_form(form));
                    same(err.on_wire(form), err.with_err_form(form));
                    let in_place = reply.err_in_place(form);
                    assert_eq!(
                        in_place.is_some(),
                        unwritable == UnwritableReply::AnswerErr,
                        "{unwritable:?}"
                    );
                    assert_eq!(reply.err_on_wire(form).is_some(), in_place.is_some());
                    if let (Some(read), Some(copied)) = (reply.err_on_wire(form), in_place) {
                        same(read, copied.with_err_form(form));
                    }
                    assert!(err.err_on_wire(form).is_none(), "an Err has none");
                }
            }
        }
    }

    /// A build that writes no Err has none to stand in a reply's place. Turned red by an
    /// `err_on_wire` that answers the reply itself.
    #[cfg(not(feature = "query-reply-err"))]
    #[test]
    fn a_build_without_errs_has_none_in_a_replys_place() {
        use crate::policy::{ErrForm, UnwritableReply};
        let form = ErrForm {
            unwritable: UnwritableReply::AnswerErr,
            ..ErrForm::default()
        };
        assert!(put(OK, None).err_on_wire(form).is_none());
    }

    /// A reply goes with its answer's own timestamp, whatever was minted beside it, and with the
    /// minted one where its answer states none; an Err goes with none. Turned red by a
    /// `PartsKind::timestamp` that reads the minted one first, or none of it.
    #[test]
    fn a_reply_goes_with_its_answers_timestamp_or_the_one_minted_for_it() {
        let minted = ReplyStamp::new(7, &[2]).expect("one byte is an identity");
        let own = TimestampParts { time: 5, zid: &[1] };
        let body = PartsBody::Put(crate::byte_run::ReplyRun::of(b"ok"));
        let stated = AnswerParts::stated(body, None, Some(own), None, None);
        let time = |kind: PartsKind<'_>| kind.timestamp().map(|stamp| (stamp.time, stamp.zid[0]));
        let of = |answer, stamp| PartsKind::Reply { answer, stamp };
        assert_eq!(time(of(&stated, Some(&minted))), Some((5, 1)));
        assert_eq!(time(of(&stated, None)), Some((5, 1)));
        assert_eq!(time(of(OK, Some(&minted))), Some((7, 2)));
        assert_eq!(time(of(OK, None)), None);
        #[cfg(feature = "query-reply-err")]
        assert_eq!(
            time(PartsKind::Err {
                error: &ErrParts {
                    encoding: None,
                    payload: b"no",
                },
            }),
            None
        );
    }

    /// What a keeper of Finals was told of each Request, in order.
    #[derive(Default)]
    struct Told {
        rows: usize,
        /// Whether a request refused is gone on with.
        answers: bool,
        arrived: alloc::vec::Vec<crate::wire_id::RequestId>,
        refused: alloc::vec::Vec<(crate::wire_id::RequestId, QosLevel)>,
        owed: alloc::vec::Vec<(crate::wire_id::RequestId, QosLevel)>,
        closed: alloc::vec::Vec<crate::wire_id::RequestId>,
    }

    impl RequestFinals for Told {
        fn arrive(&mut self, rid: crate::wire_id::RequestId) -> bool {
            if self.arrived.len() == self.rows {
                return false;
            }
            self.arrived.push(rid);
            true
        }

        fn owe_final(&mut self, rid: crate::wire_id::RequestId, qos: QosLevel) {
            self.owed.push((rid, qos));
        }

        fn close(&mut self, rid: crate::wire_id::RequestId) {
            self.closed.push(rid);
        }

        fn forget(&mut self, _rid: crate::wire_id::RequestId) {}

        fn refused(&mut self, rid: crate::wire_id::RequestId, qos: QosLevel) -> bool {
            self.refused.push((rid, qos));
            self.answers
        }
    }

    /// A request taken by `Arrival::answering` is taken as `Arrival::of` takes it, and one refused
    /// is told to its keeper with the QoS its Final would carry; `Arrival::of` tells nothing past
    /// the refusal. Turned red by an `answering` that tells a request taken, or drops the QoS.
    #[test]
    fn a_refused_request_is_told_to_its_keeper_with_its_finals_qos() {
        let block = crate::declare_ext_qos::QOS_DECLARE;
        let mut finals = Told {
            rows: 1,
            ..Told::default()
        };
        Arrival::answering(&mut finals, 1, block)
            .expect("CONTROL: the one row takes the first")
            .close();
        assert!(Arrival::answering(&mut finals, 2, block).is_none());
        assert!(Arrival::of(&mut finals, 3).is_none());
        assert_eq!(finals.arrived, [1]);
        assert_eq!(finals.refused, [(2, block)], "told once, with its QoS");
    }

    /// A query on a key the session does not know owes its Final once, at its QoS, of a keeper with no
    /// word for its requester. Turned red by an `unread` that ends the arrival owing nothing, or drops
    /// the QoS.
    #[test]
    fn a_query_on_an_unread_key_owes_its_final_all_the_same() {
        let block = crate::declare_ext_qos::QOS_DECLARE;
        let mut finals = Told {
            rows: 1,
            ..Told::default()
        };
        Arrival::of(&mut finals, 5)
            .expect("the one row takes it")
            .unread(block, true);
        assert_eq!(finals.owed, [(5, block)]);
        assert!(finals.closed.is_empty(), "ended once");
    }

    /// A query taken by `Arrival::asked` is taken as `Arrival::of` takes it by a keeper that keeps
    /// nothing of its replies, and one refused is told with its QoS as `Arrival::answering` tells
    /// it. Turned red by an `asked` that skips the arrival, or drops the refused one's QoS.
    #[test]
    fn a_query_asked_is_taken_as_any_request_by_a_keeper_of_none_of_it() {
        use crate::reply_acceptance::ReplyKeyExpr;
        let block = crate::declare_ext_qos::QOS_DECLARE;
        let mut finals = Told {
            rows: 1,
            ..Told::default()
        };
        Arrival::asked(&mut finals, 1, Some(ReplyKeyExpr::Any), block)
            .expect("CONTROL: the one row takes the first")
            .close();
        assert!(Arrival::asked(&mut finals, 2, Some(ReplyKeyExpr::MatchingQuery), block).is_none());
        assert_eq!(finals.arrived, [1]);
        assert_eq!(finals.refused, [(2, block)], "told once, with its QoS");
    }

    /// A request refused by a keeper that answers it arrives all the same, told to the keeper once
    /// and ended there as one taken is; `Arrival::of`, which tells no keeper, takes none so. Turned
    /// red by a refusal that ends the dispatch whatever its keeper said.
    #[test]
    fn a_refused_request_goes_on_where_its_keeper_answers_it() {
        let block = crate::declare_ext_qos::QOS_DECLARE;
        let mut finals = Told {
            answers: true,
            ..Told::default()
        };
        Arrival::answering(&mut finals, 7, block)
            .expect("gone on with")
            .close();
        assert!(Arrival::of(&mut finals, 8).is_none(), "CONTROL: told none");
        assert!(finals.arrived.is_empty(), "no row was taken");
        assert_eq!(finals.refused, [(7, block)]);
        assert_eq!(finals.closed, [7]);
    }

    /// The Err of a refused query, and of an answer cut short, names its request and its QoS, no key
    /// and no responder, and is written so whichever key the session's Errs name, each with its own
    /// cause. Turned red by one that names a key, or that tells the other's cause.
    #[cfg(feature = "query-reply-err")]
    #[test]
    fn an_err_of_the_sessions_names_its_request_alone() {
        let block = crate::declare_ext_qos::QOS_DECLARE;
        for (err, cause) in [
            (ReplyParts::refusal(7, block), ReplyParts::REFUSAL_PAYLOAD),
            (ReplyParts::cut(7, block), ReplyParts::CUT_PAYLOAD),
        ] {
            let err = err.expect("a build that writes an Err");
            assert_eq!((err.rid, err.qos, err.responder), (7, block, None));
            assert!(matches!(err.kind, PartsKind::Err { error } if error.payload == cause));
            assert!(WireReply::of(&err).is_keyless_err());
        }
    }

    /// The bound a `static` session slot holds is zero bytes until the slot's open states the
    /// session's. Turned red by a bound whose unstated value is not the zeroed one.
    #[test]
    fn unstated_bounds_are_the_zero_bytes_a_static_slot_holds() {
        // SAFETY: the bound is a `Limited`, one word or none, of which zero is a value.
        let zero_bounds = unsafe { core::mem::zeroed::<ReplyBounds>() };
        assert_eq!(ReplyBounds::UNSTATED, zero_bounds);
    }

    /// On the policy that enforces its capacity, an identity longer than the wire carries and a
    /// payload past the build's value are refused whatever was stated, and a reply within both is
    /// admitted. Turned red by `admit` dropping either check, or refusing a reply that fits.
    #[test]
    fn the_fixed_policy_refuses_what_the_wire_or_the_build_cannot_hold() {
        let long_zid = [0u8; ZID_BYTES + 1];
        let fits = [0u8; ZID_BYTES];
        assert_eq!(
            ReplyBounds::BUILD.admit::<Static>(&put(OK, Some((&fits, 1)))),
            Ok(())
        );
        assert_eq!(
            ReplyBounds::BUILD.admit::<Static>(&put(OK, Some((&long_zid, 1)))),
            Err(ReplyError::PayloadTooLarge)
        );
        #[cfg(feature = "alloc")]
        {
            let past = alloc::vec![0u8; caps::MAX_REPLY_PAYLOAD_BYTES + 1];
            assert_eq!(
                ReplyBounds::BUILD.admit::<Static>(&put(&AnswerParts::put(&past), None)),
                Err(ReplyError::PayloadTooLarge)
            );
            assert_eq!(
                ReplyBounds::BUILD.admit::<crate::bounded::Heap>(&put(OK, Some((&long_zid, 1)))),
                Ok(()),
                "the growable policy holds no identity cap"
            );
        }
    }
}
