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
    /// The message.
    pub message: NetworkMessage,
    /// Whether it rides the reliable channel.
    pub reliable: bool,
    /// The band a publication rides; read of no other kind.
    pub priority: Priority,
}

impl OwnedSend {
    /// `message` on the reliable channel, as a query, a reply, a declaration and an interest
    /// ride: a message lost on the way would leave its peer waiting for what never comes.
    pub fn reliable(message: NetworkMessage) -> Self {
        Self {
            message,
            reliable: true,
            priority: Priority::DEFAULT,
        }
    }

    /// The publication `push` on the band `priority` and the channel `reliable`.
    #[cfg(feature = "codec-push")]
    pub fn publication(push: crate::wire::PushOwned, reliable: bool, priority: Priority) -> Self {
        Self {
            message: NetworkMessage::Push(alloc::boxed::Box::new(push)),
            reliable,
            priority,
        }
    }

    /// Whether the message answers what a peer asked ([`NetworkMessage::is_reply`]).
    pub fn is_reply(&self) -> bool {
        self.message.is_reply()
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

/// `f` handed the owned declaration `declare`, by its own QoS on the Control band.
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
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| declare.encode(sink);
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(&body));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::declare::DeclareWire::measure(declare).len());
    f(OutboundMessage::declaration(
        crate::declare_ext_qos::read_declare_qos(declare),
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
/// no owned form of (an undecoded body, an OAM where no link sends one), with `f` not called.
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
pub fn with_send<R>(send: &OwnedSend, f: impl FnOnce(OutboundMessage<'_>) -> R) -> Option<R> {
    #[cfg(not(feature = "codec-push"))]
    let _ = send.priority;
    match &send.message {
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
        NetworkMessage::Declare(message) => Some(declare(message, send.reliable, f)),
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

    /// Whether a message answers what a peer asked is read off the message itself: a declaration
    /// that names the interest it answers is a reply, one the session announces is not, nor is a
    /// publication, and the final of a query's replies is one. Turned red by an `is_reply` that
    /// reads every declaration alike, or a final as no reply.
    #[test]
    fn a_reply_is_read_off_the_message() {
        let put = crate::push_build::build_push_literal("k", b"v").unwrap();
        assert!(!OwnedSend::publication(put, true, Priority::DEFAULT).is_reply());
        let answer = crate::declare_build::build_declare_final_reply(7);
        assert!(
            OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(answer))).is_reply()
        );
        let announced = crate::declare_build::build_declare_kexpr(7, "demo/k").unwrap();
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
}
