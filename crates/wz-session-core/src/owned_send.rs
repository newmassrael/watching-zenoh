// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An owned network message a transport sends ([`OwnedSend`]), and the one framing of each owned
//! kind: the message before its body, its class and its writer, handed on as the message a
//! transport sends ([`OutboundMessage`]). A link's owned sends and a group's are framed by these
//! same functions, each with the class its transport reads off the message.

use crate::network_message::NetworkMessage;
#[cfg(feature = "codec-push")]
use crate::publish_options::SendAs;
use crate::qos::Priority;
#[cfg(all(wz_data_send, feature = "codec-frame"))]
use crate::transport_tx::LossAnswer;
#[cfg(wz_data_send)]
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

/// What an owned send carries: a message, the bytes of a Push a router relays, encoded once for
/// every face and group of its fan-out ([`crate::encoded_push::EncodedPush`]), or a message
/// written where it was made ([`Written`]); the bytes of either are framed as they are.
#[derive(Debug)]
enum Payload {
    Message(NetworkMessage),
    #[cfg(feature = "codec-push")]
    Relayed(alloc::boxed::Box<crate::encoded_push::EncodedPush>),
    #[cfg(all(wz_data_send, feature = "codec-frame"))]
    Written(alloc::boxed::Box<Written>),
}

/// A message written once by the writer of its kind from where its parts lay, and what its
/// transport is told of it: what a backing that keeps a group's replies until its loop sends them
/// holds, so that no owned record of the reply is built to be encoded later. Boxed in the send, so
/// a send is no larger for it.
#[cfg(all(wz_data_send, feature = "codec-frame"))]
struct Written {
    outbound: crate::transport_tx::Outbound,
    count: crate::transport_tx::TxCount,
    body: alloc::vec::Vec<u8>,
}

#[cfg(all(wz_data_send, feature = "codec-frame"))]
impl core::fmt::Debug for Written {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Written")
            .field("outbound", &self.outbound)
            .field("len", &self.body.len())
            .finish()
    }
}

