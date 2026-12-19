// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a multicast group's transmit state reads of the messages it sends: the items a pull seam
//! or a producer hands over (the owned `owned_send::OwnedSend` of a build with an allocator, the
//! borrowed `MulticastTxPut` of one with none), and the messages a group's producers write from
//! their parts, each handed on as a message lent for the call (`transport_tx::OutboundMessage`):
//! an owned message is framed by the framing a link's owned send takes too
//! (`owned_send::with_send`).
//!
//! Every group sends through its transmit state (`transport_tx::GroupTx`), which mints the
//! channel numbers and frames with the walk a unicast session writes with: the MCU pump's own
//! (`wz_session_mcu::group_drive::GroupTransmit`), the shared stage, and the tokio engine's
//! pipeline. Nothing here frames a datagram.

#[cfg(all(
    feature = "alloc",
    not(feature = "transport-tx-lend"),
    any(
        feature = "codec-push",
        all(feature = "codec-declare", wz_data_send),
        feature = "codec-response-final"
    )
))]
use alloc::vec::Vec;

// R311y227 — the per-priority multicast conduit send-side band type, named by what a group
// publishes on a band of its publisher's: a build that publishes nothing names it qualified.
#[cfg(all(
    feature = "codec-push",
    any(feature = "alloc", feature = "transport-tx-lend")
))]
use crate::qos::Priority;

/// The bytes `body` encodes to, or `None` when its encoder refuses the message.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        all(feature = "codec-declare", wz_data_send),
        feature = "codec-response-final"
    )
))]
fn encoded_size(body: crate::frame_encode::BodyEncoder<'_>) -> Option<usize> {
    #[cfg(feature = "transport-tx-lend")]
    let size = crate::tx_buf::encoded_len(body);
    // A build whose encoders write a vector counts by writing one.
    #[cfg(not(feature = "transport-tx-lend"))]
    let size = {
        let mut bytes = Vec::new();
        match body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes)) {
            Ok(()) => bytes.len(),
            Err(_) => 0,
        }
    };
    (size > 0).then_some(size)
}

/// `f` handed `interest`, an interest written in place ([`crate::lent_control`]), as a
/// message lent for the call: framed as the owned `Interest` is. `None` when its encoder refuses
/// it, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_interest<R>(
    interest: &crate::lent_control::LentInterest<'_>,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    let write = |sink: &mut crate::tx_buf::TxSink<'_>| {
        crate::lent_control::InterestOf(interest).write_wire(sink)
    };
    let body = crate::tx_buf::WireWrite::new(&write);
    let size = encoded_size(body)?;
    Some(f(&crate::transport_tx::OutboundMessage::interest(
        // An interest written in place carries no `ext_qos` (`lent_control::interest_exact`).
        crate::sample::QosLevel::DEFAULT,
        true,
        crate::interest_build::asked_once(interest.header()),
        crate::transport_tx::size_hint(|| size),
        body,
    )))
}

/// `f` handed the answer to a member's interest in liveliness tokens for one held token, written
/// from its parts by the group's one writer of its declarations ([`GroupDeclare::TokenReply`]) as
/// a message lent for the call: framed as the owned reply is, which carries no `ext_qos` and is
/// read as a session of `form` reads an unstamped Declare. `None` when its writer refuses it (a
/// keyexpr past the protocol's bound), with `f` not called.
#[cfg(all(feature = "alloc", feature = "liveliness-token"))]
pub fn multicast_tx_token_reply<R>(
    form: crate::policy::DeclareQosExt,
    token_id: u64,
    keyexpr: &str,
    interest_id: u64,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    multicast_tx_declaration(
        form,
        GroupDeclare::TokenReply {
            token_id,
            keyexpr,
            interest_id,
        },
        f,
    )
}

/// A declaration that answers a member's interest, as the arguments of the writer that makes it
/// ([`crate::lent_control`]): what a group's dispatch hands its reply backing
/// ([`MulticastReply::Declaration`](crate::multicast_reply_sink::MulticastReply::Declaration)).
/// Every backing writes it from these (`multicast_tx_declaration_reply`): one that sends at once
/// where it is written, one that queues it as the bytes written
/// (`owned_send::OwnedSend::written`).
#[cfg(all(
    feature = "alloc",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationReply<'a> {
    /// The final of an interest's answer.
    Final {
        /// The interest it ends.
        interest_id: u64,
    },
    /// A subscriber of the session whose key meets the interest's.
    #[cfg(feature = "declare-subscriber")]
    Subscriber {
        /// The interest it answers.
        interest_id: u64,
        /// The subscriber's id.
        subscriber_id: u64,
        /// The subscriber's key, literal.
        keyexpr: &'a str,
    },
    /// A queryable of the session whose key meets the interest's.
    #[cfg(feature = "declare-queryable")]
    Queryable {
        /// The interest it answers.
        interest_id: u64,
        /// The queryable's id.
        queryable_id: u64,
        /// The queryable's key, literal.
        keyexpr: &'a str,
        /// Whether the queryable is complete.
        complete: bool,
    },
    /// The retraction of an aggregate subscriber the interest was told of, by its id alone.
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    UndeclareSubscriber {
        /// The id the subscriber was declared by.
        subscriber_id: u64,
    },
    /// A keyexpr the session declared to the group, sent to a member that asked for the keyexprs
    /// held now.
    Keyexpr {
        /// The interest it answers.
        interest_id: u64,
        /// The id the keyexpr was declared as.
        mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
        /// The keyexpr, literal.
        keyexpr: &'a str,
    },
}

/// A declaration a group sends, as the arguments of the writer that makes it
/// ([`crate::lent_control`]): an answer to a member's interest, the answer to a member's interest
/// in tokens, an entity of the session told to the group or retracted from it, and a keyexpr the
/// session declares to the group or undeclares. Every one is written by the one writer of the
/// declarations a link and a group send ([`crate::lent_control::LentDeclaration`]), so the encoder
/// of each kind is compiled once into it whoever sends it, and a send is one call of
/// `multicast_tx_declaration` with this value.
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
#[derive(Clone, Copy)]
pub enum GroupDeclare<'a> {
    /// An answer to a member's interest.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    Reply(DeclarationReply<'a>),
    /// The answer to a member's interest in liveliness tokens for one held token, as the token
    /// responder writes it: its envelope carries no `ext_qos`, so it is framed on the default band.
    #[cfg(feature = "liveliness-token")]
    TokenReply {
        /// The held token's id.
        token_id: u64,
        /// The held token's key, literal.
        keyexpr: &'a str,
        /// The interest it answers.
        interest_id: u64,
    },
    /// An entity of the session told to the group, its key named as the group names keys
    /// ([`GroupKey`](crate::declare_form::GroupKey)).
    Announcement {
        /// The kind of entity.
        what: crate::declare_form::GroupDeclaration,
        /// The id the group is told it by.
        id: u64,
        /// Its key, as the group names it.
        key: crate::declare_form::GroupKey<'a>,
    },
    /// The retraction of an entity the group was told of, its key named in its `ext_keyexpr`.
    Retraction {
        /// The kind of entity.
        what: crate::declare_form::GroupDeclaration,
        /// The id the group was told it by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was told it on.
        key: &'a crate::lent_control::NamedKeyexpr,
    },
    /// A keyexpr the session declares to the group.
    Keyexpr {
        /// The id the keyexpr is declared as.
        mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
        /// The keyexpr, literal.
        keyexpr: &'a str,
    },
    /// The undeclaration of a keyexpr the session declared to the group.
    UndeclareKeyexpr {
        /// The id the keyexpr was declared as.
        mapping_id: crate::wire_id::ExprId,
    },
}

#[cfg(all(feature = "alloc", feature = "codec-declare", wz_data_send))]
impl<'a> GroupDeclare<'a> {
    /// The declaration as the arguments of the one writer a link writes its declarations with
    /// too ([`crate::lent_control::LentDeclaration`]), so the encoder of each kind is compiled
    /// once into that writer whoever sends it. `None` for a kind this build has no declaration
    /// plane of, which the senders refuse before they get here
    /// (`multicast_tx_group_announcement`, `multicast_tx_group_retraction`).
    fn parts(self) -> Option<crate::lent_control::LentDeclaration<'a>> {
        // Named by the arms of the kinds this build declares, which may be none.
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        ))]
        use crate::declare_form::GroupDeclaration;
        use crate::lent_control::LentDeclaration as Lent;
        Some(match self {
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Reply(DeclarationReply::Final { interest_id }) => {
                Lent::FinalReply { interest_id }
            }
            #[cfg(feature = "declare-subscriber")]
            Self::Reply(DeclarationReply::Subscriber {
                interest_id,
                subscriber_id,
                keyexpr,
            }) => Lent::SubscriberReply {
                interest_id,
                subscriber_id,
                keyexpr,
            },
            #[cfg(all(
                feature = "declare-queryable",
                any(feature = "liveliness-token", feature = "declare-subscriber")
            ))]
            Self::Reply(DeclarationReply::Queryable {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            }) => Lent::QueryableReply {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            },
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            Self::Reply(DeclarationReply::UndeclareSubscriber { subscriber_id }) => {
                Lent::UndeclareSubscriber {
                    id: subscriber_id,
                    key: None,
                }
            }
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Reply(DeclarationReply::Keyexpr {
                interest_id,
                mapping_id,
                keyexpr,
            }) => Lent::KeyexprReply {
                interest_id,
                mapping_id,
                keyexpr,
            },
            #[cfg(feature = "liveliness-token")]
            Self::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            } => Lent::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            },
            #[cfg(feature = "declare-subscriber")]
            Self::Announcement {
                what: GroupDeclaration::Subscriber,
                id,
                key,
            } => Lent::Subscriber {
                id,
                mapping_id: key.mapping_id,
                suffix: key.suffix,
            },
            #[cfg(feature = "declare-queryable")]
            Self::Announcement {
                what: GroupDeclaration::Queryable { complete },
                id,
                key,
            } => Lent::Queryable {
                id,
                mapping_id: key.mapping_id,
                suffix: key.suffix,
                info: crate::queryable_info::QueryableInfo::local(complete),
            },
            #[cfg(feature = "liveliness-token")]
            Self::Announcement {
                what: GroupDeclaration::Token,
                id,
                key,
            } => Lent::Token {
                id,
                mapping_id: key.mapping_id,
                suffix: key.suffix,
            },
            #[cfg(feature = "declare-subscriber")]
            Self::Retraction {
                what: GroupDeclaration::Subscriber,
                id,
                key,
            } => Lent::UndeclareSubscriber {
                id,
                key: Some(key.ext()),
            },
            #[cfg(feature = "declare-queryable")]
            Self::Retraction {
                what: GroupDeclaration::Queryable { .. },
                id,
                key,
            } => Lent::UndeclareQueryable {
                id,
                key: Some(key.ext()),
            },
            #[cfg(feature = "liveliness-token")]
            Self::Retraction {
                what: GroupDeclaration::Token,
                id,
                key,
            } => Lent::UndeclareToken {
                id,
                key: Some(key.ext()),
            },
            #[cfg(not(all(
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "liveliness-token"
            )))]
            Self::Announcement { .. } | Self::Retraction { .. } => return None,
            Self::Keyexpr {
                mapping_id,
                keyexpr,
            } => Lent::Keyexpr {
                mapping_id,
                suffix: keyexpr,
            },
            Self::UndeclareKeyexpr { mapping_id } => Lent::UndeclareKeyexpr { mapping_id },
        })
    }
}

