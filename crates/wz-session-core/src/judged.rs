// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The facts of one message the interceptor chain judges: what kind of message it is and which arm
//! its body is, the key it names, the QoS it carries and the reliability of the frame it rides, and
//! the bytes of its payload and attachment. Nothing else a policy reads.
//!
//! The chain depends on these facts and not on a message type, so one chain judges a record the
//! receive lent where its frame lies and a message wz holds whole (one it builds to send, or one a
//! router forwards), and the two are told apart by nothing but the constructor that read them:
//! [`JudgedFacts::of_record`] and [`JudgedFacts::of_message`]. Both read each fact by the rule the
//! receive and the send already read it by, so a message judged on either side is judged alike.
//!
//! The key is kept as the parts its wire form carries ([`JudgedKey`]) and resolved only when a
//! policy asks, against the id spaces of whoever asks ([`JudgedKey::resolve_in`]).

use alloc::string::String;

use crate::bounded::Storage;
use crate::network_message::NetworkMessage;
use crate::sample::QosLevel;
use crate::wire_id::ExprId;
use crate::wireexpr_resolve::MappingSpaces;

/// The arm of a data body (a Push's, a Request's or a Reply's): a put, a delete, or a tag this
/// build cannot name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataArm {
    /// A Put.
    Put,
    /// A Delete.
    Delete,
    /// A body whose tag no arm names (the codec's `Default` arm).
    Other,
}

/// The arm of a Request's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestArm {
    /// A Query.
    Query,
    /// A Put routed as a request.
    Put,
    /// A Delete routed as a request.
    Delete,
    /// A body whose tag no arm names, or a Put or Delete arm a build without them reads as one.
    Other,
}

/// The arm of a Response's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyArm {
    /// A Reply carrying a Put.
    Put,
    /// A Reply carrying a Delete.
    Delete,
    /// An Err.
    Err,
    /// A body or a reply whose tag no arm names.
    Other,
}

/// What a Declare declares or retracts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclareArm {
    /// A key expression's id.
    Keyexpr,
    /// A subscriber.
    Subscriber,
    /// A queryable.
    Queryable,
    /// A liveliness token.
    Token,
    /// The end of the declarations answering an interest.
    Final,
    /// A body whose tag no arm names.
    Other,
}

/// The kind of a message and the arm its body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JudgedKind {
    /// A Push.
    Push(DataArm),
    /// A Request.
    Request(RequestArm),
    /// A Response.
    Response(ReplyArm),
    /// The end of a get's replies.
    ResponseFinal,
    /// A Declare: what it declares, and whether it retracts it.
    Declare {
        /// What is declared.
        arm: DeclareArm,
        /// Whether this is the retraction.
        undeclare: bool,
    },
    /// An Interest: its mode, and whether it asks for liveliness tokens.
    Interest {
        /// The current declarations are asked for (the `C` bit).
        current: bool,
        /// The future declarations are asked for (the `F` bit).
        future: bool,
        /// The body asks for tokens (its `to` bit); false for an Interest with no body.
        tokens: bool,
    },
    /// An Oam.
    Oam,
    /// A message of an id this build has no decoder for.
    Unknown,
}

/// The key a message names, as the parts its wire form carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JudgedKey<'a> {
    /// A wireexpr: its id (0 for none), its suffix, and whether the id is in the sender's space
    /// (`M=1`).
    Wire {
        /// The id.
        id: ExprId,
        /// The suffix, when the wireexpr carries one.
        suffix: Option<&'a str>,
        /// Whether the id names the sender's space.
        senders: bool,
    },
    /// The `ext_keyexpr` of a retraction: an id of the sender's and a suffix (empty for none).
    #[cfg(feature = "codec-declare")]
    Retracted {
        /// The id, 0 for a literal.
        id: ExprId,
        /// The suffix.
        suffix: &'a str,
    },
}

