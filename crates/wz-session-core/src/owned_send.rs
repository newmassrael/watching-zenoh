// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An owned network message a transport sends ([`OwnedSend`]), and the one framing of each owned
//! kind: the message before its body, its class and its writer, handed on as the message a
//! transport sends ([`OutboundMessage`]). A link's owned sends and a group's are framed by these
//! same functions, each with the class its transport reads off the message.

use crate::network_message::NetworkMessage;
use crate::qos::Priority;
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
use crate::transport_tx::{size_hint, OutboundMessage};

/// An owned network message a transport sends, with how it is sent: the channel it rides and, for
/// a publication, the band its publisher chose. Every other kind rides the band of its own QoS, as
/// the link's owned send reads it (`SessionLinkActions::send_network_message_qos`).
#[derive(Debug)]
pub struct OwnedSend {
    /// What is sent: read through [`Self::message`], so that a relayed Push's bytes are no
    /// message a reader can take for one.
    payload: Payload,
    /// Whether it rides the reliable channel.
    pub reliable: bool,
    /// The band a publication rides; read of no other kind.
    pub priority: Priority,
}

/// What an owned send carries: a message, or the bytes of a Push a router relays, encoded once for
/// every face and group of its fan-out ([`crate::encoded_push::EncodedPush`]), which every
/// transport frames as they are.
#[derive(Debug)]
enum Payload {
    Message(NetworkMessage),
    #[cfg(feature = "codec-push")]
    Relayed(alloc::boxed::Box<crate::encoded_push::EncodedPush>),
}

impl OwnedSend {
    /// `message` on the channel `reliable` and, for a publication, the band `priority`.
    pub fn new(message: NetworkMessage, reliable: bool, priority: Priority) -> Self {
        Self {
            payload: Payload::Message(message),
            reliable,
            priority,
        }
    }

    /// `message` on the reliable channel, as a query, a reply, a declaration and an interest
    /// ride: a message lost on the way would leave its peer waiting for what never comes.
    pub fn reliable(message: NetworkMessage) -> Self {
        Self::new(message, true, Priority::DEFAULT)
    }

    /// The publication `push` on the band `priority` and the channel `reliable`.
    #[cfg(feature = "codec-push")]
    pub fn publication(push: crate::wire::PushOwned, reliable: bool, priority: Priority) -> Self {
        Self::new(
            NetworkMessage::Push(alloc::boxed::Box::new(push)),
            reliable,
            priority,
        )
    }

    /// The Push a router relays as `push`, its bytes encoded once for its fan-out, on the band
    /// `priority` and the channel `reliable`: framed as they are ([`relayed`]).
    #[cfg(feature = "codec-push")]
    pub fn relayed(
        push: crate::encoded_push::EncodedPush,
        reliable: bool,
        priority: Priority,
    ) -> Self {
        Self {
            payload: Payload::Relayed(alloc::boxed::Box::new(push)),
            reliable,
            priority,
        }
    }

    /// The message sent, `None` for a relayed Push, which is bytes.
    pub fn message(&self) -> Option<&NetworkMessage> {
        match &self.payload {
            Payload::Message(message) => Some(message),
            #[cfg(feature = "codec-push")]
            Payload::Relayed(_) => None,
        }
    }

    /// The message sent, taken out of the send, `None` for a relayed Push.
    pub fn into_message(self) -> Option<NetworkMessage> {
        match self.payload {
            Payload::Message(message) => Some(message),
            #[cfg(feature = "codec-push")]
            Payload::Relayed(_) => None,
        }
    }