/// `f` handed `declaration`, written in `form` from its parts by the one writer of the declarations
/// a link and a group send ([`crate::lent_control::LentDeclaration`]), as a message lent for the call:
/// framed and counted as its owned `Declare` is, on the band its own `ext_qos` names. `None`
/// when its writer refuses it (a keyexpr past the protocol's bound) or this build has no plane of
/// its kind, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-declare", wz_data_send))]
pub fn multicast_tx_declaration<R>(
    form: crate::policy::DeclareQosExt,
    declaration: GroupDeclare<'_>,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    let declaration = declaration.parts()?;
    let written = declaration.written_as(form);
    let size = encoded_size(crate::tx_buf::WireWrite::new(&|sink| {
        written.write_wire(sink)
    }))?;
    let qos = written.qos();
    Some(f(&crate::transport_tx::OutboundMessage::declaration(
        qos,
        true,
        crate::transport_tx::size_hint(|| size),
        crate::tx_buf::WireWrite::new(&|sink| written.write_wire(sink)),
    )))
}

/// `f` handed `reply`, written in `form` from its parts by the writer of its kind, as a message
/// lent for the call: framed and counted as a declaration of its own `ext_qos`. `None` when its
/// writer refuses it (a keyexpr past the protocol's bound), with `f` not called.
#[cfg(all(
    feature = "alloc",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
pub fn multicast_tx_declaration_reply<R>(
    form: crate::policy::DeclareQosExt,
    reply: DeclarationReply<'_>,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    multicast_tx_declaration(form, GroupDeclare::Reply(reply), f)
}

/// `f` handed the final of the replies to `request_id`, written from its two numbers as a link's
/// writer writes it ([`crate::lent_control::ResponseFinalOf`]), as a message lent for the call:
/// framed and counted as the owned final of the same numbers is, on the band `qos` names
/// and the reliable channel. `None` when its writer refuses it, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-response-final"))]
pub fn multicast_tx_response_final<R>(
    request_id: crate::wire_id::RequestId,
    qos: crate::sample::QosLevel,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    let final_of = crate::lent_control::ResponseFinalOf { request_id, qos };
    let write = |sink: &mut crate::tx_buf::TxSink<'_>| final_of.write_wire(sink);
    let body = crate::tx_buf::WireWrite::new(&write);
    let size = encoded_size(body)?;
    Some(f(&crate::transport_tx::OutboundMessage::response_final(
        qos,
        true,
        crate::transport_tx::size_hint(|| size),
        body,
    )))
}

/// `f` handed a queryable's reply written from the parts its stage lends
/// ([`crate::lent_response::ResponseWriter`]), as a message lent for the call: framed and counted
/// as the owned `Response` the same parts build is, on the band their `qos` names and the reliable
/// channel. `None` when its writer refuses it, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-response"))]
pub fn multicast_tx_reply_parts<R>(
    parts: crate::reply_stage::ReplyParts<'_>,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    let writer = crate::lent_response::ResponseWriter::new(parts).ok()?;
    let size = writer.encoded_len().ok()?;
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| writer.encode_tx(sink);
    // Counted as the owned `Response` the same parts build is.
    #[cfg(feature = "transport-stats")]
    let class = crate::network_message::reply_parts_stats_class(&parts);
    #[cfg(not(feature = "transport-stats"))]
    let class = crate::stats::NetworkStatsClass::unread();
    Some(f(&crate::transport_tx::OutboundMessage::reply(
        parts.qos,
        true,
        crate::transport_tx::size_hint(|| size),
        class,
        crate::tx_buf::WireWrite::new(&body),
    )))
}

/// `f` handed the get `writer` writes from its borrowed parts
/// ([`crate::lent_request::RequestWriter`]), as a message lent for the call: framed as the owned
/// `Request` is, on the band its own `ext_qos` (`qos`) names, reliable. `None` when its writer
/// refuses it, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "request-query"))]
pub fn multicast_tx_request<R>(
    writer: &crate::lent_request::RequestWriter<'_>,
    qos: crate::sample::QosLevel,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| writer.encode_tx(sink);
    // Counted by the writer's one layout laid out into nothing, as a link's get is.
    let size = writer.encoded_len().ok().filter(|&size| size > 0)?;
    #[cfg(feature = "transport-stats")]
    let class = crate::network_message::get_stats_class(writer, |_| None);
    #[cfg(not(feature = "transport-stats"))]
    let class = crate::stats::NetworkStatsClass::unread();
    Some(f(&crate::transport_tx::OutboundMessage::query(
        qos,
        true,
        crate::transport_tx::size_hint(|| size),
        class,
        crate::tx_buf::WireWrite::new(&body),
    )))
}

/// The announcement of the entity `what` as `id` on `key` to a group, written in `form` from
/// its parts ([`GroupDeclare::Announcement`]) and handed to `f` as a message lent for the call
/// ([`multicast_tx_declaration`]); refused with `LengthOutOfRange` for a key past the protocol's
/// bound, and `FeatureDisabled` for a kind this build has no declaration plane of.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
pub fn multicast_tx_group_announcement<R>(
    form: crate::policy::DeclareQosExt,
    what: crate::declare_form::GroupDeclaration,
    id: u64,
    key: crate::declare_form::GroupKey<'_>,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Result<R, crate::send_wire_error::SendWireError> {
    use crate::send_wire_error::SendWireError;
    if !has_plane_of(what) {
        return Err(SendWireError::FeatureDisabled);
    }
    multicast_tx_declaration(form, GroupDeclare::Announcement { what, id, key }, f).ok_or(
        SendWireError::Codec(sce_forge_runtime::codec::CodecError::LengthOutOfRange),
    )
}

/// The retraction of the entity `what` as `id` from a group, naming `key`, written in `form`
/// from its parts ([`GroupDeclare::Retraction`]), its key's `ext_keyexpr` body on the stack, and handed to `f`
/// as a message lent for the call; refused with `LengthOutOfRange` for a key past the build's
/// longest, and `FeatureDisabled` for a kind this build has no declaration plane of.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
pub fn multicast_tx_group_retraction<R>(
    form: crate::policy::DeclareQosExt,
    what: crate::declare_form::GroupDeclaration,
    id: u64,
    key: crate::declare_form::GroupKey<'_>,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Result<R, crate::send_wire_error::SendWireError> {
    use crate::send_wire_error::SendWireError;
    let refused = SendWireError::Codec(sce_forge_runtime::codec::CodecError::LengthOutOfRange);
    // A group holds no limits snapshot of its own: its key is bounded by the build's longest. The
    // key is read before the kind, so a key past it is refused whatever its kind.
    let mut named = crate::lent_control::NamedKeyexpr::empty();
    named
        .name(
            key.mapping_id,
            key.suffix.unwrap_or(""),
            crate::limits::MaxKeyexprBytesHeld::default(),
        )
        .map_err(|_| refused)?;
    if !has_plane_of(what) {
        return Err(SendWireError::FeatureDisabled);
    }
    multicast_tx_declaration(
        form,
        GroupDeclare::Retraction {
            what,
            id,
            key: &named,
        },
        f,
    )
    .ok_or(refused)
}

/// Whether this build has the declaration plane of `what`: the kinds a group is told of and has
/// retracted, which the group's writer has an arm for.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
fn has_plane_of(what: crate::declare_form::GroupDeclaration) -> bool {
    use crate::declare_form::GroupDeclaration;
    (cfg!(feature = "declare-subscriber") && what == GroupDeclaration::Subscriber)
        || (cfg!(feature = "declare-queryable")
            && matches!(what, GroupDeclaration::Queryable { .. }))
        || (cfg!(feature = "liveliness-token") && what == GroupDeclaration::Token)
}