impl JudgedKey<'_> {
    /// The literal key these parts name in `spaces`, or `None` when an id is one the space it
    /// names does not hold, by the rule of the form that carried them
    /// ([`crate::wireexpr_resolve::resolve_parts_in`], `crate::wireexpr_resolve::resolve_ext_parts_in`).
    pub fn resolve_in<P: Storage, O: Storage>(
        &self,
        spaces: MappingSpaces<'_, P, O>,
    ) -> Option<String> {
        match *self {
            Self::Wire {
                id,
                suffix,
                senders,
            } => crate::wireexpr_resolve::resolve_parts_in(senders, id, suffix, spaces),
            #[cfg(feature = "codec-declare")]
            Self::Retracted { id, suffix } => {
                crate::wireexpr_resolve::resolve_ext_parts_in(id, suffix, spaces)
            }
        }
    }
}

/// The facts of one message a policy judges. Made by [`Self::of_record`] for a record the receive
/// lent, by [`Self::of_message`] for a message held whole, and by `Self::of_sent` for one a link or
/// a group sends written from its parts, and by nothing else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JudgedFacts<'a> {
    kind: JudgedKind,
    key: Option<JudgedKey<'a>>,
    qos: Option<QosLevel>,
    reliable: bool,
    payload_len: usize,
    attachment_len: usize,
}

impl<'a> JudgedFacts<'a> {
    /// The kind of the message and the arm its body is.
    pub fn kind(&self) -> JudgedKind {
        self.kind
    }