    /// The message sent, to be rewritten (a group's egress namespace): a relayed Push is read back
    /// as the owned message first, and is sent as that message from then on. The codec's refusal
    /// of bytes that do not read back.
    pub fn message_mut(
        &mut self,
    ) -> Result<&mut NetworkMessage, sce_forge_runtime::codec::CodecError> {
        #[cfg(feature = "codec-push")]
        if let Payload::Relayed(push) = &self.payload {
            let owned = push.to_push()?;
            self.payload = Payload::Message(NetworkMessage::Push(alloc::boxed::Box::new(owned)));
        }
        match &mut self.payload {
            Payload::Message(message) => Ok(message),
            // Read back above: no relayed Push is left to be answered for.
            #[cfg(feature = "codec-push")]
            Payload::Relayed(_) => Err(sce_forge_runtime::codec::CodecError::LengthOutOfRange),
        }
    }

    /// Whether the message answers what a peer asked ([`NetworkMessage::is_reply`]); a relayed
    /// Push answers nothing.
    pub fn is_reply(&self) -> bool {
        self.message().is_some_and(NetworkMessage::is_reply)
    }
}

/// `f` handed the owned publication `push` on the band `priority` and the channel `reliable`,
/// of `class`: its congestion control off its own `ext_qos`, as upstream's
/// `congestion_control()` reads it
/// (`commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Push(msg) => msg.ext_qos.get_congestion_control(),`),
/// and bounded by what this message encodes to, not the codec's reserve for any message.
#[cfg(feature = "codec-push")]
pub fn push<R>(
    push: &crate::wire::PushOwned,
    priority: Priority,
    reliable: bool,
    class: crate::stats::NetworkStatsClass,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = crate::frame_encode::push_body(push);
    f(OutboundMessage::publication(
        priority,
        reliable,
        crate::declare_ext_qos::read_push_qos(push),
        size_hint(|| crate::frame_encode::push_capacity_hint(push)),
        class,
        &body,
    ))
}

/// `f` handed the Push a router relays as `push`, its bytes as they were encoded once for its
/// fan-out, on the band `priority` and the channel `reliable`: written as they are, bounded by
/// their length, and of the class, the congestion control and the QoS read off the Push when it was
/// encoded, as [`push`] reads them off an owned one.
#[cfg(feature = "codec-push")]
pub fn relayed<R>(
    push: &crate::encoded_push::EncodedPush,
    priority: Priority,
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| {
        sce_forge_runtime::codec::SceSink::write_bytes(sink, push.as_bytes())
    };
    #[cfg(feature = "transport-stats")]
    let class = push.stats_class();
    #[cfg(not(feature = "transport-stats"))]
    let class = crate::stats::NetworkStatsClass::unread();
    f(OutboundMessage::publication(
        priority,
        reliable,
        push.qos(),
        size_hint(|| push.as_bytes().len()),
        class,
        &body,
    ))
}

/// `f` handed the owned query `request`, of `class`, on the band and with the express bit of its
/// own QoS, as upstream's transport reads both off the message
/// (`commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Request(msg) => msg.ext_qos.get_priority(),`).
#[cfg(feature = "codec-request")]
pub fn request<R>(
    request: &crate::wire::RequestOwned,
    reliable: bool,
    class: crate::stats::NetworkStatsClass,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| request.encode(sink);
    // Measured only where a frame is sized by it: a lend-only frame asks for the batch budget.
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(&body));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::request::RequestWire::measure(request).len());
    f(OutboundMessage::query(
        crate::declare_ext_qos::read_request_qos(request),
        reliable,
        size,
        class,
        &body,
    ))
}

/// `f` handed the owned reply `response`, of `class`, on the band of its own QoS: a queryable's
/// reply carries its query's, a relayed one what its sender stamped
/// (`commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Response(msg) => msg.ext_qos.get_priority(),`).
#[cfg(feature = "codec-response")]
pub fn response<R>(
    response: &crate::wire::ResponseOwned,
    reliable: bool,
    class: crate::stats::NetworkStatsClass,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| response.encode(sink);
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(&body));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::response::ResponseWire::measure(response).len());
    f(OutboundMessage::reply(
        crate::declare_ext_qos::read_response_qos(response),
        reliable,
        size,
        class,
        &body,
    ))
}