/// A Put or a Del a group session publishes, written from its parts
/// ([`crate::lent_push::write_publication`]) and handed to `f` as a message lent for the call:
/// framed as the owned Push of the same publication is, on `priority` and the channel
/// `reliable`. The writer's refusal, `LengthOutOfRange` (a key, a payload or a field past its
/// bound, which the owned builders refuse alike), with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_publication<R>(
    key: crate::declare_form::GroupKey<'_>,
    kind: crate::sample::SampleKind,
    value: &[u8],
    meta: &crate::metadata::PushMetadata,
    reliable: bool,
    priority: Priority,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Result<R, sce_forge_runtime::codec::CodecError> {
    #[cfg(feature = "pubsub-qos")]
    let qos = meta.qos.unwrap_or(crate::sample::QosLevel::DEFAULT);
    #[cfg(not(feature = "pubsub-qos"))]
    let qos = crate::sample::QosLevel::DEFAULT;
    let crate::declare_form::GroupKey { mapping_id, suffix } = key;
    let run = crate::byte_run::RunRef::of(value);
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| {
        crate::lent_push::write_publication(sink, mapping_id, suffix, kind, &run, meta)
    };
    // A publication with no body field has its length worked out from its parts, so its writer
    // runs once, into the frame; one a field rides is counted by a run of the writer.
    let size = match crate::lent_push::publication_len(mapping_id, suffix, kind, &run, meta) {
        Some(len) => (len > 0).then_some(len),
        None => encoded_size(crate::tx_buf::WireWrite::new(&body)),
    }
    .ok_or(sce_forge_runtime::codec::CodecError::LengthOutOfRange)?;
    // The attachment is counted as far as the build writes it.
    #[cfg(all(feature = "transport-stats", feature = "pubsub-attachment"))]
    let attachment = meta.attachment.map_or(0, <[u8]>::len);
    #[cfg(all(feature = "transport-stats", not(feature = "pubsub-attachment")))]
    let attachment = 0;
    #[cfg(feature = "transport-stats")]
    let class = crate::network_message::publication_stats_class(
        mapping_id,
        suffix,
        kind,
        value.len(),
        attachment,
        |_| None,
    );
    #[cfg(not(feature = "transport-stats"))]
    let class = crate::stats::NetworkStatsClass::unread();
    Ok(f(&crate::transport_tx::OutboundMessage::publication(
        priority,
        reliable,
        qos,
        crate::transport_tx::size_hint(|| size),
        class,
        crate::tx_buf::WireWrite::new(&body),
    )))
}

/// How many datagrams a push of `send` can take on a group of `params` over a link whose
/// datagram carries `datagram` bytes, never fewer than it takes: one for a message that fits one frame, its fragment count for one that does not,
/// measured over the body the push encodes and the frame budget it cuts by
/// (`chain_frames`). Without `transport-fragmentation` no
/// message is cut, so every message counts one. What a sender that reserves the room of a whole
/// chain on a group's lanes before it pushes asks for, as the unicast send asks its link for the
/// room of every frame of a chain.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_frames(
    send: &crate::owned_send::OwnedSend,
    params: &crate::multicast_params::MulticastParams,
    datagram: u16,
) -> usize {
    #[cfg(feature = "transport-fragmentation")]
    {
        crate::owned_send::with_send(send, params.policy.declare_qos_ext(), |message| {
            #[cfg(feature = "transport-tx-lend")]
            let body_len = crate::tx_buf::try_encoded_len(message.body);
            #[cfg(not(feature = "transport-tx-lend"))]
            let body_len = {
                let mut buf = Vec::new();
                let written = {
                    let mut sink = crate::tx_buf::TxSink::new(&mut buf);
                    message.body.write_body(&mut sink)
                };
                written.map(|()| buf.len())
            };
            // A body the codec cannot write is refused by the push itself; one frame is asked.
            body_len.map_or(1, |len| {
                crate::frame_encode::chain_frames(len, params.frame_budget(datagram))
            })
        })
        .unwrap_or(1)
    }
    #[cfg(not(feature = "transport-fragmentation"))]
    {
        let _ = (send, params, datagram);
        1
    }
}

/// Convenience builder: a literal-keyexpr Put on the RELIABLE channel and the DEFAULT band, zenoh's
/// put default (zenoh-pico `Z_RELIABILITY_DEFAULT = Z_RELIABILITY_RELIABLE`, api/constants.h:203,
/// multicast included; the reliable channel has no retransmit on either implementation, pico rx.c
/// "only monotonic SNs are ensured", so the flag selects the SN ring and the frame's R flag, not a
/// delivery guarantee). Composes [`build_push_literal`](crate::push_build::build_push_literal);
/// richer pushes build their `OwnedSend` themselves.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_put_literal(
    keyexpr_suffix: &str,
    payload: &[u8],
) -> Result<crate::owned_send::OwnedSend, sce_forge_runtime::codec::CodecError> {
    Ok(crate::owned_send::OwnedSend::publication(
        crate::push_build::build_push_literal(keyexpr_suffix, payload)?,
        true,
        Priority::DEFAULT,
    ))
}

// ─────────── the pull seam of a build with no allocator ───────────
//
// A node with no allocator offers its group a Put borrowed over the text and the bytes the caller
// holds, written by the borrowed `Push` (`crate::lent_push::literal_put`) into the slots of its
// transmit state's driver, through the walk every group send takes
// ([`multicast_tx_offer_encoded`]).

/// A `Put` the multicast TX seam of a build with no allocator is offered: the
/// literal keyexpr and the payload as the caller holds them, borrowed for the call
/// that frames them. What an owned publication is on the heap profile, with no
/// owned message and no box: nothing here outlives the emit.
#[cfg(all(feature = "codec-push", feature = "transport-tx-lend"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MulticastTxPut<'a> {
    /// The keyexpr, literal (the `id == 0` form, its suffix carried inline).
    pub keyexpr: &'a str,
    /// The payload.
    pub payload: &'a [u8],
    /// Channel selection, as for an owned publication: reliable mints on the
    /// reliable ring, best-effort on the other.
    pub reliable: bool,
    /// The QoS band, clamped as the heap emit clamps it (to DEFAULT unless the group
    /// negotiated `is_qos` under `transport-qos`).
    pub priority: Priority,
}

#[cfg(all(feature = "codec-push", feature = "transport-tx-lend"))]
impl<'a> MulticastTxPut<'a> {
    /// A reliable, DEFAULT-band Put: `multicast_put_literal`'s item, borrowed.
    pub const fn literal(keyexpr: &'a str, payload: &'a [u8]) -> Self {
        Self {
            keyexpr,
            payload,
            reliable: true,
            priority: Priority::DEFAULT,
        }
    }
}

/// What the pull seam of a multicast drive loop yields, in the form of the build's profile: an
/// owned message with how it is sent (`owned_send::OwnedSend`) on a build with an allocator, a
/// borrowed `MulticastTxPut` on one with none, and nothing (`NoOffer`) on a build that has
/// neither. The lifetime is the borrow the slot profile's form holds and the heap profile's does
/// not need, so one signature serves every build.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token",
        feature = "declare-subscriber"
    )
))]
pub type MulticastTxOffer<'a> = crate::owned_send::OwnedSend;
/// See the heap form of this alias.
#[cfg(all(
    not(feature = "alloc"),
    feature = "codec-push",
    feature = "transport-tx-lend"
))]
pub type MulticastTxOffer<'a> = MulticastTxPut<'a>;
/// See the heap form of this alias.
#[cfg(not(any(
    all(
        feature = "alloc",
        any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-token",
            feature = "declare-subscriber"
        )
    ),
    all(
        not(feature = "alloc"),
        feature = "codec-push",
        feature = "transport-tx-lend"
    )
)))]
pub type MulticastTxOffer<'a> = NoOffer;

/// What the pull seam of a build that frames no message a group sends yields: nothing.
#[cfg(not(any(
    all(
        feature = "alloc",
        any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-token",
            feature = "declare-subscriber"
        )
    ),
    all(
        not(feature = "alloc"),
        feature = "codec-push",
        feature = "transport-tx-lend"
    )
)))]
#[derive(Debug)]
pub enum NoOffer {}

/// A reliable, DEFAULT-band literal Put as the build's [`MulticastTxOffer`]: the owned message
/// `multicast_put_literal` builds on the heap profile, or the borrowed `MulticastTxPut` over
/// `keyexpr` and `payload` on a build with no allocator. One call for both, so a caller that queues
/// a Put names no profile. `None` when the owned message cannot be built (a keyexpr longer than the
/// codec's text bound); the borrowed form is refused where it is written
/// ([`multicast_tx_offer_encoded`]).
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_offer_put_literal<'a>(
    keyexpr: &'a str,
    payload: &'a [u8],
) -> Option<MulticastTxOffer<'a>> {
    multicast_put_literal(keyexpr, payload).ok()
}
/// See the heap form of this function.
#[cfg(all(
    not(feature = "alloc"),
    feature = "codec-push",
    feature = "transport-tx-lend"
))]
pub fn multicast_tx_offer_put_literal<'a>(
    keyexpr: &'a str,
    payload: &'a [u8],
) -> Option<MulticastTxOffer<'a>> {
    Some(MulticastTxPut::literal(keyexpr, payload))
}

/// `f` handed `offer`, what a group's pull seam yields, as a message lent for the call, which a
/// group's transmit state sends as it sends every message (`transport_tx::GroupTx::send_at_once`):
/// the owned message of the heap profile framed as a link frames its owned sends
/// (`owned_send::with_send`, a Declare read as a session of `form` reads it), or on a build with no allocator the borrowed Put, a publication on
/// its band and channel with the default QoS a literal Put carries, written from the `Push` over
/// the caller's key and bytes (`lent_push::literal_put`). `None` when the message does not frame
/// (an undecoded body, a Put whose key is past the protocol's `u16` length), with `f` not called.
/// A build with no allocator counts nothing (`transport-stats` names the heap), so its count holds
/// nothing.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "liveliness-token",
    feature = "declare-subscriber"
))]
pub fn multicast_tx_offer_encoded<R>(
    offer: &MulticastTxOffer<'_>,
    form: crate::policy::DeclareQosExt,
    f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
) -> Option<R> {
    #[cfg(feature = "alloc")]
    {
        crate::owned_send::with_send(offer, form, |message| f(&message))
    }
    #[cfg(all(
        not(feature = "alloc"),
        feature = "codec-push",
        feature = "transport-tx-lend"
    ))]
    {
        // A borrowed offer is a Put, which no form reads.
        let _ = form;
        let push = crate::lent_push::literal_put(offer.keyexpr, offer.payload).ok()?;
        let body = |sink: &mut crate::tx_buf::TxSink<'_>| push.encode(sink);
        let size = crate::tx_buf::encoded_len(&body);
        Some(f(&crate::transport_tx::OutboundMessage::publication(
            offer.priority,
            offer.reliable,
            crate::sample::QosLevel::DEFAULT,
            crate::transport_tx::size_hint(|| size),
            crate::stats::NetworkStatsClass::unread(),
            &body,
        )))
    }
    // A build with neither an allocator nor a lent Put offers nothing.
    #[cfg(all(
        not(feature = "alloc"),
        not(all(feature = "codec-push", feature = "transport-tx-lend"))
    ))]
    {
        let _ = (form, f);
        match *offer {}
    }
}