#[cfg(all(wz_data_send, feature = "codec-frame"))]
impl Written {
    /// `f` handed the message as it was written: its bytes as they are, bounded by their length,
    /// counted and framed as the message they were written from.
    fn lend<R>(&self, f: impl FnOnce(OutboundMessage<'_>) -> R) -> R {
        let body = crate::tx_buf::kept_body(&self.body);
        f(OutboundMessage {
            outbound: crate::transport_tx::Outbound {
                size: size_hint(|| self.body.len()),
                ..self.outbound
            },
            count: self.count,
            told: LossAnswer::Untold,
            #[cfg(feature = "routing-namespace")]
            under_namespace: false,
            body: crate::tx_buf::WireWriter::new(&body),
        })
    }

    /// The message the bytes were written from, read back as one message held whole; the codec's
    /// refusal of bytes that are not exactly one message.
    fn read_back(&self) -> Result<NetworkMessage, sce_forge_runtime::codec::CodecError> {
        let mut messages = crate::network_message::parse_frame_payload(&self.body)?;
        match (messages.pop(), messages.is_empty()) {
            (Some(message), true) => Ok(message),
            _ => Err(sce_forge_runtime::codec::CodecError::LengthOutOfRange),
        }
    }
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

    /// `message` written once by its own writer into bytes the send holds, sent as they are from
    /// then on, on the band and the channel its conduit names: what a backing that keeps a group's
    /// replies until its loop sends them queues of a reply written where it lies
    /// (`MulticastReply::written`). The codec's refusal of a message its writer cannot write.
    #[cfg(all(wz_data_send, feature = "codec-frame"))]
    pub fn written(
        message: &OutboundMessage<'_>,
    ) -> Result<Self, sce_forge_runtime::codec::CodecError> {
        // Written into room of its own: its measured length where the build measures one, and
        // where it does not (a lend-only build, whose frames ask for a whole batch) the most one
        // message of a batch holds, given back once it is written. Measured room is what a writer
        // that lays a message out in one window needs (a reply's): a count of it alone is no
        // window to lay into.
        #[cfg(not(feature = "tx-lend-only"))]
        let room = message.outbound.size;
        #[cfg(feature = "tx-lend-only")]
        let room = usize::from(u16::MAX);
        let mut body = alloc::vec::Vec::with_capacity(room);
        crate::tx_buf::over_vec(&mut body, |out| message.body.call(out))?;
        body.shrink_to_fit();
        let crate::transport_tx::Conduit {
            priority, reliable, ..
        } = message.outbound.conduit;
        Ok(Self {
            payload: Payload::Written(alloc::boxed::Box::new(Written {
                outbound: message.outbound,
                count: message.count,
                body,
            })),
            reliable,
            priority,
        })
    }

    /// The message sent, `None` for one held as bytes: a relayed Push, or a message written where
    /// it was made ([`Self::written`]), which [`Self::into_message`] and [`Self::message_mut`]
    /// read back.
    pub fn message(&self) -> Option<&NetworkMessage> {
        match &self.payload {
            Payload::Message(message) => Some(message),
            #[cfg(feature = "codec-push")]
            Payload::Relayed(_) => None,
            #[cfg(all(wz_data_send, feature = "codec-frame"))]
            Payload::Written(_) => None,
        }
    }

    /// The message sent, taken out of the send: a written one read back as the message it was
    /// written from. `None` for a relayed Push, and for written bytes that do not read back.
    pub fn into_message(self) -> Option<NetworkMessage> {
        match self.payload {
            Payload::Message(message) => Some(message),
            #[cfg(feature = "codec-push")]
            Payload::Relayed(_) => None,
            #[cfg(all(wz_data_send, feature = "codec-frame"))]
            Payload::Written(written) => written.read_back().ok(),
        }
    }

    /// The message sent, to be rewritten or read whole (a group's egress namespace, the egress
    /// rules of a governed group): a relayed Push or a written message is read back as the owned
    /// message first, and is sent as that message from then on. The codec's refusal of bytes that
    /// do not read back.
    pub fn message_mut(
        &mut self,
    ) -> Result<&mut NetworkMessage, sce_forge_runtime::codec::CodecError> {
        #[cfg(feature = "codec-push")]
        if let Payload::Relayed(push) = &self.payload {
            let owned = push.to_push()?;
            self.payload = Payload::Message(NetworkMessage::Push(alloc::boxed::Box::new(owned)));
        }
        #[cfg(all(wz_data_send, feature = "codec-frame"))]
        if let Payload::Written(written) = &self.payload {
            self.payload = Payload::Message(written.read_back()?);
        }
        match &mut self.payload {
            Payload::Message(message) => Ok(message),
            // Read back above: no bytes are left to be answered for.
            #[cfg(feature = "codec-push")]
            Payload::Relayed(_) => Err(sce_forge_runtime::codec::CodecError::LengthOutOfRange),
            #[cfg(all(wz_data_send, feature = "codec-frame"))]
            Payload::Written(_) => Err(sce_forge_runtime::codec::CodecError::LengthOutOfRange),
        }
    }

    /// Whether the message answers what a peer asked ([`NetworkMessage::is_reply`]), a written
    /// one read off the message it was written from; a relayed Push answers nothing.
    pub fn is_reply(&self) -> bool {
        #[cfg(all(wz_data_send, feature = "codec-frame"))]
        if let Payload::Written(written) = &self.payload {
            return written.read_back().is_ok_and(|message| message.is_reply());
        }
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
    send: SendAs,
    class: crate::stats::NetworkStatsClass,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = crate::frame_encode::push_body(push);
    f(OutboundMessage::publication(
        send,
        crate::declare_ext_qos::read_push_qos(push),
        size_hint(|| crate::frame_encode::push_capacity_hint(push)),
        class,
        crate::tx_buf::WireWriter::new(&body),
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
    let body = crate::tx_buf::kept_body(push.as_bytes());
    #[cfg(feature = "transport-stats")]
    let class = push.stats_class();
    #[cfg(not(feature = "transport-stats"))]
    let class = crate::stats::NetworkStatsClass::unread();
    f(OutboundMessage::publication(
        SendAs::by_qos(push.qos(), reliable, priority),
        push.qos(),
        size_hint(|| push.as_bytes().len()),
        class,
        crate::tx_buf::WireWriter::new(&body),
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
    let body = |out: &mut crate::tx_buf::Layout<'_>| {
        let Ok(()) = request.encode(out);
        Ok(())
    };
    // Measured only where a frame is sized by it: a lend-only frame asks for the batch budget.
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(&body)));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::request::RequestWire::measure(request).len());
    f(OutboundMessage::query(
        crate::declare_ext_qos::read_request_qos(request),
        reliable,
        size,
        class,
        crate::tx_buf::WireWriter::new(&body),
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
    let body = |out: &mut crate::tx_buf::Layout<'_>| {
        let Ok(()) = response.encode(out);
        Ok(())
    };
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(&body)));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::response::ResponseWire::measure(response).len());
    f(OutboundMessage::reply(
        crate::declare_ext_qos::read_response_qos(response),
        reliable,
        size,
        class,
        crate::tx_buf::WireWriter::new(&body),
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
    let body = |out: &mut crate::tx_buf::Layout<'_>| {
        let Ok(()) = response_final.encode(out);
        Ok(())
    };
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(&body)));
    #[cfg(not(feature = "tx-lend-only"))]
    let size =
        size_hint(|| wz_codecs::response_final::ResponseFinalWire::measure(response_final).len());
    f(OutboundMessage::response_final(
        crate::declare_ext_qos::read_response_final_qos(response_final),
        reliable,
        size,
        crate::tx_buf::WireWriter::new(&body),
    ))
}