/// `f` handed the owned final `response_final` of a query's replies, on the band of its own
/// `ext_qos`, so it rides the conduit its replies rode.
#[cfg(feature = "codec-response-final")]
pub fn response_final<R>(
    response_final: &crate::transport_profile::owned::ResponseFinalOwned,
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| response_final.encode(sink);
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(&body));
    #[cfg(not(feature = "tx-lend-only"))]
    let size =
        size_hint(|| wz_codecs::response_final::ResponseFinalWire::measure(response_final).len());
    f(OutboundMessage::response_final(
        crate::declare_ext_qos::read_response_final_qos(response_final),
        reliable,
        size,
        &body,
    ))
}

/// `f` handed the owned declaration `declare`, by its own QoS on the Control band as a session of
/// `form` reads it: an `implied` Declare carries no `ext_qos` and is sent at the declaration's.
#[cfg(feature = "codec-declare")]
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
pub fn declare<R>(
    declare: &crate::transport_profile::owned::DeclareOwned,
    form: crate::policy::DeclareQosExt,
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| declare.encode(sink);
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(&body));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::declare::DeclareWire::measure(declare).len());
    f(OutboundMessage::declaration(
        crate::declare_ext_qos::read_declare_qos(declare, form),
        reliable,
        size,
        &body,
    ))
}

/// `f` handed the owned interest `interest`, by its own QoS on the Control band.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
pub fn interest<R>(
    interest: &crate::transport_profile::owned::InterestOwned,
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| interest.encode(sink);
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(&body));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::interest::InterestWire::measure(interest).len());
    f(OutboundMessage::interest(
        crate::declare_ext_qos::read_interest_qos(interest),
        reliable,
        size,
        &body,
    ))
}

/// `f` handed the owned OAM `oam`, by its own QoS on the Control band.
#[cfg(all(
    feature = "codec-linkstate",
    feature = "codec-push",
    feature = "session-unicast"
))]
pub fn oam<R>(
    oam: &crate::transport_profile::owned::OamOwned,
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = crate::frame_encode::oam_body(oam);
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(&body));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::oam::OamWire::measure(oam).len());
    f(OutboundMessage::oam(
        crate::declare_ext_qos::read_oam_qos(oam),
        reliable,
        size,
        &body,
    ))
}

/// `f` handed `send` as the message a transport sends, counted as a transport that keeps no id
/// space of its own counts it: every key read as the literal the producer wrote, which a group's
/// producers re-literalize before they hand a message over. `None` for a kind this build frames
/// no owned form of (an undecoded body, an OAM where no link sends one), with `f` not called. A
/// Declare is read as a session of `form` reads it (`declare`): the transport's own session's
/// form, which wrote it.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
pub fn with_send<R>(
    send: &OwnedSend,
    form: crate::policy::DeclareQosExt,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> Option<R> {
    #[cfg(not(feature = "codec-push"))]
    let _ = send.priority;
    #[cfg(not(feature = "codec-declare"))]
    let _ = form;
    // A relayed Push exists only where a Push is framed; elsewhere the payload is one message.
    #[cfg(feature = "codec-push")]
    let message = match &send.payload {
        Payload::Message(message) => message,
        Payload::Relayed(push) => return Some(relayed(push, send.priority, send.reliable, f)),
    };
    #[cfg(not(feature = "codec-push"))]
    let Payload::Message(message) = &send.payload;
    match message {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(message) => {
            #[cfg(feature = "transport-stats")]
            let class = crate::network_message::push_stats_class(message, |_| None);
            #[cfg(not(feature = "transport-stats"))]
            let class = crate::stats::NetworkStatsClass::unread();
            Some(push(message, send.priority, send.reliable, class, f))
        }
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(message) => {
            #[cfg(feature = "transport-stats")]
            let class = crate::network_message::request_stats_class(message, |_| None);
            #[cfg(not(feature = "transport-stats"))]
            let class = crate::stats::NetworkStatsClass::unread();
            Some(request(message, send.reliable, class, f))
        }
        #[cfg(feature = "codec-response")]
        NetworkMessage::Response(message) => {
            #[cfg(feature = "transport-stats")]
            let class = crate::network_message::response_stats_class(message, |_| None);
            #[cfg(not(feature = "transport-stats"))]
            let class = crate::stats::NetworkStatsClass::unread();
            Some(response(message, send.reliable, class, f))
        }
        #[cfg(feature = "codec-response-final")]
        NetworkMessage::ResponseFinal(message) => Some(response_final(message, send.reliable, f)),
        #[cfg(feature = "codec-declare")]
        NetworkMessage::Declare(message) => Some(declare(message, form, send.reliable, f)),
        NetworkMessage::Interest(message) => Some(interest(message, send.reliable, f)),
        #[cfg(all(
            feature = "codec-linkstate",
            feature = "codec-push",
            feature = "session-unicast"
        ))]
        NetworkMessage::Oam(message) => Some(oam(message, send.reliable, f)),
        #[cfg(not(all(
            feature = "codec-linkstate",
            feature = "codec-push",
            feature = "session-unicast"
        )))]
        NetworkMessage::Oam(_) => None,
        NetworkMessage::Unknown { .. } => None,
    }
}