// A declaration's framing onto a group: the band the group's conduits map it to.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "transport-qos",
    feature = "codec-push",
    feature = "codec-declare"
))]
mod qos_framing_tests {
    use crate::multicast_params::MulticastParams;
    use crate::network_message::NetworkMessage;
    use crate::owned_send::{with_send, OwnedSend};
    use crate::qos::Priority;
    use crate::session_init_params::TxQueueConf;
    use crate::transport_tx::GroupTxLimits;
    use crate::WhatAmI;

    fn params(is_qos: bool) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([1, 2, 3, 4]),
            lease_ms: 5_000,
            join_interval_ms: 50,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// A declaration rides the Control band as a link sends it, mapped by the group's conduits: a
    /// group that runs QoS mints it on its Control conduit, one without on its one DEFAULT conduit,
    /// as zenoh's pipeline maps every message. Turned red by a mapping that puts a declaration on
    /// DEFAULT whatever the group runs, or one that names Control on a group without QoS.
    #[test]
    fn a_declaration_rides_the_control_band_the_groups_conduits_map() {
        let send = OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(
            fx::stamped(fx::declare(fx::decl_kexpr(7, "demo/test"))),
        )));
        let message = with_send(&send, crate::policy::DeclareQosExt::Stamped, |message| {
            message.outbound
        })
        .expect("a declaration");
        assert!(message.conduit.reliable);
        assert_eq!(
            GroupTxLimits::of_group(&params(true), 1_450).conduit_of(message.conduit.priority),
            Priority::Control
        );
        assert_eq!(
            GroupTxLimits::of_group(&params(false), 1_450).conduit_of(message.conduit.priority),
            Priority::DEFAULT
        );
    }
}

// An owned message a group sends, framed, written and counted for the datagrams it takes.
#[cfg(all(test, feature = "alloc", feature = "codec-push"))]
mod push_tests {
    use super::*;
    use crate::multicast_params::MulticastParams;
    use crate::network_message::NetworkMessage;
    use crate::owned_send::{with_send, OwnedSend};
    use crate::session_init_params::TxQueueConf;
    #[cfg(feature = "transport-fragmentation")]
    use crate::sn::{mask_from_res, MulticastTxConduits};
    use crate::transport_tx::{Conduit, GroupTxLimits};
    use crate::WhatAmI;
    use alloc::vec::Vec;

    fn params(batch_size: u16) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([1, 2, 3, 4]),
            lease_ms: 5_000,
            join_interval_ms: 50,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    fn put(reliable: bool, payload: &[u8]) -> OwnedSend {
        OwnedSend::publication(
            crate::push_build::build_push_literal("k", payload).unwrap(),
            reliable,
            Priority::DEFAULT,
        )
    }

    /// The bytes `body` writes.
    fn written(body: crate::frame_encode::BodyEncoder<'_>) -> Vec<u8> {
        let mut bytes = Vec::new();
        body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))
            .expect("the message encodes");
        bytes
    }

    /// An owned message is framed by what its kind reads its band off: a publication by its
    /// publisher's band and channel, a final by its query's `ext_qos` on the reliable channel,
    /// droppable and express as that QoS says, a declaration as a control message by its own
    /// `ext_qos`. Turned red by an arm of `owned_send::with_send` that frames a kind by another
    /// rule, as a Push read by its own `ext_qos` on the reliable channel.
    #[test]
    fn an_owned_message_is_framed_as_its_kind_reads_its_band() {
        let push = crate::push_build::build_push_literal("k", b"v").unwrap();
        let qos = crate::declare_ext_qos::read_push_qos(&push);
        let framed = with_send(
            &OwnedSend::publication(push, false, Priority::DataHigh),
            crate::policy::DeclareQosExt::Stamped,
            |m| m.outbound,
        )
        .expect("a publication");
        assert_eq!(
            (framed.conduit, framed.qos),
            (Conduit::new(Priority::DataHigh, false), qos)
        );
        #[cfg(feature = "codec-response-final")]
        {
            use crate::qos::CongestionControl;
            use crate::sample::QosLevel;
            let qos = QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true);
            let last = OwnedSend::reliable(NetworkMessage::ResponseFinal(
                crate::response_final_build::build_response_final(7, qos),
            ));
            let framed = with_send(&last, crate::policy::DeclareQosExt::Stamped, |m| m.outbound)
                .expect("a final");
            assert_eq!(
                (framed.conduit, framed.qos),
                (Conduit::new(Priority::DataHigh, true), qos)
            );
            assert!(
                framed.droppable(&crate::session_init_params::TxQueueConf::upstream()),
                "dropped as its congestion control says"
            );
            assert!(framed.express(), "an express final leaves at once");
        }
        #[cfg(feature = "codec-declare")]
        {
            let declare = fx::stamped(fx::declare(fx::decl_kexpr(7, "demo/test")));
            let qos = crate::declare_ext_qos::read_declare_qos(
                &declare,
                crate::policy::DeclareQosExt::Stamped,
            );
            let send =
                OwnedSend::reliable(NetworkMessage::Declare(alloc::boxed::Box::new(declare)));
            let framed = with_send(&send, crate::policy::DeclareQosExt::Stamped, |m| m.outbound)
                .expect("a declaration");
            assert_eq!(
                (framed.conduit, framed.qos),
                (Conduit::new(Priority::Control, true), qos)
            );
        }
    }

    /// A Push a router relays as its bytes, encoded once for its fan-out, is handed to a transport
    /// as the owned Push of the same message is: on the same conduit and channel, with the same QoS
    /// and bound, written as the same bytes. Turned red by a relayed send whose bytes are written
    /// other than as they are, or framed on another band, channel or QoS.
    #[test]
    fn a_relayed_push_is_handed_on_as_the_push_it_encodes() {
        for reliable in [true, false] {
            let owned = put(reliable, b"value");
            let Some(NetworkMessage::Push(push)) = owned.message() else {
                unreachable!("a put is a Push");
            };
            let encoded = crate::encoded_push::RelayPush::leaf(push, "k")
                .expect("a literal key")
                .encode();
            let relayed = OwnedSend::relayed(encoded, reliable, Priority::RealTime);
            let owned = OwnedSend::new(
                owned.into_message().expect("an owned message"),
                reliable,
                Priority::RealTime,
            );
            assert!(relayed.message().is_none(), "a relayed Push is bytes");
            assert!(!relayed.is_reply());
            assert_eq!(
                with_send(&relayed, crate::policy::DeclareQosExt::Stamped, |m| m
                    .outbound),
                with_send(&owned, crate::policy::DeclareQosExt::Stamped, |m| m
                    .outbound),
                "reliable {reliable}"
            );
            assert_eq!(
                with_send(
                    &relayed,
                    crate::policy::DeclareQosExt::Stamped,
                    |m| written(m.body)
                ),
                with_send(&owned, crate::policy::DeclareQosExt::Stamped, |m| written(
                    m.body
                )),
                "reliable {reliable}"
            );
        }
    }

    /// A relayed Push a rewriter asks for is read back as the owned message, and is that message
    /// from then on. Turned red by a rewrite that reaches no message, or one read back other than
    /// as the bytes say.
    #[test]
    fn a_relayed_push_is_read_back_for_a_rewrite() {
        let owned = put(true, b"value");
        let Some(NetworkMessage::Push(push)) = owned.message() else {
            unreachable!("a put is a Push");
        };
        let encoded = crate::encoded_push::RelayPush::leaf(push, "k")
            .expect("a literal key")
            .encode();
        let mut relayed = OwnedSend::relayed(encoded, true, Priority::DEFAULT);
        let Ok(NetworkMessage::Push(read_back)) = relayed.message_mut() else {
            panic!("the bytes read back as a Push");
        };
        assert_eq!(**read_back, **push);
        let Some(NetworkMessage::Push(kept)) = relayed.message() else {
            panic!("a message from then on");
        };
        assert_eq!(**kept, **push);
    }

    /// The writer an owned message is handed with writes the bytes its own codec writes: a Put,
    /// and a final where the build has one. Turned red by an arm that writes another message.
    #[test]
    fn an_owned_messages_writer_writes_its_own_bytes() {
        let send = put(true, b"value");
        let Some(NetworkMessage::Push(push)) = send.message() else {
            unreachable!("a put is a Push");
        };
        let mut own: Vec<u8> = Vec::new();
        push.encode(&mut crate::tx_buf::TxSink::new(&mut own))
            .expect("the message encodes");
        assert!(!own.is_empty(), "CONTROL: the Put has bytes");
        assert_eq!(
            with_send(&send, crate::policy::DeclareQosExt::Stamped, |m| written(
                m.body
            )),
            Some(own)
        );
        #[cfg(feature = "codec-response-final")]
        {
            let qos = crate::sample::QosLevel::DEFAULT;
            let response_final = crate::response_final_build::build_response_final(7, qos);
            let mut own: Vec<u8> = Vec::new();
            response_final
                .encode(&mut crate::tx_buf::TxSink::new(&mut own))
                .expect("the message encodes");
            let last = OwnedSend::reliable(NetworkMessage::ResponseFinal(response_final));
            assert_eq!(
                with_send(&last, crate::policy::DeclareQosExt::Stamped, |m| written(
                    m.body
                )),
                Some(own)
            );
        }
    }

    /// Where a frame is sized by it, an owned message is bounded by what it encodes to, so a larger
    /// payload counts for at least its length more. Turned red by a bound read off another message
    /// than the one framed.
    #[cfg(not(feature = "tx-lend-only"))]
    #[test]
    fn an_owned_message_is_bounded_by_what_it_encodes_to() {
        let bound = |send: &OwnedSend| {
            with_send(send, crate::policy::DeclareQosExt::Stamped, |m| {
                m.outbound.size
            })
            .expect("framed")
        };
        let small = put(true, b"v");
        assert_eq!(
            bound(&small),
            with_send(&small, crate::policy::DeclareQosExt::Stamped, |m| written(
                m.body
            )
            .len())
            .expect("written")
        );
        let large = bound(&put(true, &[7u8; 300]));
        assert!(
            large >= bound(&small) + 299,
            "{} then {large}",
            bound(&small)
        );
    }

    /// What a sender that reserves the room of a whole chain on a group asks for: one datagram
    /// for a message that fits a frame, and for one past the group's batch no fewer datagrams
    /// than the message is sent as. Turned red by a count of one for every message, which
    /// leaves each fragment after the first to ask for room no reservation holds.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_message_is_counted_no_fewer_datagrams_than_it_is_sent_as() {
        assert_eq!(
            multicast_tx_frames(&put(true, b"x"), &params(2_048), 1_450),
            1
        );

        // Cut by the link's datagram, which carries less than the group's batch.
        let group = params(2_048);
        let counted = multicast_tx_frames(&put(true, &[0x5a; 400]), &group, 64);
        let mut tx_sn = MulticastTxConduits::new(mask_from_res(group.seq_num_res));
        let sn = tx_sn.mint(Priority::DEFAULT, true);
        let frame = crate::frame_encode::encode_frame_with_push_qos(
            crate::sn::to_wire(sn),
            crate::push_build::build_push_literal("k", &[0x5a; 400]).unwrap(),
            true,
            None,
        );
        let sent = crate::frame_encode::multicast_frame_or_fragments(
            frame,
            sn,
            true,
            group.frame_budget(64),
            &mut tx_sn,
            None,
        )
        .len();
        assert!(
            sent >= 2,
            "400 bytes at a datagram of 64 is a chain: {sent}"
        );
        assert!(counted >= sent, "counted {counted}, sent {sent}");
    }

    /// A build that cuts no chain sends every message as one frame, so one datagram is all a
    /// reservation of it holds, however long the message.
    #[cfg(not(feature = "transport-fragmentation"))]
    #[test]
    fn without_fragmentation_every_push_is_counted_one_datagram() {
        assert_eq!(
            multicast_tx_frames(&put(true, b"x"), &params(2_048), 1_450),
            1
        );
        assert_eq!(
            multicast_tx_frames(&put(true, &[0x5a; 400]), &params(64), 1_450),
            1
        );
    }

    /// The final of a query's replies written from its two numbers is handed to a group as its
    /// owned form is: the same framing, the same body bytes and the same count, with the default
    /// QoS and with one that names a band. Turned red by a final that carries another id or QoS
    /// than `build_response_final` (`multicast_tx_response_final`), or one framed on another band
    /// or channel than the owned one.
    #[cfg(feature = "codec-response-final")]
    #[test]
    fn a_response_final_written_from_its_numbers_is_framed_as_the_owned_one_is() {
        use crate::qos::CongestionControl;
        use crate::sample::QosLevel;
        let qualities = [
            QosLevel::DEFAULT,
            QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true),
        ];
        for qos in qualities {
            let owned = OwnedSend::reliable(NetworkMessage::ResponseFinal(
                crate::response_final_build::build_response_final(7, qos),
            ));
            let by_owned = with_send(&owned, crate::policy::DeclareQosExt::Stamped, |m| {
                (m.outbound, written(m.body))
            })
            .expect("the owned final");
            #[cfg(feature = "transport-stats")]
            let owned_class = with_send(&owned, crate::policy::DeclareQosExt::Stamped, |m| {
                *m.count.class()
            })
            .expect("the owned final");
            let by_lent = multicast_tx_response_final(7, qos, |lent| {
                #[cfg(feature = "transport-stats")]
                assert_eq!(*lent.count.class(), owned_class);
                (lent.outbound, written(lent.body))
            })
            .expect("a final written from its numbers");
            assert_eq!(by_lent, by_owned, "{qos:?}");
        }
    }

    /// A compressing group frames one byte under its batch, for the `BatchHeader` that is
    /// counted inside it; a plain group frames to the whole batch.
    #[test]
    fn a_compressing_group_frames_one_byte_under_its_batch() {
        assert_eq!(params(2_048).frame_budget(u16::MAX), 2_048);
        let squeezing = |batch_size| MulticastParams {
            compression: true,
            ..params(batch_size)
        };
        assert_eq!(squeezing(2_048).frame_budget(u16::MAX), 2_047);
        assert_eq!(squeezing(0).frame_budget(u16::MAX), 0);
        #[cfg(feature = "transport-compression")]
        assert_eq!(
            MulticastParams::BATCH_HEADER_BYTES,
            crate::compression::BATCH_HEADER_BYTES
        );
    }

    /// A group is framed to the datagram of a link that carries less than its batch, the
    /// `BatchHeader` of a compressing one inside it, and to its own batch over a link that carries
    /// as much or more. Turned red by a datagram taken when it is the larger, or a batch taken
    /// when it is.
    #[test]
    fn a_group_is_framed_to_the_datagram_of_a_link_that_carries_less() {
        let group = params(2_048);
        for (datagram, batch) in [(1_450, 1_450), (2_048, 2_048), (9_000, 2_048)] {
            assert_eq!(group.batch_on(datagram), batch, "{datagram}");
            assert_eq!(
                GroupTxLimits::of_group(&group, datagram).frame_budget,
                usize::from(batch),
                "{datagram}"
            );
        }
        let squeezing = MulticastParams {
            compression: true,
            ..params(2_048)
        };
        assert_eq!(squeezing.frame_budget(1_450), 1_449);
    }
}