    /// The key the message names: a data message's and an Interest's wireexpr, a declaration's,
    /// a retraction's `ext_keyexpr`; `None` for a message that names none (an alias declaration,
    /// a `DeclareFinal`, a `ResponseFinal`, an Oam, an Interest with no body, a retraction that
    /// carries no key).
    pub fn key(&self) -> Option<JudgedKey<'a>> {
        self.key
    }

    /// The QoS a Push or a Request carries (the default when its chain holds none), `None` for a
    /// message that carries none a policy may set.
    pub fn qos(&self) -> Option<QosLevel> {
        self.qos
    }

    /// Whether the frame the message rides is reliable.
    pub fn reliable(&self) -> bool {
        self.reliable
    }

    /// The payload bytes: a Put's (the buffers its slices name, for a sliced one), a Query's value
    /// after its encoding, an Err's. 0 for any other message.
    pub fn payload_len(&self) -> usize {
        self.payload_len
    }

    /// The bytes of the attachment a Put, a Delete or a Query carries, 0 for none. Measured only
    /// by a build that reads attachments (`attachment-bytes`), and 0 in any other.
    pub fn attachment_len(&self) -> usize {
        self.attachment_len
    }

    /// A message with nothing a policy reads but its kind.
    fn bare(kind: JudgedKind, reliable: bool) -> Self {
        Self {
            kind,
            key: None,
            qos: None,
            reliable,
            payload_len: 0,
            attachment_len: 0,
        }
    }

    /// The facts of a message held whole, as wz builds one to send or a router holds one it
    /// forwards, on a frame of the given reliability.
    pub fn of_message(msg: &'a NetworkMessage, reliable: bool) -> Self {
        match msg {
            #[cfg(feature = "codec-push")]
            NetworkMessage::Push(push) => Self::of_push(push, reliable),
            #[cfg(feature = "codec-request")]
            NetworkMessage::Request(request) => Self::of_request(request, reliable),
            #[cfg(feature = "codec-response")]
            NetworkMessage::Response(response) => Self::of_response(response, reliable),
            #[cfg(feature = "codec-response-final")]
            NetworkMessage::ResponseFinal(_) => Self::bare(JudgedKind::ResponseFinal, reliable),
            #[cfg(feature = "codec-declare")]
            NetworkMessage::Declare(declare) => Self::of_declare(declare, reliable),
            NetworkMessage::Interest(interest) => Self::of_interest(interest, reliable),
            NetworkMessage::Oam(_) => Self::bare(JudgedKind::Oam, reliable),
            NetworkMessage::Unknown { .. } => Self::bare(JudgedKind::Unknown, reliable),
        }
    }

    /// These facts, naming `literal` as the message's key: the literal a group member's own alias
    /// resolves to (`multicast-declarations`), which a policy judges in place of an alias it holds
    /// no table for, as the owned form judged the member's key rewritten to its literal, and the
    /// literal a link's own declaration names, which the link's egress gate is handed in place of
    /// the id it sends.
    #[cfg(any(feature = "multicast-declarations", wz_egress_gate))]
    pub fn with_literal_key<'b>(self, literal: &'b str) -> JudgedFacts<'b>
    where
        'a: 'b,
    {
        let shorter: JudgedFacts<'b> = self;
        JudgedFacts {
            key: Some(JudgedKey::Wire {
                id: 0,
                suffix: Some(literal),
                senders: false,
            }),
            ..shorter
        }
    }

    /// The facts of a message a link or a group sends written from its parts, with no message
    /// built to read them off: its kind, the key it names as it is sent, and its frame's
    /// reliability. What a data message carries beside its key is added by [`Self::carrying`].
    #[cfg(all(
        wz_egress_gate,
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest"
        )
    ))]
    pub fn of_sent(kind: JudgedKind, key: Option<JudgedKey<'a>>, reliable: bool) -> Self {
        Self {
            key,
            ..Self::bare(kind, reliable)
        }
    }

    /// These facts, of a data message sent from its parts, with the QoS it carries, its payload's
    /// bytes and its attachment, measured only by a build that reads attachments, as
    /// [`Self::attachment_len`] says.
    #[cfg(all(wz_egress_gate, any(feature = "codec-push", feature = "codec-request")))]
    pub fn carrying(self, qos: QosLevel, payload_len: usize, attachment: &[u8]) -> Self {
        #[cfg(not(feature = "attachment-bytes"))]
        let _ = attachment;
        Self {
            qos: Some(qos),
            payload_len,
            #[cfg(feature = "attachment-bytes")]
            attachment_len: attachment.len(),
            #[cfg(not(feature = "attachment-bytes"))]
            attachment_len: 0,
            ..self
        }
    }

    /// The facts of a record the receive lent where its frame lies.
    pub fn of_record(record: &crate::driver_loop::InPlaceRecord<'_, 'a>) -> Self {
        let reliable = record.reliable();
        #[cfg(feature = "codec-push")]
        if let Some(push) = record.push() {
            return Self::of_push_view(push, reliable);
        }
        #[cfg(feature = "codec-request")]
        if let Some(request) = record.request() {
            return Self::of_request_view(request, reliable);
        }
        #[cfg(feature = "codec-response")]
        if let Some(response) = record.response() {
            return Self::of_response_view(response, reliable);
        }
        #[cfg(feature = "codec-declare")]
        if let Some(declare) = record.declare() {
            return Self::of_declare_view(declare, reliable);
        }
        #[cfg(feature = "codec-frame")]
        if let Some(interest) = record.interest() {
            return Self::of_interest_view(interest, reliable);
        }
        #[cfg(all(feature = "codec-frame", feature = "codec-response-final"))]
        if record.response_final().is_some() {
            return Self::bare(JudgedKind::ResponseFinal, reliable);
        }
        #[cfg(feature = "codec-frame")]
        if record.oam().is_some() {
            return Self::bare(JudgedKind::Oam, reliable);
        }
        Self::bare(JudgedKind::Unknown, reliable)
    }

    #[cfg(feature = "codec-push")]
    pub(crate) fn of_push(push: &'a crate::wire::PushOwned, reliable: bool) -> Self {
        use wz_codecs::push::PushOwnedVariant as B;
        let (arm, payload_len, attachment_len) = match &push.body {
            B::CodecZenohMsgPut(put) => (
                DataArm::Put,
                crate::put_payload::payload_len(put),
                put_attachment(put),
            ),
            B::CodecZenohMsgDel(del) => (DataArm::Delete, 0, del_attachment(&del.extensions)),
            B::Default { .. } => (DataArm::Other, 0, 0),
        };
        Self {
            kind: JudgedKind::Push(arm),
            key: Some(owned_key(&push.keyexpr.body)),
            qos: Some(crate::declare_ext_qos::read_push_qos(push)),
            reliable,
            payload_len,
            attachment_len,
        }
    }

    #[cfg(feature = "codec-push")]
    fn of_push_view(push: &wz_codecs::push::PushView<'a>, reliable: bool) -> Self {
        use wz_codecs::push::PushViewVariant as B;
        let (arm, payload_len, attachment_len) = match &push.body {
            B::CodecZenohMsgPut(put) => (
                DataArm::Put,
                crate::put_payload::view_payload_len(put),
                put_view_attachment(put),
            ),
            B::CodecZenohMsgDel(del) => (
                DataArm::Delete,
                0,
                attachment_len(
                    crate::ext_view::walked(del.extensions.as_option()),
                    crate::ext_header::body_ext_id::DEL_ATTACHMENT,
                ),
            ),
            B::Default { .. } => (DataArm::Other, 0, 0),
        };
        Self {
            kind: JudgedKind::Push(arm),
            key: Some(viewed_key(&push.keyexpr.body)),
            qos: Some(crate::declare_ext_qos::read_qos_of(
                crate::ext_view::walked(push.extensions.as_option()),
            )),
            reliable,
            payload_len,
            attachment_len,
        }
    }

    #[cfg(feature = "codec-request")]
    fn of_request(request: &'a crate::wire::RequestOwned, reliable: bool) -> Self {
        #[cfg(feature = "request-query")]
        use crate::held_list::HeldList;
        #[cfg(any(feature = "request-query", feature = "request-put-del"))]
        use wz_codecs::request::RequestOwnedVariant as B;
        let (arm, payload_len, attachment_len) = match &request.body {
            #[cfg(feature = "request-query")]
            B::CodecZenohQuery(query) => (
                RequestArm::Query,
                query
                    .extensions
                    .entries()
                    .map_or(0, crate::ext_view::query_value_payload_len),
                attachment_len(
                    query.extensions.entries().unwrap_or_default(),
                    crate::ext_header::body_ext_id::QUERY_ATTACHMENT,
                ),
            ),
            #[cfg(feature = "request-put-del")]
            B::CodecZenohMsgPut(put) => (
                RequestArm::Put,
                crate::put_payload::payload_len(put),
                put_attachment(put),
            ),
            #[cfg(feature = "request-put-del")]
            B::CodecZenohMsgDel(del) => (RequestArm::Delete, 0, del_attachment(&del.extensions)),
            _ => (RequestArm::Other, 0, 0),
        };
        Self {
            kind: JudgedKind::Request(arm),
            key: Some(owned_key(&request.keyexpr.body)),
            qos: Some(crate::declare_ext_qos::read_request_qos(request)),
            reliable,
            payload_len,
            attachment_len,
        }
    }

    #[cfg(feature = "codec-request")]
    fn of_request_view(request: &wz_codecs::request::RequestView<'a>, reliable: bool) -> Self {
        #[cfg(any(feature = "request-query", feature = "request-put-del"))]
        use wz_codecs::request::RequestViewVariant as B;
        let (arm, payload_len, attachment_len) = match &request.body {
            #[cfg(feature = "request-query")]
            B::CodecZenohQuery(query) => (
                RequestArm::Query,
                crate::ext_view::query_view_value_len(query),
                attachment_len(
                    crate::ext_view::walked(
                        query.extensions.as_option().map(core::ops::Deref::deref),
                    ),
                    crate::ext_header::body_ext_id::QUERY_ATTACHMENT,
                ),
            ),
            #[cfg(feature = "request-put-del")]
            B::CodecZenohMsgPut(put) => (
                RequestArm::Put,
                crate::put_payload::view_payload_len(put),
                put_view_attachment(put),
            ),
            #[cfg(feature = "request-put-del")]
            B::CodecZenohMsgDel(del) => (
                RequestArm::Delete,
                0,
                attachment_len(
                    crate::ext_view::walked(del.extensions.as_option()),
                    crate::ext_header::body_ext_id::DEL_ATTACHMENT,
                ),
            ),
            _ => (RequestArm::Other, 0, 0),
        };
        Self {
            kind: JudgedKind::Request(arm),
            key: Some(viewed_key(&request.keyexpr.body)),
            qos: Some(crate::declare_ext_qos::read_qos_of(
                crate::ext_view::walked(request.extensions.as_option()),
            )),
            reliable,
            payload_len,
            attachment_len,
        }
    }

    /// The facts of a Response held by value, as the egress gate of a session's replies asks them.
    #[cfg(feature = "codec-response")]
    pub(crate) fn of_response(response: &'a crate::wire::ResponseOwned, reliable: bool) -> Self {
        use wz_codecs::reply::ReplyOwnedVariant as R;
        use wz_codecs::response::ResponseOwnedVariant as B;
        let (arm, payload_len, attachment_len) = match &response.body {
            B::CodecZenohReply(reply) => match &reply.body {
                R::CodecZenohMsgPut(put) => (
                    ReplyArm::Put,
                    crate::put_payload::payload_len(put),
                    put_attachment(put),
                ),
                R::CodecZenohMsgDel(del) => (ReplyArm::Delete, 0, del_attachment(&del.extensions)),
                R::Default { .. } => (ReplyArm::Other, 0, 0),
            },
            B::CodecZenohErr(err) => (ReplyArm::Err, err.payload.as_slice().len(), 0),
            B::Default { .. } => (ReplyArm::Other, 0, 0),
        };
        Self {
            kind: JudgedKind::Response(arm),
            key: Some(owned_key(&response.keyexpr.body)),
            qos: None,
            reliable,
            payload_len,
            attachment_len,
        }
    }

    #[cfg(feature = "codec-response")]
    fn of_response_view(response: &wz_codecs::response::ResponseView<'a>, reliable: bool) -> Self {
        use wz_codecs::reply::ReplyViewVariant as R;
        use wz_codecs::response::ResponseViewVariant as B;
        let (arm, payload_len, attachment_len) = match &response.body {
            B::CodecZenohReply(reply) => match &reply.body {
                R::CodecZenohMsgPut(put) => (
                    ReplyArm::Put,
                    crate::put_payload::view_payload_len(put),
                    put_view_attachment(put),
                ),
                R::CodecZenohMsgDel(del) => (
                    ReplyArm::Delete,
                    0,
                    attachment_len(
                        crate::ext_view::walked(del.extensions.as_option()),
                        crate::ext_header::body_ext_id::DEL_ATTACHMENT,
                    ),
                ),
                R::Default { .. } => (ReplyArm::Other, 0, 0),
            },
            B::CodecZenohErr(err) => (ReplyArm::Err, err.payload.into_inner().len(), 0),
            B::Default { .. } => (ReplyArm::Other, 0, 0),
        };
        Self {
            kind: JudgedKind::Response(arm),
            key: Some(viewed_key(&response.keyexpr.body)),
            qos: None,
            reliable,
            payload_len,
            attachment_len,
        }
    }

    /// The facts of a Declare held by value, as the egress gate of a session's answers to an
    /// interest asks them.
    #[cfg(feature = "codec-declare")]
    pub(crate) fn of_declare(
        declare: &'a crate::transport_profile::owned::DeclareOwned,
        reliable: bool,
    ) -> Self {
        use wz_codecs::declare::DeclareOwnedVariant as B;
        let (arm, undeclare, key) = match &declare.body {
            B::CodecZenohDeclKexpr(_) => (DeclareArm::Keyexpr, false, None),
            B::CodecZenohUndeclKexpr(_) => (DeclareArm::Keyexpr, true, None),
            B::CodecZenohDeclSubscriber(d) => (
                DeclareArm::Subscriber,
                false,
                Some(owned_key(&d.keyexpr.body)),
            ),
            B::CodecZenohUndeclSubscriber(u) => (
                DeclareArm::Subscriber,
                true,
                retracted(
                    u.extensions
                        .as_option()
                        .map(core::ops::Deref::deref)
                        .map(|exts| exts.as_slice()),
                ),
            ),
            B::CodecZenohDeclQueryable(d) => (
                DeclareArm::Queryable,
                false,
                Some(owned_key(&d.keyexpr.body)),
            ),
            B::CodecZenohUndeclQueryable(u) => (
                DeclareArm::Queryable,
                true,
                retracted(
                    u.extensions
                        .as_option()
                        .map(core::ops::Deref::deref)
                        .map(|exts| exts.as_slice()),
                ),
            ),
            B::CodecZenohDeclToken(d) => {
                (DeclareArm::Token, false, Some(owned_key(&d.keyexpr.body)))
            }
            B::CodecZenohUndeclToken(u) => (
                DeclareArm::Token,
                true,
                retracted(
                    u.extensions
                        .as_option()
                        .map(core::ops::Deref::deref)
                        .map(|exts| exts.as_slice()),
                ),
            ),
            B::CodecZenohDeclFinal(_) => (DeclareArm::Final, false, None),
            B::Default { .. } => (DeclareArm::Other, false, None),
        };
        Self {
            key,
            ..Self::bare(JudgedKind::Declare { arm, undeclare }, reliable)
        }
    }

    #[cfg(feature = "codec-declare")]
    fn of_declare_view(declare: &wz_codecs::declare::DeclareView<'a>, reliable: bool) -> Self {
        use wz_codecs::declare::DeclareViewVariant as B;
        let (arm, undeclare, key) = match &declare.body {
            B::CodecZenohDeclKexpr(_) => (DeclareArm::Keyexpr, false, None),
            B::CodecZenohUndeclKexpr(_) => (DeclareArm::Keyexpr, true, None),
            B::CodecZenohDeclSubscriber(d) => (
                DeclareArm::Subscriber,
                false,
                Some(viewed_key(&d.keyexpr.body)),
            ),
            B::CodecZenohUndeclSubscriber(u) => (
                DeclareArm::Subscriber,
                true,
                retracted_view(u.extensions.as_option()),
            ),
            B::CodecZenohDeclQueryable(d) => (
                DeclareArm::Queryable,
                false,
                Some(viewed_key(&d.keyexpr.body)),
            ),
            B::CodecZenohUndeclQueryable(u) => (
                DeclareArm::Queryable,
                true,
                retracted_view(u.extensions.as_option()),
            ),
            B::CodecZenohDeclToken(d) => {
                (DeclareArm::Token, false, Some(viewed_key(&d.keyexpr.body)))
            }
            B::CodecZenohUndeclToken(u) => (
                DeclareArm::Token,
                true,
                retracted_view(u.extensions.as_option()),
            ),
            B::CodecZenohDeclFinal(_) => (DeclareArm::Final, false, None),
            B::Default { .. } => (DeclareArm::Other, false, None),
        };
        Self {
            key,
            ..Self::bare(JudgedKind::Declare { arm, undeclare }, reliable)
        }
    }

    fn of_interest(
        interest: &'a crate::transport_profile::owned::InterestOwned,
        reliable: bool,
    ) -> Self {
        let body = crate::interest_build::interest_body(&interest.header_c_or_f);
        Self {
            key: body
                .and_then(|body| body.keyexpr.as_option())
                .map(|keyexpr| owned_key(&keyexpr.body)),
            ..Self::bare(
                JudgedKind::Interest {
                    current: interest.c(),
                    future: interest.f(),
                    tokens: body.is_some_and(|body| body.to()),
                },
                reliable,
            )
        }
    }

    #[cfg(feature = "codec-frame")]
    fn of_interest_view(interest: &wz_codecs::interest::InterestView<'a>, reliable: bool) -> Self {
        let body = crate::interest_build::interest_body(&interest.header_c_or_f);
        Self {
            key: body
                .and_then(|body| body.keyexpr.as_option())
                .map(|keyexpr| viewed_key(&keyexpr.body)),
            ..Self::bare(
                JudgedKind::Interest {
                    current: interest.c(),
                    future: interest.f(),
                    tokens: body.is_some_and(|body| body.to()),
                },
                reliable,
            )
        }
    }
}