/// `f` handed the owned declaration `declare`, by its own QoS on the Control band as a session of
/// `form` reads it: an `implied` Declare carries no `ext_qos` and is sent at the declaration's.
#[cfg(feature = "codec-declare")]
#[cfg(wz_data_send)]
pub fn declare<R>(
    declare: &crate::transport_profile::owned::DeclareOwned,
    form: crate::policy::DeclareQosExt,
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |out: &mut crate::tx_buf::Layout<'_>| {
        let Ok(()) = declare.encode(out);
        Ok(())
    };
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(&body)));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::declare::DeclareWire::measure(declare).len());
    #[cfg_attr(not(feature = "session-multicast"), allow(unused_mut))]
    let mut message = OutboundMessage::declaration(
        crate::declare_ext_qos::read_declare_qos(declare, form),
        reliable,
        size,
        crate::tx_buf::WireWriter::new(&body),
    );
    #[cfg(feature = "session-multicast")]
    {
        // A change is told in an envelope that names no interest (`WrittenDeclaration::is_change`).
        let change = declare.interest_id.is_none();
        message.count = message.count.changing(u8::from(change));
    }
    f(message)
}

/// `f` handed the owned interest `interest`, by its own QoS on the Control band.
#[cfg(wz_data_send)]
pub fn interest<R>(
    interest: &crate::transport_profile::owned::InterestOwned,
    reliable: bool,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> R {
    let body = |out: &mut crate::tx_buf::Layout<'_>| {
        let Ok(()) = interest.encode(out);
        Ok(())
    };
    #[cfg(feature = "tx-lend-only")]
    let size = size_hint(|| crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(&body)));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::interest::InterestWire::measure(interest).len());
    f(OutboundMessage::interest(
        crate::declare_ext_qos::read_interest_qos(interest),
        reliable,
        size,
        crate::tx_buf::WireWriter::new(&body),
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
    let size = size_hint(|| crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(&body)));
    #[cfg(not(feature = "tx-lend-only"))]
    let size = size_hint(|| wz_codecs::oam::OamWire::measure(oam).len());
    f(OutboundMessage::oam(
        crate::declare_ext_qos::read_oam_qos(oam),
        reliable,
        size,
        crate::tx_buf::WireWriter::new(&body),
    ))
}