/// A group's declaration written from its parts is the bytes of a peer's, built apart from the
/// writer, and is framed as that one is.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-push",
    feature = "codec-declare"
))]
mod group_declarations_written_from_parts {
    use super::*;
    use crate::declare_form::{GroupDeclaration, GroupKey};
    use alloc::vec::Vec;

    /// The `Declare` a peer answers with for `reply` in `form`, built apart from the writer, the
    /// oracle its writer is held to: `None` for a keyexpr past the protocol's bound, which the
    /// writer refuses.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn owned_answer(
        reply: DeclarationReply<'_>,
        form: crate::policy::DeclareQosExt,
    ) -> Option<crate::transport_profile::owned::DeclareOwned> {
        let within = |keyexpr: &str| keyexpr.len() <= usize::from(u16::MAX);
        let answer = match reply {
            DeclarationReply::Final { interest_id } => {
                fx::answering(fx::declare(fx::decl_final()), interest_id)
            }
            #[cfg(feature = "declare-subscriber")]
            DeclarationReply::Subscriber {
                interest_id,
                subscriber_id,
                keyexpr,
            } => {
                if !within(keyexpr) {
                    return None;
                }
                fx::answering(
                    fx::declare(fx::decl_subscriber(subscriber_id, 0, Some(keyexpr))),
                    interest_id,
                )
            }
            #[cfg(feature = "declare-queryable")]
            DeclarationReply::Queryable {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            } => {
                if !within(keyexpr) {
                    return None;
                }
                fx::answering(
                    fx::declare(fx::decl_queryable_with_info(
                        queryable_id,
                        0,
                        Some(keyexpr),
                        complete,
                        0,
                    )),
                    interest_id,
                )
            }
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            DeclarationReply::UndeclareSubscriber { subscriber_id } => {
                fx::declare(fx::undecl_subscriber(subscriber_id))
            }
            DeclarationReply::Keyexpr {
                interest_id,
                mapping_id,
                keyexpr,
            } => {
                if !within(keyexpr) {
                    return None;
                }
                fx::answering(
                    fx::declare(fx::decl_kexpr(mapping_id.get().into(), keyexpr)),
                    interest_id,
                )
            }
        };
        Some(fx::stamped_if(
            form == crate::policy::DeclareQosExt::Stamped,
            answer,
        ))
    }

    /// The bytes `body` writes.
    fn written(body: crate::frame_encode::BodyEncoder<'_>) -> Vec<u8> {
        let mut bytes = Vec::new();
        body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))
            .expect("written");
        bytes
    }

    /// Every kind this build has a declaration plane of.
    fn kinds() -> Vec<GroupDeclaration> {
        Vec::from([
            #[cfg(feature = "declare-subscriber")]
            GroupDeclaration::Subscriber,
            #[cfg(feature = "declare-queryable")]
            GroupDeclaration::Queryable { complete: true },
            #[cfg(feature = "declare-queryable")]
            GroupDeclaration::Queryable { complete: false },
            #[cfg(feature = "liveliness-token")]
            GroupDeclaration::Token,
        ])
    }

    /// The keys a group names: a literal, an alias with a suffix, an alias alone, and a multi-byte
    /// id.
    fn keys() -> [GroupKey<'static>; 4] {
        [
            GroupKey {
                mapping_id: 0,
                suffix: Some("demo/group/a"),
            },
            GroupKey {
                mapping_id: 7,
                suffix: Some("/**"),
            },
            GroupKey {
                mapping_id: 7,
                suffix: None,
            },
            GroupKey {
                mapping_id: 300,
                suffix: Some("/x"),
            },
        ]
    }

    /// The announcement of `what` as `id` on `key` in the stamped form, built apart from the
    /// writer as a peer's is.
    fn announced(
        what: GroupDeclaration,
        id: u64,
        key: GroupKey<'_>,
    ) -> crate::transport_profile::owned::DeclareOwned {
        let GroupKey { mapping_id, suffix } = key;
        fx::stamped(match what {
            GroupDeclaration::Subscriber => {
                fx::declare(fx::decl_subscriber(id, mapping_id, suffix))
            }
            GroupDeclaration::Queryable { complete } => fx::declare(fx::decl_queryable_with_info(
                id, mapping_id, suffix, complete, 0,
            )),
            GroupDeclaration::Token => fx::declare(fx::decl_token(id, mapping_id, suffix)),
        })
    }

    /// The retraction of `what` as `id`, naming `key` in its `ext_keyexpr`, in the stamped
    /// form, built apart from the writer as a peer's is.
    fn retracted(
        what: GroupDeclaration,
        id: u64,
        key: GroupKey<'_>,
    ) -> crate::transport_profile::owned::DeclareOwned {
        let (mapping_id, suffix) = (key.mapping_id, key.suffix.unwrap_or(""));
        fx::stamped(match what {
            GroupDeclaration::Subscriber => {
                fx::declare(fx::undecl_subscriber_naming(id, mapping_id, suffix))
            }
            GroupDeclaration::Queryable { .. } => {
                fx::declare(fx::undecl_queryable_naming(id, mapping_id, suffix))
            }
            GroupDeclaration::Token => fx::declare(fx::undecl_token_naming(id, mapping_id, suffix)),
        })
    }

    /// A retraction written from its parts is a peer's retraction of the entity (the key in its
    /// `ext_keyexpr`), counted as long as it is, and framed as a declaration. Turned red by a
    /// retraction that names its key apart from the peer's, or by one that drops the key.
    #[test]
    fn a_group_retraction_written_from_its_parts_is_its_builders_bytes() {
        let mut compared = 0usize;
        for what in kinds() {
            for key in keys() {
                let owned = retracted(what, 5, key);
                let expected = written(crate::tx_buf::WireWrite::new(
                    &|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink),
                ));
                let (bytes, framing) = multicast_tx_group_retraction(
                    crate::policy::DeclareQosExt::Stamped,
                    what,
                    5,
                    key,
                    |m| (written(m.body), m.outbound),
                )
                .expect("a retraction written from its parts");
                assert_eq!(bytes, expected, "{what:?} on {key:?}");
                assert_eq!(
                    framing,
                    crate::transport_tx::Outbound::control(
                        crate::declare_ext_qos::read_declare_qos(
                            &owned,
                            crate::policy::DeclareQosExt::Stamped
                        ),
                        true,
                        crate::transport_tx::size_hint(|| expected.len()),
                    )
                );
                compared += 1;
            }
        }
        assert_eq!(compared, kinds().len() * keys().len());
    }

    /// An announcement written from its parts is a peer's announcement of the entity. Turned red by
    /// a writer that announces another id, key or queryable info than the peer's.
    #[test]
    fn a_group_announcement_written_from_its_parts_is_its_builders_bytes() {
        let mut compared = 0usize;
        for what in kinds() {
            for key in keys() {
                let owned = announced(what, 5, key);
                let expected = written(crate::tx_buf::WireWrite::new(
                    &|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink),
                ));
                let bytes = multicast_tx_group_announcement(
                    crate::policy::DeclareQosExt::Stamped,
                    what,
                    5,
                    key,
                    |m| written(m.body),
                )
                .expect("an announcement written from its parts");
                assert_eq!(bytes, expected, "{what:?} on {key:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, kinds().len() * keys().len());
    }

    /// A keyexpr the session declares to the group and its undeclaration, written from their parts
    /// by the group's one writer, are the bytes of a peer's (one with a multi-byte id and key among
    /// them), counted as long as they are and framed as a declaration; a keyexpr past the
    /// protocol's bound is refused with `f` not called. Turned red by a writer arm that declares
    /// another id or key, or carries another envelope, than the peer's.
    #[test]
    fn a_keyexpr_declared_to_the_group_is_its_builders_bytes() {
        let long = "k".repeat(300);
        let mut compared = 0usize;
        for (id, keyexpr) in [(1, "demo/k"), (300, long.as_str())] {
            let mapping_id = core::num::NonZero::new(id).expect("a declared id");
            let cases = [
                (
                    GroupDeclare::Keyexpr {
                        mapping_id,
                        keyexpr,
                    },
                    fx::stamped(fx::declare(fx::decl_kexpr(id.into(), keyexpr))),
                ),
                (
                    GroupDeclare::UndeclareKeyexpr { mapping_id: id },
                    fx::stamped(fx::declare(fx::undecl_kexpr(id.into()))),
                ),
            ];
            for (declaration, owned) in cases {
                let expected = written(crate::tx_buf::WireWrite::new(
                    &|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink),
                ));
                let (bytes, framing) = multicast_tx_declaration(
                    crate::policy::DeclareQosExt::Stamped,
                    declaration,
                    |m| (written(m.body), m.outbound),
                )
                .expect("a declaration written from its parts");
                assert_eq!(bytes, expected, "{id} {keyexpr:?}");
                assert_eq!(
                    framing,
                    crate::transport_tx::Outbound::control(
                        crate::declare_ext_qos::read_declare_qos(
                            &owned,
                            crate::policy::DeclareQosExt::Stamped
                        ),
                        true,
                        crate::transport_tx::size_hint(|| expected.len()),
                    )
                );
                compared += 1;
            }
        }
        assert_eq!(compared, 4);

        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = GroupDeclare::Keyexpr {
            mapping_id: core::num::NonZero::new(5).expect("a declared id"),
            keyexpr: &past,
        };
        let mut called = false;
        assert!(
            multicast_tx_declaration(crate::policy::DeclareQosExt::Stamped, refused, |_| called =
                true)
            .is_none()
        );
        assert!(!called, "a refused declaration is handed to nobody");
    }

    /// A kind this build has no declaration plane of is refused as `FeatureDisabled` by the
    /// announcement and the retraction, with `f` not called, and the one send of a declaration
    /// refuses it if it is handed one all the same. Turned red by a sender that writes a kind it
    /// has no plane of, or reports its refusal as another error.
    #[cfg(not(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    )))]
    #[test]
    fn a_kind_without_its_plane_is_refused_before_it_is_written() {
        use crate::send_wire_error::SendWireError;
        let missing = Vec::from([
            #[cfg(not(feature = "declare-subscriber"))]
            GroupDeclaration::Subscriber,
            #[cfg(not(feature = "declare-queryable"))]
            GroupDeclaration::Queryable { complete: true },
            #[cfg(not(feature = "liveliness-token"))]
            GroupDeclaration::Token,
        ]);
        assert!(!missing.is_empty(), "this build lacks one plane at least");
        let mut named = crate::lent_control::NamedKeyexpr::empty();
        named
            .name(0, "demo/k", crate::limits::MaxKeyexprBytesHeld::default())
            .expect("a named key");
        for what in missing {
            for key in keys() {
                let mut called = false;
                assert_eq!(
                    multicast_tx_group_announcement(
                        crate::policy::DeclareQosExt::Stamped,
                        what,
                        5,
                        key,
                        |_| called = true
                    )
                    .err(),
                    Some(SendWireError::FeatureDisabled),
                    "{what:?} on {key:?}"
                );
                assert_eq!(
                    multicast_tx_group_retraction(
                        crate::policy::DeclareQosExt::Stamped,
                        what,
                        5,
                        key,
                        |_| called = true
                    )
                    .err(),
                    Some(SendWireError::FeatureDisabled),
                    "{what:?} on {key:?}"
                );
                assert!(!called, "a refused kind is handed to nobody");
            }
            let mut called = false;
            assert!(multicast_tx_declaration(
                crate::policy::DeclareQosExt::Stamped,
                GroupDeclare::Announcement {
                    what,
                    id: 5,
                    key: keys()[0],
                },
                |_| called = true
            )
            .is_none());
            assert!(multicast_tx_declaration(
                crate::policy::DeclareQosExt::Stamped,
                GroupDeclare::Retraction {
                    what,
                    id: 5,
                    key: &named,
                },
                |_| called = true
            )
            .is_none());
            assert!(!called, "the send refuses a kind it has no writer arm for");
        }
    }

    /// The answer to a member's interest in tokens is the bytes of a peer's token reply, counted
    /// as long as it is and framed at the QoS that reply reads as; a keyexpr past the protocol's
    /// bound is refused with `f` not called. Turned red by a writer that answers with another
    /// header, id or key than the peer's reply, a size that is not its length, or a framing that
    /// reads another QoS than the peer's reply.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_token_reply_is_written_as_a_peers_reply() {
        let long = "k".repeat(300);
        let cases: [(u64, &str, u64); 3] = [
            (0, "demo/token", 0),
            (9, "demo/**", 42),
            (300, long.as_str(), 70_000),
        ];
        for (token_id, keyexpr, interest_id) in cases {
            let bytes = fx::answering(
                fx::declare(fx::decl_token(token_id, 0, Some(keyexpr))),
                interest_id,
            )
            .try_as_borrowed()
            .expect("a fixture has a borrowed view")
            .encode_to_vec();
            let owned = wz_codecs::lent::Declare::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&bytes),
            )
            .and_then(|reply| {
                reply.try_into_owned_in::<crate::transport_profile::TransportStorage>()
            })
            .expect("an owned reply");
            let expected = written(crate::tx_buf::WireWrite::new(
                &|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink),
            ));
            for form in [
                crate::policy::DeclareQosExt::Stamped,
                crate::policy::DeclareQosExt::Implied,
            ] {
                let (bytes, framing) =
                    multicast_tx_token_reply(form, token_id, keyexpr, interest_id, |m| {
                        (written(m.body), m.outbound)
                    })
                    .expect("a reply written from the borrowed one");
                assert_eq!(bytes, expected, "token {token_id} on {keyexpr}");
                assert_eq!(
                    framing,
                    crate::transport_tx::Outbound::control(
                        crate::declare_ext_qos::read_declare_qos(&owned, form),
                        true,
                        crate::transport_tx::size_hint(|| expected.len()),
                    )
                );
            }
        }
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let mut called = false;
        assert!(multicast_tx_token_reply(
            crate::policy::DeclareQosExt::Stamped,
            1,
            &past,
            2,
            |_| called = true
        )
        .is_none());
        assert!(!called, "a refused reply is handed to nobody");
    }

    /// Every answer to an interest this build writes from its parts: a final, a keyexpr (one with
    /// a multi-byte id and key), and with their planes a subscriber, a queryable of each
    /// completeness and an aggregate subscriber's retraction.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn answers(long: &str) -> Vec<DeclarationReply<'_>> {
        let key = core::num::NonZero::new(300).expect("a declared id");
        Vec::from([
            DeclarationReply::Final { interest_id: 42 },
            DeclarationReply::Keyexpr {
                interest_id: 42,
                mapping_id: key,
                keyexpr: "demo/k",
            },
            DeclarationReply::Keyexpr {
                interest_id: 70_000,
                mapping_id: key,
                keyexpr: long,
            },
            #[cfg(feature = "declare-subscriber")]
            DeclarationReply::Subscriber {
                interest_id: 42,
                subscriber_id: 9,
                keyexpr: "demo/s",
            },
            #[cfg(feature = "declare-queryable")]
            DeclarationReply::Queryable {
                interest_id: 42,
                queryable_id: 9,
                keyexpr: "demo/q",
                complete: true,
            },
            #[cfg(feature = "declare-queryable")]
            DeclarationReply::Queryable {
                interest_id: 42,
                queryable_id: 9,
                keyexpr: "demo/q",
                complete: false,
            },
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            DeclarationReply::UndeclareSubscriber { subscriber_id: 9 },
        ])
    }

    /// An answer to an interest written from its parts is the bytes of the owned `Declare` a
    /// backing that queues owned items builds, counted as long as it is, and framed and tallied as
    /// that one is; a keyexpr past the protocol's bound is refused with `f` not called. Turned red
    /// by a writer of a kind that answers with another header, id, key or info than a peer's
    /// (`LentDeclaration`'s writer), a size that is not its
    /// length, or a framing or a tally that reads another QoS than the owned reply's.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    #[test]
    fn an_answer_written_from_its_parts_is_the_owned_replys_bytes() {
        let long = "k".repeat(300);
        let mut compared = 0usize;
        for reply in answers(&long) {
            let owned =
                owned_answer(reply, crate::policy::DeclareQosExt::Stamped).expect("an owned reply");
            let expected = written(crate::tx_buf::WireWrite::new(
                &|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink),
            ));
            let (bytes, framing) =
                multicast_tx_declaration_reply(crate::policy::DeclareQosExt::Stamped, reply, |m| {
                    (written(m.body), m.outbound)
                })
                .expect("an answer written from its parts");
            assert_eq!(bytes, expected, "{reply:?}");
            assert_eq!(
                framing,
                crate::transport_tx::Outbound::control(
                    crate::declare_ext_qos::read_declare_qos(
                        &owned,
                        crate::policy::DeclareQosExt::Stamped
                    ),
                    true,
                    crate::transport_tx::size_hint(|| expected.len()),
                ),
                "{reply:?}"
            );
            #[cfg(feature = "transport-stats")]
            {
                let tally = multicast_tx_declaration_reply(
                    crate::policy::DeclareQosExt::Stamped,
                    reply,
                    |m| m.count,
                )
                .expect("an answer");
                let owned_send = crate::owned_send::OwnedSend::reliable(
                    crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(
                        owned.clone(),
                    )),
                );
                let of_owned = crate::owned_send::with_send(
                    &owned_send,
                    crate::policy::DeclareQosExt::Stamped,
                    |m| m.count,
                )
                .expect("framed");
                assert_eq!(*tally.class(), *of_owned.class(), "{reply:?}");
            }
            compared += 1;
        }
        assert_eq!(compared, answers(&long).len());

        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = DeclarationReply::Keyexpr {
            interest_id: 42,
            mapping_id: core::num::NonZero::new(5).expect("a declared id"),
            keyexpr: &past,
        };
        assert!(
            owned_answer(refused, crate::policy::DeclareQosExt::Stamped).is_none(),
            "the owned form refuses it too"
        );
        let mut called = false;
        assert!(multicast_tx_declaration_reply(
            crate::policy::DeclareQosExt::Stamped,
            refused,
            |_| called = true
        )
        .is_none());
        assert!(!called, "a refused answer is handed to nobody");
    }

    /// A declaration written from its parts is counted as the owned one is, a control message of
    /// the declare kind on the band of its own QoS with no payload; so is the answer to a member's
    /// interest in tokens, and an interest is one of the interest kind on the default band. Turned
    /// red by a lent control message counted as another kind or on another band.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_control_message_written_from_its_parts_is_counted_by_its_kind() {
        use crate::stats::{MessageLabel, NetworkStatsClass};
        let declare = NetworkStatsClass::control(MessageLabel::Declare);
        let mut compared = 0usize;
        for what in kinds() {
            for key in keys() {
                let tally = multicast_tx_group_announcement(
                    crate::policy::DeclareQosExt::Stamped,
                    what,
                    5,
                    key,
                    |m| m.count,
                )
                .expect("an announcement written from its parts");
                assert_eq!(*tally.class(), declare, "{what:?} on {key:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, kinds().len() * keys().len());

        let interest = crate::lent_control::interest_final(9);
        let tally = multicast_tx_interest(&interest, |m| m.count).expect("an interest");
        assert_eq!(
            *tally.class(),
            NetworkStatsClass::control(MessageLabel::Interest)
        );

        #[cfg(feature = "liveliness-token")]
        {
            let tally = multicast_tx_token_reply(
                crate::policy::DeclareQosExt::Stamped,
                9,
                "demo/token",
                42,
                |m| m.count,
            )
            .expect("a reply");
            assert_eq!(*tally.class(), declare);
        }
    }
}

/// A group's publication written from its parts is the bytes of the owned Push the group would
/// have built for it, named as the group's publish names its key.
#[cfg(all(test, feature = "alloc", feature = "codec-push"))]
mod group_publications_written_from_parts {
    use super::*;
    use crate::metadata::PushMetadata;
    use crate::push_build;
    use crate::sample::SampleKind;
    use alloc::vec::Vec;

    /// The bytes `body` writes.
    fn written(body: crate::frame_encode::BodyEncoder<'_>) -> Vec<u8> {
        let mut bytes = Vec::new();
        body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))
            .expect("written");
        bytes
    }

    /// The publication written from `(mapping_id, suffix)`, as the group's publish writes it.
    fn lent(
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        kind: SampleKind,
        meta: &PushMetadata,
    ) -> Vec<u8> {
        multicast_tx_publication(
            crate::declare_form::GroupKey { mapping_id, suffix },
            kind,
            b"value",
            meta,
            true,
            Priority::DEFAULT,
            |message| {
                let bytes = written(message.body);
                // Worked out from the parts where no body field rides, counted by the writer
                // where one does: either way the bytes the frame carries.
                #[cfg(not(feature = "tx-lend-only"))]
                assert_eq!(
                    message.outbound.size,
                    bytes.len(),
                    "the size the push is asked with"
                );
                bytes
            },
        )
        .expect("written from its parts")
    }

    /// A literal key, named `(0, Some(keyexpr))` as the group's publish names it, and an aliased
    /// one, each a Put and a Del, plain and with metadata, are the owned builders' bytes, and the
    /// size each is pushed with is its length. Turned red by a literal named another way than the
    /// owned literal Push names it, or by a size worked out from the parts that is not the bytes
    /// written (`lent_push::publication_len`).
    #[test]
    fn a_group_publication_written_from_its_parts_is_its_builders_bytes() {
        #[cfg_attr(not(feature = "pubsub-qos"), allow(unused_mut))]
        let mut metas = alloc::vec![
            PushMetadata::default(),
            PushMetadata {
                attachment: Some(&[1, 2, 3]),
                ..PushMetadata::default()
            },
        ];
        #[cfg(feature = "pubsub-qos")]
        metas.push(PushMetadata {
            qos: Some(
                crate::sample::QosLevel::DEFAULT
                    .with_congestion(crate::qos::CongestionControl::Drop),
            ),
            ..PushMetadata::default()
        });
        let mut compared = 0usize;
        for meta in &metas {
            let literal_put =
                push_build::build_push_literal_with_meta("demo/group", b"value", meta)
                    .expect("put");
            let literal_del =
                push_build::build_push_del_literal_with_meta("demo/group", meta).expect("del");
            let aliased_put =
                push_build::build_push_aliased_with_meta(7, Some("/x"), b"value", meta)
                    .expect("aliased put");
            let aliased_del = push_build::build_push_del_aliased_with_meta(7, Some("/x"), meta)
                .expect("aliased del");
            let owned = |push: &crate::wire::PushOwned| {
                written(crate::tx_buf::WireWrite::new(
                    &crate::frame_encode::push_body(push),
                ))
            };
            assert_eq!(
                lent(0, Some("demo/group"), SampleKind::Put, meta),
                owned(&literal_put)
            );
            assert_eq!(
                lent(0, Some("demo/group"), SampleKind::Del, meta),
                owned(&literal_del)
            );
            assert_eq!(
                lent(7, Some("/x"), SampleKind::Put, meta),
                owned(&aliased_put)
            );
            assert_eq!(
                lent(7, Some("/x"), SampleKind::Del, meta),
                owned(&aliased_del)
            );
            compared += 4;
        }
        assert_eq!(compared, metas.len() * 4);
    }

    /// The class a count holds.
    #[cfg(feature = "transport-stats")]
    fn read(tally: &crate::transport_tx::TxCount) -> crate::stats::NetworkStatsClass {
        *tally.class()
    }

    /// What the publication written from `(mapping_id, suffix)` on the band `DataHigh` is counted
    /// as.
    #[cfg(feature = "transport-stats")]
    fn lent_tally(
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        kind: SampleKind,
        meta: &PushMetadata<'_>,
    ) -> crate::stats::NetworkStatsClass {
        multicast_tx_publication(
            crate::declare_form::GroupKey { mapping_id, suffix },
            kind,
            b"value",
            meta,
            true,
            Priority::DataHigh,
            |message| read(&message.count),
        )
        .expect("written from its parts")
    }

    /// What the owned `push` queued on the band `DataHigh` is counted as.
    #[cfg(feature = "transport-stats")]
    fn owned_tally(push: crate::wire::PushOwned) -> crate::stats::NetworkStatsClass {
        read(
            &crate::owned_send::with_send(
                &crate::owned_send::OwnedSend::publication(push, true, Priority::DataHigh),
                crate::policy::DeclareQosExt::Stamped,
                |m| m.count,
            )
            .expect("framed"),
        )
    }

    /// A publication written from its parts is counted as the owned Push of the same parts is: on
    /// the band its publisher chose, by its kind, the space of its key, and its payload with its
    /// attachment, a Del by its attachment alone. Turned red by a lent class read off other parts
    /// than the owned one's: a Del sized by its value, an attachment left out, an admin key read
    /// as a user one.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_group_publication_written_from_its_parts_is_counted_as_its_owned_push() {
        use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};
        let attached = PushMetadata {
            attachment: Some(&[1, 2, 3]),
            ..PushMetadata::default()
        };
        let plain = PushMetadata::default();
        let mut compared = 0usize;
        for meta in [&plain, &attached] {
            for keyexpr in ["demo/group", "@/group"] {
                let put =
                    push_build::build_push_literal_with_meta(keyexpr, b"value", meta).expect("put");
                let del = push_build::build_push_del_literal_with_meta(keyexpr, meta).expect("del");
                assert_eq!(
                    lent_tally(0, Some(keyexpr), SampleKind::Put, meta),
                    owned_tally(put)
                );
                assert_eq!(
                    lent_tally(0, Some(keyexpr), SampleKind::Del, meta),
                    owned_tally(del)
                );
                compared += 2;
            }
            let put = push_build::build_push_aliased_with_meta(7, Some("/x"), b"value", meta)
                .expect("aliased put");
            let del = push_build::build_push_del_aliased_with_meta(7, Some("/x"), meta)
                .expect("aliased del");
            assert_eq!(
                lent_tally(7, Some("/x"), SampleKind::Put, meta),
                owned_tally(put)
            );
            assert_eq!(
                lent_tally(7, Some("/x"), SampleKind::Del, meta),
                owned_tally(del)
            );
            compared += 2;
        }
        assert_eq!(compared, 12);
        // The cells themselves, so that a rule both readings got wrong alike is caught too: the
        // attachment counts where the build writes it.
        let attachment = if cfg!(feature = "pubsub-attachment") {
            3
        } else {
            0
        };
        assert_eq!(
            lent_tally(0, Some("@/group"), SampleKind::Put, &attached),
            NetworkStatsClass::net(
                MessageLabel::Put,
                StatMessage::Put,
                StatSpace::Admin,
                "value".len() + attachment
            )
        );
        assert_eq!(
            lent_tally(7, Some("/x"), SampleKind::Del, &attached),
            NetworkStatsClass::net(
                MessageLabel::Del,
                StatMessage::Del,
                StatSpace::User,
                attachment
            )
        );
    }
}

