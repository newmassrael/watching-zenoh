// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Push a router routes, as the receive read it: lent where its frame lies, or held whole.
//!
//! A router reads a few facts of a Push before it knows where the Push goes: the key it names,
//! the node it came from and the hops it has left, its timestamp, and whether its payload names
//! shared memory. They are read here off either form, so a route is computed on what the receive
//! lent, and the Push is made whole only for a destination that is sent the owned message
//! ([`RoutedPush::held`]). Each fact is read by the rule the owned readers apply, so both forms
//! of one Push answer alike.

use alloc::borrow::Cow;

use sce_forge_runtime::codec::CodecError;
use wz_codecs::msg_put::MsgPutExtensionsHas0x12;
use wz_codecs::push::{PushView, PushViewVariant};

use crate::ext_nodeid::{read_two_z64_of, read_z64_of, NodeId, NODEID_EXT_HEADER};
use crate::push_routing_context::HOPLIMIT_EXT_HEADER;
use crate::sample::{TimestampHint, TimestampZid};
use crate::wire::parts::WireexprOwnedVariant;
use crate::wire::{PushOwned, PushOwnedVariant};
use crate::wireexpr_resolve::{id_and_suffix, parts_name_a_declaration, ViewedParts};

/// A Push a router routes. `'a` is the borrow of the Push for the route; `'f` is the frame a lent
/// one lies in, in which the codec's lent messages are invariant.
#[derive(Clone, Copy, Debug)]
pub enum RoutedPush<'a, 'f: 'a> {
    /// A Push the receive lent, read where its frame lies.
    Lent(&'a PushView<'f>),
    /// A Push held whole: one a group brought, or one a test made.
    Held(&'a PushOwned),
}

impl<'a, 'f: 'a> RoutedPush<'a, 'f> {
    /// The parts of the key the Push names: its id (0 for a literal), its suffix, and whether the
    /// id is the sender's (`M=1`).
    pub fn key(&self) -> ViewedParts<'a> {
        match *self {
            Self::Lent(push) => ViewedParts::of(&push.keyexpr.body),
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
            Self::Lent(push) => read_z64_of(
                crate::ext_view::walked(push.extensions.as_ref()),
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
            Self::Lent(push) => read_two_z64_of(
                crate::ext_view::walked(push.extensions.as_ref()),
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
            Self::Lent(push) => matches!(push.body, PushViewVariant::CodecZenohMsgPut(_)),
            Self::Held(push) => crate::push_build::push_is_put(push),
        }
    }

    /// The timestamp a Put carries, `None` for any other body
    /// ([`crate::push_build::read_push_timestamp`]).
    pub fn timestamp(&self) -> Option<TimestampHint> {
        match *self {
            Self::Lent(push) => match &push.body {
                PushViewVariant::CodecZenohMsgPut(put) => {
                    put.timestamp.as_ref().map(|ts| TimestampHint {
                        time: ts.time,
                        zid: TimestampZid::new(ts.zid.into_inner()).unwrap_or_default(),
                    })
                }
                _ => None,
            },
            Self::Held(push) => crate::push_build::read_push_timestamp(push),
        }
    }

    /// Whether the payload is laid out in slices, which is whether it may name shared memory: a
    /// Put whose chain carries the marker ([`crate::put_payload::is_sliced`]).
    pub fn is_sliced(&self) -> bool {
        match *self {
            Self::Lent(push) => match &push.body {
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

    /// The Push as the owned message: the one held, or the owned form of the one lent
    /// ([`crate::wire::push_of_view`]), made here, by the one destination that asks for it.
    pub fn held(&self) -> Result<Cow<'a, PushOwned>, CodecError> {
        match *self {
            Self::Lent(push) => crate::wire::push_of_view(push).map(Cow::Owned),
            Self::Held(push) => Ok(Cow::Borrowed(push)),
        }
    }
}

/// The entries of a held Push's chain, none for a Push with no chain.
fn held_chain(push: &PushOwned) -> &[crate::wire::parts::ExtEntryOwned] {
    push.extensions
        .as_deref()
        .map(alloc::vec::Vec::as_slice)
        .unwrap_or_default()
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
        let (lent, held) = (RoutedPush::Lent(&view), RoutedPush::Held(&put));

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
        let made = lent.held().expect("the lent Put is made whole");
        assert!(matches!(made, Cow::Owned(_)));
        assert_eq!(
            made.encode_to_vec(),
            wire,
            "made whole, it is the Put that was sent"
        );
        assert!(matches!(held.held(), Ok(Cow::Borrowed(_))));
    }

    /// A Put that names a declared alias with no suffix names a declaration; a delete is no Put,
    /// carries no timestamp, and with no chain names no source and no hop limit.
    #[test]
    fn an_alias_names_a_declaration_and_a_delete_is_no_put() {
        let alias = build_push_aliased(5, None, b"v").expect("an aliased put");
        let wire = wire_of(&alias);
        let view = read_view(&wire);
        for push in [RoutedPush::Lent(&view), RoutedPush::Held(&alias)] {
            assert_eq!(push.key().id, 5);
            assert!(push.key().senders);
            assert!(push.names_a_declaration());
        }

        let del = build_push_del_literal("demo/route").expect("a literal delete");
        let wire = wire_of(&del);
        let view = read_view(&wire);
        for push in [RoutedPush::Lent(&view), RoutedPush::Held(&del)] {
            assert!(!push.is_put());
            assert_eq!(push.timestamp(), None);
            assert_eq!(push.source_and_hoplimit(), (0, None));
            assert!(!push.is_sliced());
        }
    }
}