/// `f` handed `send` as the message a transport sends, counted as a transport that keeps no id
/// space of its own counts it: every key read as the literal the producer wrote, which a group's
/// producers re-literalize before they hand a message over. `None` for a kind this build frames
/// no owned form of (an undecoded body, an OAM where no link sends one), with `f` not called. A
/// Declare is read as a session of `form` reads it (`declare`): the transport's own session's
/// form, which wrote it.
#[cfg(wz_data_send)]
pub fn with_send<R>(
    send: &OwnedSend,
    form: crate::policy::DeclareQosExt,
    f: impl FnOnce(OutboundMessage<'_>) -> R,
) -> Option<R> {
    #[cfg(not(feature = "codec-push"))]
    let _ = send.priority;
    #[cfg(not(feature = "codec-declare"))]
    let _ = form;
    // Bytes are held only where a frame is read (a Push relayed, a message written where it was
    // made); elsewhere the payload is one message.
    #[cfg(feature = "codec-frame")]
    let message = match &send.payload {
        Payload::Message(message) => message,
        #[cfg(feature = "codec-push")]
        Payload::Relayed(push) => return Some(relayed(push, send.priority, send.reliable, f)),
        Payload::Written(written) => return Some(written.lend(f)),
    };
    #[cfg(not(feature = "codec-frame"))]
    let Payload::Message(message) = &send.payload;
    match message {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(message) => {
            #[cfg(feature = "transport-stats")]
            let class = crate::network_message::push_stats_class(message, |_| None);
            #[cfg(not(feature = "transport-stats"))]
            let class = crate::stats::NetworkStatsClass::unread();
            let qos = crate::declare_ext_qos::read_push_qos(message);
            let as_sent = SendAs::by_qos(qos, send.reliable, send.priority);
            Some(push(message, as_sent, class, f))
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
            let answer = fx::stamped(fx::answering(fx::declare(fx::decl_final()), 7));
            assert!(
                OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(answer)))
                    .is_reply()
            );
        }
        let announced = fx::stamped(fx::declare(fx::decl_kexpr(7, "demo/k")));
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

    /// A message written where it was made is sent as the bytes it was written to, framed as the
    /// message itself is, holds no message a reader could take for one, and is read back whole as
    /// the message it was written from, its reply read off that message. Turned red by a written
    /// send framed with another outbound or body than its message's (`Written::lend`), one that
    /// reads back as another message (`Written::read_back`), or one sent on another channel.
    #[cfg(feature = "declare-final")]
    #[test]
    fn a_written_message_is_sent_as_written_and_read_back_whole() {
        let read = |message: OutboundMessage<'_>| {
            let mut bytes = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut bytes, |out| message.body.call(out))
                .expect("the message encodes");
            (message.outbound, bytes)
        };
        let answer = fx::stamped(fx::answering(fx::declare(fx::decl_final()), 7));
        let owned = OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(
            answer.clone(),
        )));
        let expected = with_send(&owned, DeclareQosExt::Stamped, read).expect("framed");
        let write = || {
            with_send(&owned, DeclareQosExt::Stamped, |message| {
                OwnedSend::written(&message)
            })
            .expect("framed")
            .expect("written")
        };
        let written = write();
        assert!(written.message().is_none(), "a written send is bytes");
        assert!(written.reliable);
        assert!(written.is_reply(), "the final of an interest's answer");
        assert_eq!(
            with_send(&written, DeclareQosExt::Stamped, read),
            Some(expected)
        );
        match written.into_message() {
            Some(NetworkMessage::Declare(declare)) => assert_eq!(*declare, answer),
            _ => panic!("read back as the declaration it was written from"),
        }
        let mut rewritten = write();
        assert!(rewritten.message_mut().is_ok());
        assert!(
            matches!(rewritten.message(), Some(NetworkMessage::Declare(declare)) if **declare == answer),
            "read back once, and held whole from then on"
        );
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
            let declare = fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::decl_kexpr(7, "demo/k")),
            );
            let send =
                OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(declare)));
            with_send(&send, form, |m| m.outbound).expect("a declaration")
        };
        let stamped = framed(DeclareQosExt::Stamped);
        assert_eq!(stamped.qos, QOS_DECLARE);
        let queue = crate::session_init_params::TxQueueConf::upstream();
        assert!(!stamped.droppable(&queue), "a declaration blocks");
        if <DeclareQosExt as PolicyValue>::DOMAIN.contains(DeclareQosExt::Implied) {
            let implied = framed(DeclareQosExt::Implied);
            assert_eq!(implied.qos, QOS_DECLARE);
            assert_eq!(implied.conduit, stamped.conduit);
            assert!(!implied.droppable(&queue), "a declaration blocks");
        }
    }
}