/// The key an owned wireexpr names.
fn owned_key<S: wz_codecs::wireexpr::WireexprStorage>(
    body: &wz_codecs::wireexpr::WireexprOwnedVariant<S>,
) -> JudgedKey<'_> {
    let (id, suffix) = crate::wireexpr_resolve::id_and_suffix(body);
    JudgedKey::Wire {
        id,
        suffix,
        senders: matches!(
            body,
            wz_codecs::wireexpr::WireexprOwnedVariant::WireexprLocal(_)
        ),
    }
}

/// The key a wireexpr read where its frame lies names.
#[cfg(feature = "codec-frame")]
fn viewed_key<'f>(body: &wz_codecs::wireexpr::WireexprViewVariant<'f>) -> JudgedKey<'f> {
    let (id, suffix, senders) = crate::wireexpr_resolve::id_suffix_and_space_viewed(body);
    JudgedKey::Wire {
        id,
        suffix,
        senders,
    }
}

/// The key an owned retraction names in its `ext_keyexpr`.
#[cfg(feature = "codec-declare")]
fn retracted<E: crate::ext_view::ExtEntryView>(exts: Option<&[E]>) -> Option<JudgedKey<'_>> {
    let (id, suffix) = crate::declare_ext_keyexpr::ext_keyexpr_parts(
        crate::declare_ext_keyexpr::ext_keyexpr_body(exts)?,
    )?;
    Some(JudgedKey::Retracted { id, suffix })
}

