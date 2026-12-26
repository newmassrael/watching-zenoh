// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Push a router routes, as the receive read it: lent where its frame lies, or held whole.
//!
//! A router reads a few facts of a Push before it knows where the Push goes: the key it names,
//! the node it came from and the hops it has left, its timestamp, and whether its payload names
//! shared memory. They are read here off either form, so a route is computed on what the receive
//! lent, and the Push is relayed from the bytes it came as
//! ([`crate::encoded_push::RelayPush`]). Each fact is read by the rule the owned readers apply,
//! so both forms of one Push answer alike.

use wz_codecs::msg_put::MsgPutExtensionsHas0x12;
use wz_codecs::push::{PushView, PushViewVariant};

use crate::ext_nodeid::{read_two_z64_of, read_z64_of, NodeId, NODEID_EXT_HEADER};
use crate::message_name::MessageName;
use crate::push_routing_context::HOPLIMIT_EXT_HEADER;
use crate::sample::{extract_source_info_in, kept_source_info, TimestampHint, TimestampZid};
use crate::wire::parts::WireexprOwnedVariant;
use crate::wire::{PushOwned, PushOwnedVariant};
use crate::wireexpr_resolve::{id_and_suffix, parts_name_a_declaration, ViewedParts};

/// A Push a router routes. `'a` is the borrow of the Push for the route; `'f` is the frame a lent
/// one lies in, in which the codec's lent messages are invariant.
#[derive(Clone, Copy, Debug)]
pub enum RoutedPush<'a, 'f: 'a> {
    /// A Push the receive lent, read where its frame lies, with the bytes after its key expression
    /// as they arrived ([`tail_of`]), which a destination is sent without the Push made whole.
    Lent(&'a PushView<'f>, &'f [u8]),
    /// A Push held whole: one a group brought, or one a test made.
    Held(&'a PushOwned),
}

impl<'a, 'f: 'a> RoutedPush<'a, 'f> {
    /// The parts of the key the Push names: its id (0 for a literal), its suffix, and whether the
    /// id is the sender's (`M=1`).
    pub fn key(&self) -> ViewedParts<'a> {
        match *self {
            Self::Lent(push, _) => ViewedParts::of(&push.keyexpr.body),
            Self::Held(push) => {
                let (id, suffix) = id_and_suffix(&push.keyexpr.body);
                ViewedParts {
                    id,
                    suffix,
                    senders: matches!(push.keyexpr.body, WireexprOwnedVariant::WireexprLocal(_)),
                }
            }
        }
    }

    /// Whether the key names a declared keyexpr whole: an id with no suffix
    /// ([`crate::wireexpr_resolve::wireexpr_names_a_declaration`]).
    pub fn names_a_declaration(&self) -> bool {
        let key = self.key();
        parts_name_a_declaration(key.id, key.suffix)
    }

    /// The routing-context source `node_id` (`ext_nodeid`), 0 when the Push carries none
    /// ([`crate::push_routing_context::read_push_source`]).
    pub fn source(&self) -> NodeId {
        let source = match *self {
            Self::Lent(push, _) => read_z64_of(
                crate::ext_view::walked(push.extensions.as_option()),
                NODEID_EXT_HEADER,
            ),
            Self::Held(push) => read_z64_of(held_chain(push), NODEID_EXT_HEADER),
        };
        source.map_or(0, |value| value as NodeId)
    }

    /// The source `node_id` and the mesh hop limit, read in one walk of the chain: what a transit
    /// re-forward reads of a Push ([`Self::source`],
    /// [`crate::push_routing_context::read_push_hoplimit`]).
    pub fn source_and_hoplimit(&self) -> (NodeId, Option<u16>) {
        let (source, hop) = match *self {
            Self::Lent(push, _) => read_two_z64_of(
                crate::ext_view::walked(push.extensions.as_option()),
                NODEID_EXT_HEADER,
                HOPLIMIT_EXT_HEADER,
            ),
            Self::Held(push) => {
                read_two_z64_of(held_chain(push), NODEID_EXT_HEADER, HOPLIMIT_EXT_HEADER)
            }
        };
        (
            source.map_or(0, |value| value as NodeId),
            hop.map(|value| value as u16),
        )
    }

    /// Whether the body is a Put: the only body a forwarder stamps
    /// ([`crate::push_build::push_is_put`]).
    pub fn is_put(&self) -> bool {
        match *self {
            Self::Lent(push, _) => matches!(push.body, PushViewVariant::CodecZenohMsgPut(_)),
            Self::Held(push) => crate::push_build::push_is_put(push),
        }
    }

    /// The timestamp a Put carries, `None` for any other body
    /// ([`crate::push_build::read_push_timestamp`]).
    pub fn timestamp(&self) -> Option<TimestampHint> {
        match *self {
            Self::Lent(push, _) => match &push.body {
                PushViewVariant::CodecZenohMsgPut(put) => {
                    put.timestamp.as_option().map(|ts| TimestampHint {
                        time: ts.time,
                        zid: TimestampZid::new(ts.zid.into_inner().as_slice()).unwrap_or_default(),
                    })
                }
                _ => None,
            },
            Self::Held(push) => crate::push_build::read_push_timestamp(push),
        }
    }

    /// What tells the Push from every other of its key ([`MessageName`]). A payload laid out in
    /// slices is no part of a name.
    pub fn name(&self) -> Option<MessageName<'a>> {
        let (timestamp, source, payload) = match *self {
            Self::Lent(push, _) => match &push.body {
                PushViewVariant::CodecZenohMsgPut(put) => (
                    put.timestamp
                        .as_option()
                        .map(|ts| (ts.time, ts.zid.into_inner().as_slice())),
                    kept_source_info(put.source_info.as_option()),
                    match &put.extensions_has_0x12 {
                        MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } => {
                            Some(payload.into_inner().as_slice())
                        }
                        _ => None,
                    },
                ),
                PushViewVariant::CodecZenohMsgDel(del) => (
                    del.timestamp
                        .as_option()
                        .map(|ts| (ts.time, ts.zid.into_inner().as_slice())),
                    kept_source_info(del.source_info.as_option()),
                    Some(&[][..]),
                ),
                _ => return None,
            },
            Self::Held(push) => match &push.body {
                PushOwnedVariant::CodecZenohMsgPut(put) => (
                    put.timestamp
                        .as_option()
                        .map(|ts| (ts.time, ts.zid.as_bytes().into_inner().as_slice())),
                    extract_source_info_in(crate::put_payload::chain(put)),
                    crate::put_payload::inline_bytes(put),
                ),
                PushOwnedVariant::CodecZenohMsgDel(del) => (
                    del.timestamp
                        .as_option()
                        .map(|ts| (ts.time, ts.zid.as_bytes().into_inner().as_slice())),
                    extract_source_info_in(
                        crate::held_list::HeldList::entries(&del.extensions).unwrap_or_default(),
                    ),
                    Some(&[][..]),
                ),
                _ => return None,
            },
        };
        MessageName::of(timestamp, source, payload)
    }

    /// Whether the payload is laid out in slices, which is whether it may name shared memory: a
    /// Put whose chain carries the marker ([`crate::put_payload::is_sliced`]).
    pub fn is_sliced(&self) -> bool {
        match *self {
            Self::Lent(push, _) => match &push.body {
                PushViewVariant::CodecZenohMsgPut(put) => matches!(
                    put.extensions_has_0x12,
                    MsgPutExtensionsHas0x12::Has0x12 { .. }
                ),
                _ => false,
            },
            Self::Held(push) => match &push.body {
                PushOwnedVariant::CodecZenohMsgPut(put) => crate::put_payload::is_sliced(put),
                _ => false,
            },
        }
    }

    /// How many payload bytes a Put carries, by the rule of [`crate::put_payload::payload_len`],
    /// and none for any other body: what a router that holds the Push counts it at beside its
    /// entry, whichever form the Push is held in.
    pub fn payload_len(&self) -> usize {
        match *self {
            Self::Lent(push, _) => match &push.body {
                PushViewVariant::CodecZenohMsgPut(put) => crate::put_payload::view_payload_len(put),
                _ => 0,
            },
            Self::Held(push) => match &push.body {
                PushOwnedVariant::CodecZenohMsgPut(put) => crate::put_payload::payload_len(put),
                _ => 0,
            },
        }
    }

    /// The QoS the Push carries ([`crate::declare_ext_qos::read_push_qos`]).
    pub fn qos(&self) -> crate::sample::QosLevel {
        match *self {
            Self::Lent(push, _) => crate::declare_ext_qos::read_qos_of(crate::ext_view::walked(
                push.extensions.as_option(),
            )),
            Self::Held(push) => crate::declare_ext_qos::read_push_qos(push),
        }
    }

    /// Whether the payload names shared memory, which a session maps for its own peer. A lent Put
    /// is read as naming it whenever its payload is laid out in slices ([`Self::is_sliced`]): its
    /// slices are not resolved on the route, and a sliced Put that names none is only sent a
    /// message of its own where shared bytes would have done.
    #[cfg(feature = "transport-shm")]
    pub fn carries_shared_memory(&self) -> bool {
        match *self {
            Self::Lent(..) => self.is_sliced(),
            Self::Held(push) => match &push.body {
                PushOwnedVariant::CodecZenohMsgPut(put) => {
                    !crate::put_payload::shm_descriptors(put).is_empty()
                }
                _ => false,
            },
        }
    }

    /// The class the network counters charge the Push to when it is sent under `keyexpr`
    /// ([`crate::network_message::push_stats_class_under`]).
    #[cfg(feature = "transport-stats")]
    pub fn stats_class_under(&self, keyexpr: &str) -> crate::stats::NetworkStatsClass {
        match *self {
            #[cfg(wz_relay_wire)]
            Self::Lent(push, _) => {
                crate::network_message::push_view_stats_class_under(push, keyexpr)
            }
            // A build whose receive keeps no bytes of a lent Push relays none by them, and has no
            // reader of the class off a view: the class is the owned form's, the rule being one.
            #[cfg(not(wz_relay_wire))]
            Self::Lent(push, _) => match crate::wire::push_of_view(push) {
                Ok(push) => crate::network_message::push_stats_class_under(&push, keyexpr),
                Err(_) => crate::stats::NetworkStatsClass::net(
                    crate::stats::MessageLabel::Put,
                    crate::stats::StatMessage::Put,
                    crate::stats::StatSpace::of_keyexpr(keyexpr),
                    0,
                ),
            },
            Self::Held(push) => crate::network_message::push_stats_class_under(push, keyexpr),
        }
    }
}