#[cfg(all(test, feature = "codec-push", feature = "codec-declare"))]
mod tests {
    use super::*;
    use crate::policy::DeclareQosExt;

    /// Whether a message answers what a peer asked is read off the message itself: a declaration
    /// that names the interest it answers is a reply, one the session announces is not, nor is a
    /// publication, and the final of a query's replies is one. Turned red by an `is_reply` that
    /// reads every declaration alike, or a final as no reply.
    #[test]
    fn a_reply_is_read_off_the_message() {
        let put = crate::push_build::build_push_literal("k", b"v").unwrap();
        assert!(!OwnedSend::publication(put, true, Priority::DEFAULT).is_reply());
        // The final of an interest's replies, which only a build that answers interests makes.
        #[cfg(feature = "declare-final")]
        {
            let answer = crate::declare_build::build_declare_final_reply(DeclareQosExt::Stamped, 7);
            assert!(
                OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(answer)))
                    .is_reply()
            );
        }
        let announced =
            crate::declare_build::build_declare_kexpr(DeclareQosExt::Stamped, 7, "demo/k").unwrap();
        assert!(
            !OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(announced)))
                .is_reply()
        );
        #[cfg(feature = "codec-response-final")]
        assert!(OwnedSend::reliable(NetworkMessage::ResponseFinal(
            crate::response_final_build::build_response_final(7, crate::sample::QosLevel::DEFAULT),
        ))
        .is_reply());
    }

    /// A Declare of the `implied` form carries no `ext_qos` and is sent as the declaration it
    /// is, blocking on the Control band, where one of the `stamped` form says so in its `ext_qos`
    /// and both are framed alike. Turned red by a framing that reads an unstamped Declare at the
    /// default QoS whatever the session's form (`read_declare_qos_in`), which would let a
    /// congested link drop it.
    #[test]
    fn an_implied_declaration_is_sent_blocking_on_the_control_band() {
        use crate::declare_ext_qos::QOS_DECLARE;
        use crate::policy_binding::PolicyValue;
        let framed = |form: DeclareQosExt| {
            let declare = crate::declare_build::build_declare_kexpr(form, 7, "demo/k").unwrap();
            let send =
                OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(declare)));
            with_send(&send, form, |m| m.outbound).expect("a declaration")
        };
        let stamped = framed(DeclareQosExt::Stamped);
        assert_eq!(stamped.qos, QOS_DECLARE);
        assert!(!stamped.droppable(), "a declaration blocks");
        if <DeclareQosExt as PolicyValue>::DOMAIN.contains(DeclareQosExt::Implied) {
            let implied = framed(DeclareQosExt::Implied);
            assert_eq!(implied.qos, QOS_DECLARE);
            assert_eq!(implied.conduit, stamped.conduit);
            assert!(!implied.droppable(), "a declaration blocks");
        }
    }
}