/// The key a retraction read where its frame lies names in its `ext_keyexpr`.
#[cfg(feature = "codec-declare")]
fn retracted_view<'f>(
    chain: Option<
        &sce_forge_runtime::codec::Bounded<
            sce_forge_runtime::codec::ListView<'f, wz_codecs::ext_entry::ExtEntryWalk, 0>,
            { usize::MAX },
            1,
        >,
    >,
) -> Option<JudgedKey<'f>> {
    let entry = crate::declare_ext_keyexpr::keyexpr_ext_walked(chain)?;
    let body = <wz_codecs::ext_entry::ExtEntryView<'f> as crate::ext_view::ExtEntryBytes<'f>>::plain_zbuf_in(&entry)?;
    let (id, suffix) = crate::declare_ext_keyexpr::ext_keyexpr_parts(body)?;
    Some(JudgedKey::Retracted { id, suffix })
}

/// The attachment bytes of an owned Put, read off its chain without the shared-memory marker.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    all(feature = "codec-request", feature = "request-put-del")
))]
fn put_attachment<S: wz_codecs::msg_put::MsgPutStorage>(
    put: &wz_codecs::msg_put::MsgPutOwned<S>,
) -> usize {
    attachment_len(
        crate::put_payload::chain(put),
        crate::ext_header::body_ext_id::PUT_ATTACHMENT,
    )
}