/// A get written from its parts is counted as the owned `Request` of the same parts is.
#[cfg(all(
    test,
    feature = "transport-stats",
    feature = "codec-push",
    feature = "request-query"
))]
mod lent_get_tallies {
    use super::*;
    use crate::query_parts::{GetParts, QueryParts};
    use crate::reply_stage::EncodingParts;
    use crate::wire_key::WireKey;

    /// Every key form, a get with no value, with a value under the zero encoding and under one
    /// with a schema, with and without an attachment, on two bands: the lent tally is the owned
    /// `Request`'s, a query counted by its value's payload and its attachment. Turned red by a
    /// value counted with its encoding, an attachment left out, a key read into another space, or
    /// a band other than the query's own.
    #[test]
    fn a_get_written_from_its_parts_is_counted_as_its_owned_request() {
        use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};
        let keys = [
            WireKey::literal("demo/**").expect("a literal"),
            WireKey::literal("@/demo").expect("a literal"),
            WireKey::from_parts(300, Some("/tail")).expect("an id and a suffix"),
        ];
        let values: [Option<(EncodingParts<'_>, &[u8])>; 3] = [
            None,
            Some((
                EncodingParts {
                    packed_id: 0,
                    schema: None,
                },
                b"payload",
            )),
            Some((
                EncodingParts {
                    packed_id: 0x0B,
                    schema: Some(b"json"),
                },
                b"{}",
            )),
        ];
        let attachments: [&[u8]; 2] = [b"", b"attached"];
        let bands = [
            crate::sample::QosLevel::DEFAULT,
            crate::declare_ext_qos::QOS_DECLARE,
        ];
        let tally_of = |parts: GetParts<'_>| {
            let writer =
                crate::lent_request::RequestWriter::new(parts, crate::policy::QueryForm::DEFAULT);
            multicast_tx_request(&writer, parts.query.qos, |m| *m.count.class())
                .expect("written from its parts")
        };
        let mut compared = 0usize;
        for key in keys {
            for value in values {
                for attachment in attachments {
                    for qos in bands {
                        let parts = GetParts {
                            rid: 7,
                            key,
                            query: QueryParts {
                                value,
                                attachment,
                                qos,
                                ..QueryParts::PLAIN
                            },
                        };
                        let owned = crate::owned_send::with_send(
                            &crate::owned_send::OwnedSend::reliable(
                                crate::network_message::NetworkMessage::Request(
                                    alloc::boxed::Box::new(
                                        parts
                                            .owned_request(crate::policy::QueryForm::DEFAULT)
                                            .expect("built"),
                                    ),
                                ),
                            ),
                            crate::policy::DeclareQosExt::Stamped,
                            |m| m.count,
                        )
                        .expect("framed");
                        assert_eq!(tally_of(parts), *owned.class(), "{parts:?}");
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 3 * 3 * 2 * 2);
        // The cell itself, so that a rule both readings got wrong alike is caught too: the value
        // and the attachment count where the build writes them.
        let value = if cfg!(feature = "query-value") {
            "payload".len()
        } else {
            0
        };
        let attachment = if cfg!(feature = "query-attachment") {
            "attached".len()
        } else {
            0
        };
        let admin = GetParts {
            rid: 7,
            key: WireKey::literal("@/demo").expect("a literal"),
            query: QueryParts {
                value: values[1],
                attachment: b"attached",
                ..QueryParts::PLAIN
            },
        };
        assert_eq!(
            tally_of(admin),
            NetworkStatsClass::net(
                MessageLabel::Query,
                StatMessage::Query,
                StatSpace::Admin,
                value + attachment
            )
        );
    }
}

/// A reply a group's dispatch stages is counted as its owned record is, whichever form it is
/// handed in.
#[cfg(all(
    test,
    feature = "transport-stats",
    feature = "codec-push",
    feature = "codec-response"
))]
mod reply_tallies {
    use super::*;
    use crate::qos::{CongestionControl, Priority};
    use crate::reply_stage::{PartsBody, PartsKind, ReplyParts};
    use crate::sample::QosLevel;
    use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};

    /// The class a count holds.
    fn read(tally: &crate::transport_tx::TxCount) -> NetworkStatsClass {
        *tally.class()
    }

    /// What the owned `Response` the parts build is counted as, queued as the item a backing
    /// that keeps owned replies queues.
    fn owned(parts: &ReplyParts<'_>) -> NetworkStatsClass {
        let response = crate::query::QueryReply::from_parts(parts)
            .into_response()
            .expect("the owned reply");
        read(
            &crate::owned_send::with_send(
                &crate::owned_send::OwnedSend::reliable(
                    crate::network_message::NetworkMessage::Response(alloc::boxed::Box::new(
                        response,
                    )),
                ),
                crate::policy::DeclareQosExt::Stamped,
                |m| m.count,
            )
            .expect("framed"),
        )
    }

    /// A reply's parts: of `body` with `attachment`, stamped with `keyexpr`, on the band
    /// `DataHigh`.
    fn parts<'a>(
        keyexpr: &'a str,
        body: PartsBody<'a>,
        attachment: Option<&'a [u8]>,
    ) -> ReplyParts<'a> {
        ReplyParts::new(
            9,
            keyexpr,
            Some((&[1, 2, 3, 4], 5)),
            QosLevel::from_parts(Priority::DataHigh, CongestionControl::Block, false),
            PartsKind::Reply {
                body,
                encoding: None,
                timestamp: None,
                attachment: attachment.map(crate::byte_run::ReplyRun::of),
                source_info: None,
            },
        )
    }

    /// A reply written from its parts is counted as the owned `Response` the same parts build: a
    /// Put by its payload and attachment, a Del by its attachment, each in its key's space and on
    /// its own band. Turned red by a lent reply counted by other bytes, in another space or on
    /// another band than the owned one.
    #[test]
    fn a_reply_written_from_its_parts_is_counted_as_its_owned_response() {
        let mut compared = 0usize;
        for keyexpr in ["demo/a", "@/a"] {
            for body in [
                PartsBody::Put(crate::byte_run::ReplyRun::of(b"answer")),
                PartsBody::Del,
            ] {
                for attachment in [None, Some(&b"att"[..])] {
                    let parts = parts(keyexpr, body, attachment);
                    let expected = owned(&parts);
                    assert_eq!(
                        read(
                            &multicast_tx_reply_parts(parts, |m| m.count)
                                .expect("written from its parts")
                        ),
                        expected,
                        "{keyexpr}"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 2 * 2 * 2);
        // The cell itself, so that a rule both readings got wrong alike is caught too.
        let attachment = if cfg!(feature = "pubsub-attachment") {
            3
        } else {
            0
        };
        assert_eq!(
            read(
                &multicast_tx_reply_parts(
                    parts(
                        "@/a",
                        PartsBody::Put(crate::byte_run::ReplyRun::of(b"answer")),
                        Some(&b"att"[..])
                    ),
                    |m| m.count
                )
                .expect("written from its parts")
            ),
            NetworkStatsClass::net(
                MessageLabel::Reply,
                StatMessage::Reply,
                StatSpace::Admin,
                "answer".len() + attachment
            )
        );
    }

    /// The answer to a member's interest, queued as its owned message (what an engine that keeps
    /// owned replies takes from `GroupKeyexprAnswers::take_answers`), is counted as a control
    /// message of the declare kind, and is a reply. Turned red by an owned answer counted as data,
    /// or one `NetworkMessage::is_reply` does not read as a reply.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_declare_reply_is_counted_as_a_control_declaration() {
        let send = crate::owned_send::OwnedSend::reliable(
            crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(fx::stamped(
                fx::answering(fx::declare(fx::decl_final()), 7),
            ))),
        );
        assert!(send.is_reply(), "the final of an interest's answer");
        assert_eq!(
            read(
                &crate::owned_send::with_send(&send, crate::policy::DeclareQosExt::Stamped, |m| m
                    .count)
                .expect("framed")
            ),
            NetworkStatsClass::control(MessageLabel::Declare)
        );
    }
}