/// The bytes of `record`, one Push's whole encoding as `view` was read from it, after its key
/// expression: its extensions, then its body, which every key form of the Push shares. `None`
/// when `record` is shorter than its header and key expression.
pub fn tail_of<'f>(record: &'f [u8], view: &PushView<'_>) -> Option<&'f [u8]> {
    let head = wz_codecs::wireexpr::WireexprWire::measure(&view.keyexpr)
        .len()
        .saturating_add(1);
    record.get(head..)
}

/// The entries of a held Push's chain, none for a Push with no chain.
fn held_chain(push: &PushOwned) -> &[crate::wire::parts::ExtEntryOwned] {
    crate::held_list::HeldList::entries(&push.extensions).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::push_build::{build_push_aliased, build_push_del_literal, build_push_literal};
    use crate::push_routing_context::{set_push_hoplimit, set_push_source};
    use sce_forge_runtime::codec::SceCursor;

    /// The wire of `push`.
    fn wire_of(push: &PushOwned) -> alloc::vec::Vec<u8> {
        push.encode_to_vec()
    }

    /// The Push read where `wire` lies.
    fn read_view(wire: &[u8]) -> PushView<'_> {
        PushView::decode(&mut SceCursor::new(wire)).expect("the Push decodes where it lies")
    }

    /// The bytes of `wire` after the key expression `view` was read with.
    fn tail<'f>(wire: &'f [u8], view: &PushView<'_>) -> &'f [u8] {
        tail_of(wire, view).expect("the wire holds its head")
    }

    /// A Put read where its frame lies and the same Put held whole answer every fact a route reads
    /// alike, and the lent one made whole is the Put that was sent.
    #[test]
    fn a_put_read_where_it_lies_and_held_whole_read_the_same_routing_facts() {
        let mut put = build_push_literal("demo/route", b"v").expect("a literal put");
        set_push_source(&mut put, 9).expect("room for the source");
        set_push_hoplimit(&mut put, 3).expect("room for the hop limit");
        let stamp = TimestampHint::new(7, &[0x01, 0x02]).expect("a short zid");
        let stamped = crate::push_build::set_push_timestamp(&mut put, &stamp).expect("a put body");
        let wire = wire_of(&put);
        let view = read_view(&wire);
        let (lent, held) = (
            RoutedPush::Lent(&view, tail(&wire, &view)),
            RoutedPush::Held(&put),
        );

        assert_eq!(lent.key(), held.key());
        assert_eq!(lent.key().id, 0);
        assert_eq!(lent.key().suffix, Some("demo/route"));
        assert!(!lent.names_a_declaration());
        assert!(!held.names_a_declaration());
        assert_eq!(lent.source_and_hoplimit(), (9, Some(3)));
        assert_eq!(held.source_and_hoplimit(), (9, Some(3)));
        assert_eq!((lent.source(), held.source()), (9, 9));
        assert!(lent.is_put() && held.is_put());
        assert!(!lent.is_sliced());
        assert!(!held.is_sliced());
        assert_eq!(lent.timestamp(), held.timestamp());
        assert_eq!(lent.timestamp(), stamped.then_some(stamp));
        let relayed = crate::encoded_push::RelayPush::of(
            lent,
            "demo/route",
            None,
            crate::encoded_push::Rewrite::LITERAL,
        )
        .expect("a literal key");
        assert_eq!(
            relayed.encode().as_bytes(),
            &wire[..],
            "relayed as it came, it is the Put that was sent"
        );
        assert_eq!(lent.qos(), held.qos());
    }

    /// A Put and a Del read where their frame lies and held whole have one name: their timestamp and
    /// their source with their payload, each where they carry it. One that carries neither has none.
    /// Turned red by a name read off one form alone.
    #[cfg(all(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "pubsub-timestamp",
        feature = "pubsub-source-info"
    ))]
    #[test]
    fn a_push_read_where_it_lies_and_held_whole_has_one_name() {
        use crate::metadata::PushMetadata;
        let stamp = TimestampHint::new(7, &[0x01, 0x02]).expect("a short zid");
        let source = crate::sample::SourceInfo::new(&[0x0A], 3, 9);
        for (stamped, numbered) in [(true, true), (false, true), (false, false)] {
            let meta = PushMetadata {
                timestamp: stamped.then_some(&stamp),
                source_info: numbered.then_some(&source),
                ..PushMetadata::default()
            };
            let put = crate::push_build::build_push_literal_with_meta("demo/route", b"v", &meta);
            let del = crate::push_build::build_push_del_literal_with_meta("demo/route", &meta);
            for (push, body) in [(put, &b"v"[..]), (del, &[])] {
                let push = push.expect("a literal push");
                let wire = wire_of(&push);
                let view = read_view(&wire);
                for read in [
                    RoutedPush::Lent(&view, tail(&wire, &view)),
                    RoutedPush::Held(&push),
                ] {
                    let Some(MessageName { stamp, source }) = read.name() else {
                        assert!(!stamped && !numbered);
                        continue;
                    };
                    assert_eq!(stamp, stamped.then_some((7, &[0x01, 0x02][..])));
                    let source = source.map(|(source, payload)| {
                        assert_eq!(source.zid(), [0x0A]);
                        (source.eid(), source.sn(), payload)
                    });
                    assert_eq!(source, numbered.then_some((3, 9, body)));
                }
            }
        }
    }

    /// The tail of a Push is what follows its key expression on the wire, whatever the key's
    /// form: a literal's suffix and an alias's id are both left out, and the chain and the body
    /// are all of what is left.
    #[test]
    fn the_tail_of_a_push_is_its_wire_after_the_key_expression() {
        let mut literal = build_push_literal("demo/tail", b"v").expect("a literal put");
        set_push_hoplimit(&mut literal, 2).expect("room for the hop limit");
        let alias = build_push_aliased(300, Some("x"), b"v").expect("an aliased put");
        for push in [literal, alias] {
            let wire = wire_of(&push);
            let view = read_view(&wire);
            let head = 1 + wz_codecs::wireexpr::WireexprWire::measure(&push.keyexpr).len();
            assert_eq!(tail(&wire, &view), &wire[head..]);
            assert!(
                tail_of(&wire[..head - 1], &view).is_none(),
                "a wire cut inside its key"
            );
        }
    }

    /// A Put that names a declared alias with no suffix names a declaration; a delete is no Put,
    /// carries no timestamp, and with no chain names no source and no hop limit.
    #[test]
    fn an_alias_names_a_declaration_and_a_delete_is_no_put() {
        let alias = build_push_aliased(5, None, b"v").expect("an aliased put");
        let wire = wire_of(&alias);
        let view = read_view(&wire);
        for push in [
            RoutedPush::Lent(&view, tail(&wire, &view)),
            RoutedPush::Held(&alias),
        ] {
            assert_eq!(push.key().id, 5);
            assert!(push.key().senders);
            assert!(push.names_a_declaration());
        }

        let del = build_push_del_literal("demo/route").expect("a literal delete");
        let wire = wire_of(&del);
        let view = read_view(&wire);
        for push in [
            RoutedPush::Lent(&view, tail(&wire, &view)),
            RoutedPush::Held(&del),
        ] {
            assert!(!push.is_put());
            assert_eq!(push.timestamp(), None);
            assert_eq!(push.source_and_hoplimit(), (0, None));
            assert!(!push.is_sliced());
            assert_eq!(push.payload_len(), 0, "a delete carries no payload");
        }
    }

    /// A Put read where it lies and the same Put held whole count the same payload, the bytes it
    /// carries and not its encoding.
    #[test]
    fn a_put_counts_its_payload_bytes_in_either_form() {
        let put = build_push_literal("demo/route", &[0x5A; 300]).expect("a literal put");
        let wire = wire_of(&put);
        let view = read_view(&wire);
        let lent = RoutedPush::Lent(&view, tail(&wire, &view));
        assert_eq!(lent.payload_len(), 300);
        assert_eq!(RoutedPush::Held(&put).payload_len(), 300);
    }
}