/// The attachment bytes of an owned Delete's chain.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    all(feature = "codec-request", feature = "request-put-del")
))]
fn del_attachment<E: crate::ext_view::ExtEntryView>(
    extensions: &impl crate::held_list::HeldList<E>,
) -> usize {
    attachment_len(
        extensions.entries().unwrap_or_default(),
        crate::ext_header::body_ext_id::DEL_ATTACHMENT,
    )
}

/// The attachment bytes of a Put read where its frame lies, off its chain without the
/// shared-memory marker, as [`put_attachment`] reads an owned one.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    all(feature = "codec-request", feature = "request-put-del")
))]
fn put_view_attachment(put: &wz_codecs::msg_put::MsgPutView<'_>) -> usize {
    attachment_len(
        crate::put_payload::view_chain(put)
            .map(|(rest, _)| sce_forge_runtime::codec::Entries::entries(rest))
            .into_iter()
            .flatten(),
        crate::ext_header::body_ext_id::PUT_ATTACHMENT,
    )
}

/// The bytes of the attachment of the carrier `ext_id` in a chain, the last entry of its identity,
/// as every reader of an attachment takes it; 0 in a build that reads no attachment.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    all(
        feature = "codec-request",
        any(feature = "request-query", feature = "request-put-del")
    )
))]
fn attachment_len<'c, T: crate::ext_view::ExtEntryBytes<'c>>(
    entries: impl IntoIterator<Item = T>,
    ext_id: u8,
) -> usize {
    #[cfg(feature = "attachment-bytes")]
    {
        crate::attachment::decode_attachment_ext_in(entries, ext_id).map_or(0, <[u8]>::len)
    }
    #[cfg(not(feature = "attachment-bytes"))]
    {
        let _ = (entries.into_iter(), ext_id);
        0
    }
}

// A Push is read where its frame lies only by a build that reads one off the wire (`rx-push`).
#[cfg(all(
    test,
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "rx-push"
))]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use sce_forge_runtime::codec::SceCursor;

    /// A Put that carries an attachment and a QoS, read where its frame lies and held whole, has
    /// the same facts either way. Turned red by a fact one constructor reads off another place than
    /// the other: an attachment read off the Push's own chain or at the Delete's id, a QoS read off
    /// the body's chain, a payload counted with its length, a key read off the other mapping arm.
    #[test]
    fn a_put_read_where_it_lies_and_held_whole_has_the_same_facts() {
        let qos = QosLevel::from_parts(
            crate::qos::Priority::RealTime,
            crate::qos::CongestionControl::Block,
            true,
        );
        let meta = crate::metadata::PushMetadata {
            attachment: Some(&[1, 2, 3, 4, 5]),
            qos: Some(qos),
            ..Default::default()
        };
        let built = crate::push_build::build_push_literal_with_meta("demo/a", b"payload", &meta)
            .expect("build");
        let wire = built.try_as_borrowed().expect("a view").encode_to_vec();
        let mut read = crate::network_message::PushRead::default();
        let crate::network_message::PushRead { view, exts, .. } = &mut read;
        let _verdict = crate::network_message::push_read::read_push(
            crate::ext_admit::ChainRules::BUILD,
            &mut SceCursor::new(&wire),
            view,
            exts,
        )
        .expect("the reader reads it");
        let record = crate::driver_loop::InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(&read),
            false,
            7,
            crate::qos::Priority::DEFAULT,
        );
        let message = NetworkMessage::Push(Box::new(built));
        let lent = JudgedFacts::of_record(&record);
        assert_eq!(lent, JudgedFacts::of_message(&message, false));
        assert_eq!(lent.kind(), JudgedKind::Push(DataArm::Put));
        assert_eq!(lent.payload_len(), b"payload".len());
        assert!(!lent.reliable());
        let Some(JudgedKey::Wire { id: 0, suffix, .. }) = lent.key() else {
            panic!("a literal key, got {:?}", lent.key());
        };
        assert_eq!(suffix, Some("demo/a"));
        #[cfg(feature = "pubsub-qos")]
        assert_eq!(lent.qos(), Some(qos));
        #[cfg(feature = "pubsub-attachment")]
        assert_eq!(lent.attachment_len(), 5);
    }
}
