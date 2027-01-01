// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session asks its group ([`GroupAsk`]), and the one writer of it ([`multicast_tx_ask`]).
//!
//! Every node of a group hears an ask, those not met yet among them, so whether one does harm is a
//! property of its form and of no member. A node whose keys are named by a list it was given stops
//! sending for good on an ask of tokens that spells its key, names none, or names it by a number of
//! that list; it goes on beside one that names its key by a number the asker declared just ahead of
//! it. Asked for every subscriber and queryable on no key at all, it declares what it holds to the whole
//! group by numbers of its list, at each of which a zenoh-pico opens its transport anew
//! (`vendor/zenoh-pico/src/session/interest.c` @
//! `if (_z_get_keyexpr_from_wireexpr(zn, &key, decl_key, peer, true) != _Z_RES_OK) {`). So what stands is asked for in
//! that form alone ([`KeyedAsk`]), but for the keys its members number, which are asked for on no key.

use crate::wire_id::ExprId;
use core::num::NonZero;

/// The number a session declares the key of a [`KeyedAsk`] under: the largest that neither the list
/// of keys it shares (`reserves`) nor the table the build is made with holds. A key it declares for
/// itself takes none of it (`SessionTables::declare_keyexpr`). `None` where every number is held: the
/// group is asked for nothing that stands then, in no other form either.
pub fn ask_number(reserves: impl Fn(ExprId) -> bool) -> Option<NonZero<ExprId>> {
    let free = |id: &ExprId| {
        #[cfg(feature = "static-key-ids")]
        if crate::static_key_ids::BUILT.slot_of_id(*id).is_some() {
            return false;
        }
        !reserves(*id)
    };
    (1..=ExprId::MAX).rev().find(free).and_then(NonZero::new)
}

/// `key` cut to at most `room` bytes: its first chunks and `**` for the rest, which every key `key`
/// matches is matched by. `None` where a chunk cut off begins with `@`, as no wildcard stands for
/// such a one, where not even `**` fits, and where the heap has no room for it.
// Cold: a key longer than a datagram holds beside the ask.
#[cfg(feature = "alloc")]
#[cold]
pub fn widened(key: &str, room: usize) -> Option<alloc::string::String> {
    const REST: &str = "**";
    let mut head = key;
    loop {
        let (kept, last) = head.rsplit_once('/').unwrap_or(("", head));
        if last.starts_with('@') {
            return None;
        }
        // Two `**` in a row are one.
        let whole = kept.strip_suffix(REST).unwrap_or(kept);
        let whole = whole.strip_suffix('/').unwrap_or(whole);
        let slash = if whole.is_empty() { "" } else { "/" };
        let len = [whole, slash, REST]
            .iter()
            .fold(0_usize, |len, part| len.saturating_add(part.len()));
        if len <= room {
            let mut text = alloc::string::String::new();
            text.try_reserve_exact(len).ok()?;
            text.push_str(whole);
            text.push_str(slash);
            text.push_str(REST);
            return Some(text);
        }
        if kept.is_empty() {
            return None;
        }
        head = kept;
    }
}

#[cfg(all(feature = "alloc", feature = "codec-declare", wz_data_send))]
pub use written::{multicast_tx_ask, AsksBeside, GroupAsk, KeyedAsk};

#[cfg(all(feature = "alloc", feature = "codec-declare", wz_data_send))]
mod written {
    use crate::declare_form::GroupKey;
    use crate::interest_build::{InterestKinds, TOKENS_AGAIN};
    use crate::lent_control::{interest_exact, interest_final, InterestOf, LentDeclaration};
    use crate::transport_tx::OutboundMessage;
    use crate::tx_buf::Layout;
    use crate::wire_id::ExprId;
    use core::num::NonZero;
    use sce_forge_runtime::codec::CodecError;

    /// One ask of a group: all a session sends its group as an Interest.
    #[derive(Clone, Copy, Debug)]
    pub enum GroupAsk<'a> {
        /// For every key expression its members hold now, those no wildcard matches among them: one that
        /// names its keys by a list ends its answer with none.
        Keyexprs {
            /// The Interest's id.
            id: u64,
        },
        /// For the subscribers, or the queryables, its members hold now on a key.
        Filter {
            /// The Interest's id.
            id: u64,
            /// Whether for the queryables, and not the subscribers.
            queryables: bool,
            /// The key, as the group is named it.
            key: GroupKey<'a>,
        },
        /// The end of the ask of this id.
        End {
            /// The Interest's id.
            id: u64,
        },
        /// For what its members hold now on a key.
        Keyed(KeyedAsk<'a>),
    }

    /// An ask for what a group's members hold on a key: the key declared under a number, the
    /// Interest that names it by that number, and the number taken back, so a member's table grows by
    /// none however often it is asked. Written in one body, which its sender sends in one frame
    /// (`SessionLinkActions::frame_room`): a member that heard the Interest heard what it names.
    #[derive(Clone, Copy, Debug)]
    pub struct KeyedAsk<'a> {
        /// The Interest's id.
        pub id: u64,
        /// What it asks for.
        pub kinds: InterestKinds,
        /// The key, literal.
        pub key: &'a str,
        /// The number it is declared under ([`super::ask_number`]).
        pub number: NonZero<ExprId>,
        /// The asks beside it.
        pub beside: AsksBeside,
        /// The form the session writes its declarations in.
        pub form: crate::policy::DeclareQosExt,
        /// The namespace of the session, which the key is written under.
        #[cfg(feature = "routing-namespace")]
        pub namespace: Option<&'a str>,
    }

    /// The asks that go with one on a key in one message, by their ids: a member hears all of them or none.
    #[derive(Clone, Copy, Debug)]
    pub struct AsksBeside {
        /// For each key the members number, those no wildcard matches among them, ahead of it. A node that
        /// numbers its keys has said each by the end of either answer, as it answers in the order it is
        /// asked, and one that names them by a list may end one of the two alone.
        pub keys: Option<u64>,
        /// For the subscribers and queryables the members hold on the same key, ahead of it: one that
        /// ended its answer to what it was asked of its tokens ended that to this one too, where it ends
        /// any to such an ask.
        pub rest: Option<u64>,
        /// For the members to say their tokens again ([`TOKENS_AGAIN`]), behind it.
        pub again: Option<u64>,
    }

    impl AsksBeside {
        /// None at all.
        pub const NONE: Self = Self {
            keys: None,
            rest: None,
            again: None,
        };
    }

    /// The ask `id` for each member to say its own tokens again.
    fn tokens_again(id: u64) -> Result<crate::lent_control::LentInterest<'static>, CodecError> {
        let ask = TOKENS_AGAIN;
        interest_exact(id, ask.kinds, ask.current, ask.future, None)
    }

    impl KeyedAsk<'_> {
        /// Write it whole.
        fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
            let AsksBeside { keys, rest, again } = self.beside;
            if let Some(id) = keys {
                GroupAsk::Keyexprs { id }.write_wire(out)?;
            }
            let number = self.number.get();
            let on_key = |id, kinds| interest_exact(id, kinds, true, false, Some((number, None)));
            let entities = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
            let rest = rest.map(|id| on_key(id, entities)).transpose()?;
            let ask = on_key(self.id, self.kinds)?;
            let again = again.map(tokens_again).transpose()?;
            let named = LentDeclaration::Keyexpr {
                mapping_id: self.number,
                suffix: self.key,
            };
            let named = named.written_as(self.form);
            #[cfg(feature = "routing-namespace")]
            let named = named.under_namespace(self.namespace);
            named.write_wire(out)?;
            for ask in [rest.as_ref(), Some(&ask), again.as_ref()]
                .into_iter()
                .flatten()
            {
                InterestOf(ask).write_wire(out)?;
            }
            let over = LentDeclaration::UndeclareKeyexpr { mapping_id: number };
            over.written_as(self.form).write_wire(out)
        }
    }

    impl GroupAsk<'_> {
        /// Write it whole.
        // Out of line: a sender that hands it on through a closure of its own calls this body and
        // does not carry a copy of it.
        #[inline(never)]
        fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
            let (id, kinds, key) = match *self {
                Self::Keyed(ask) => return ask.write_wire(out),
                Self::End { id } => return InterestOf(&interest_final(id)).write_wire(out),
                Self::Keyexprs { id } => (id, InterestKinds::KEYEXPRS, None),
                Self::Filter {
                    id,
                    queryables,
                    key,
                } => {
                    let kinds = if queryables {
                        InterestKinds::QUERYABLES
                    } else {
                        InterestKinds::SUBSCRIBERS
                    };
                    (id, kinds, Some((key.mapping_id, key.suffix)))
                }
            };
            InterestOf(&interest_exact(id, kinds, true, false, key)?).write_wire(out)
        }

        /// How the messages it lays out ride their frame, all lost with it.
        #[cfg(feature = "link-loss-count")]
        const fn rides(&self) -> crate::send_place::Rides {
            use crate::send_place::Rides;
            let Self::Keyed(KeyedAsk { beside, .. }) = self else {
                return Rides::Alone;
            };
            let AsksBeside { keys, rest, again } = beside;
            match (keys, rest, again) {
                (None, None, None) => Rides::Three,
                (Some(_), Some(_), Some(_)) => Rides::Six,
                (Some(_), None, None) | (None, Some(_), None) | (None, None, Some(_)) => {
                    Rides::Four
                }
                _ => Rides::Five,
            }
        }
    }

    /// `f` handed `ask` as a message lent for the call: framed and counted as the owned `Interest` is.
    /// One its writer refuses (a key past the protocol's bound) is refused by the write `f` makes of it.
    pub fn multicast_tx_ask<R>(ask: &GroupAsk<'_>, f: impl FnOnce(&OutboundMessage<'_>) -> R) -> R {
        let write = |out: &mut Layout<'_>| ask.write_wire(out);
        let body = crate::tx_buf::WireWriter::new(&write);
        #[cfg_attr(
            not(any(feature = "link-loss-count", feature = "routing-namespace")),
            allow(unused_mut)
        )]
        let mut message = OutboundMessage::interest(
            // An interest written in place carries no `ext_qos` (`lent_control::interest_exact`).
            crate::sample::QosLevel::DEFAULT,
            true,
            crate::transport_tx::size_hint(|| crate::tx_buf::encoded_len(body)),
            body,
        );
        #[cfg(feature = "link-loss-count")]
        {
            message.outbound.conduit.rides = ask.rides();
        }
        #[cfg(feature = "routing-namespace")]
        {
            message.under_namespace = matches!(ask, GroupAsk::Keyed(_));
        }
        f(&message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number is the largest neither the shared list nor the build's table holds, and none where
    /// they hold every one. Turned red by a number a list names another key by
    /// (`ask_number`).
    #[test]
    fn the_number_of_an_ask_is_the_largest_no_list_holds() {
        let number = |reserves: &dyn Fn(ExprId) -> bool| ask_number(reserves).map(NonZero::get);
        assert_eq!(number(&|_| false), Some(ExprId::MAX));
        assert_eq!(number(&|id| id == ExprId::MAX), Some(ExprId::MAX - 1));
        assert_eq!(number(&|id| id > 7), Some(7));
        assert_eq!(number(&|id| id < ExprId::MAX), Some(ExprId::MAX), "apart");
        assert_eq!(number(&|_| true), None);
        #[cfg(feature = "static-key-ids")]
        {
            let (built, _) = crate::static_key_ids::BUILT.iter().next().expect("a key");
            let below = number(&|id| id > built).expect("one is free");
            assert!(below < built, "the build's own is none");
        }
    }

    /// A key past the room is asked for by its first chunks and `**`, the longest that fits, which
    /// matches what the key matches; and by nothing where a chunk that begins with `@` would be cut
    /// off, or `**` alone does not fit. Turned red by a cut inside a chunk, by one that stands for a
    /// verbatim chunk, or by two `**` in a row (`widened`).
    #[cfg(feature = "alloc")]
    #[test]
    fn a_key_past_the_room_is_widened_at_a_chunk() {
        for (key, room, wide) in [
            ("lab/cell/seven/token", 19, Some("lab/cell/seven/**")),
            ("lab/cell/seven/token", 17, Some("lab/cell/seven/**")),
            ("lab/cell/seven/token", 16, Some("lab/cell/**")),
            ("lab/cell/seven/token", 10, Some("lab/**")),
            ("lab/cell/seven/token", 5, Some("**")),
            ("lab/cell/seven/token", 1, None),
            ("lab/**/token", 11, Some("lab/**")),
            ("**/token", 7, Some("**")),
            ("lab/@seven/token", 15, Some("lab/@seven/**")),
            ("lab/@seven/token", 12, None),
            ("token", 4, Some("**")),
            ("@token", 5, None),
        ] {
            let text = widened(key, room);
            assert_eq!(text.as_deref(), wide, "{key} in {room}");
            // A build that reads no `**` has nothing match it.
            #[cfg(feature = "keyexpr-wildcard-double")]
            if let Some(text) = text {
                let like = key.replace("**", "x");
                assert!(
                    crate::keyexpr_match::keyexpr_intersects(&text, &like),
                    "{text} matches {like}"
                );
            }
        }
    }

    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        wz_data_send,
        feature = "session-multicast"
    ))]
    mod written {
        use super::super::written::AsksBeside;
        use super::super::*;
        use crate::declare_form::GroupKey;
        use crate::interest_build::InterestKinds;
        use crate::policy::DeclareQosExt;
        use alloc::vec::Vec;

        /// The bytes of `ask`, and how many messages its frame is to count.
        fn laid(ask: &GroupAsk<'_>) -> (Vec<u8>, u32) {
            multicast_tx_ask(ask, |message| {
                let mut bytes = Vec::new();
                crate::tx_buf::over_vec(&mut bytes, |out| message.body.call(out)).expect("written");
                #[cfg(not(feature = "tx-lend-only"))]
                assert_eq!(message.outbound.size, bytes.len(), "what it asks room for");
                #[cfg(feature = "routing-namespace")]
                assert_eq!(
                    message.under_namespace,
                    matches!(ask, GroupAsk::Keyed(_)),
                    "{ask:?}"
                );
                #[cfg(feature = "link-loss-count")]
                let rides = message.outbound.conduit.rides.messages();
                #[cfg(not(feature = "link-loss-count"))]
                let rides = 0;
                (bytes, rides)
            })
        }

        fn tokens(key: &str, again: Option<u64>) -> KeyedAsk<'_> {
            KeyedAsk {
                id: 5,
                kinds: InterestKinds::TOKENS,
                key,
                number: ask_number(|_| false).expect("a number"),
                beside: AsksBeside {
                    again,
                    ..AsksBeside::NONE
                },
                form: DeclareQosExt::Implied,
                #[cfg(feature = "routing-namespace")]
                namespace: None,
            }
        }

        /// The ask for the tokens on `**`, byte for byte as a zenoh-pico answers it and a node that
        /// names keys by a list goes on beside it. Turned red by a key spelled in the Interest, a
        /// number not declared ahead of it or not taken back behind it, or another order
        /// (`KeyedAsk::write_wire`).
        #[test]
        fn tokens_are_asked_for_by_a_number_declared_and_taken_back() {
            let (bytes, rides) = laid(&GroupAsk::Keyed(tokens("**", Some(6))));
            let wire = [
                &[0x1e, 0x20, 0xff, 0xff, 0x03, 0x00, 0x02, 0x2a, 0x2a][..],
                &[0x39, 0x05, 0x58, 0xff, 0xff, 0x03],
                &[0x59, 0x06, 0x08],
                &[0x1e, 0x01, 0xff, 0xff, 0x03],
            ];
            assert_eq!(bytes, wire.concat());
            assert_eq!(
                rides,
                if cfg!(feature = "link-loss-count") {
                    4
                } else {
                    0
                }
            );
            let (bytes, rides) = laid(&GroupAsk::Keyed(tokens("**", None)));
            assert_eq!(bytes, [wire[0], wire[1], wire[3]].concat());
            assert_eq!(
                rides,
                if cfg!(feature = "link-loss-count") {
                    3
                } else {
                    0
                }
            );
        }

        /// Every subscriber and queryable is asked for on `**` by the number it is declared under: a node
        /// that names its keys by a list declares nothing to the group at it, where at the same ask on no key
        /// it does, by numbers no zenoh-pico of the group knows. Turned red by a kind more or less, or by the
        /// key left out (`KeyedAsk::kinds`, `KeyedAsk::write_wire`).
        #[test]
        fn what_stands_is_asked_for_by_a_number_whatever_its_kinds() {
            let named = [0x1e, 0x20, 0xff, 0xff, 0x03, 0x00, 0x02, 0x2a, 0x2a];
            let over = [0x1e, 0x01, 0xff, 0xff, 0x03];
            let entities = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
            for (kinds, head) in [
                (entities, 0x56),
                (InterestKinds::SUBSCRIBERS, 0x52),
                (InterestKinds::QUERYABLES, 0x54),
            ] {
                let ask = KeyedAsk {
                    kinds,
                    ..tokens("**", None)
                };
                let (bytes, rides) = laid(&GroupAsk::Keyed(ask));
                let asks = [0x39, 0x05, head, 0xff, 0xff, 0x03];
                assert_eq!(bytes, [&named[..], &asks, &over].concat());
                assert_eq!(rides, u32::from(cfg!(feature = "link-loss-count")) * 3);
            }
        }

        /// An ask for the keys the members number is laid ahead of the one on the key, in the frame that
        /// one rides and with that one's form as it is without it: a zenoh-pico says every key it numbers in
        /// answer to the first, and a node that names keys by a list may end one of the two alone. Turned red
        /// by either left out, by the two the other way round, or by what the first asks for beside the keys,
        /// which a node that holds a list declares to the whole group (`KeyedAsk::write_wire`).
        #[test]
        fn the_keys_members_number_are_asked_for_ahead_in_the_same_frame() {
            let keys = [0x39, 0x04, 0x01];
            for again in [None, Some(6)] {
                let without = tokens("**", again);
                let with = KeyedAsk {
                    beside: AsksBeside {
                        keys: Some(4),
                        ..without.beside
                    },
                    ..without
                };
                let (rest, alone) = laid(&GroupAsk::Keyed(without));
                let (bytes, rides) = laid(&GroupAsk::Keyed(with));
                assert_eq!(bytes, [&keys[..], &rest].concat(), "{again:?}");
                assert_eq!(rides, alone + u32::from(cfg!(feature = "link-loss-count")));
            }
        }

        /// What the members declare beside their tokens is asked for in the message that asks for those, ahead
        /// of them and by the number the key is declared under once: a member hears both asks or neither, and
        /// one that ended its answer to the second was asked the first. Turned red by the two the other way
        /// round, by a key declared for each, by the rest asked for with the tokens as one, or by a frame that
        /// counts fewer messages than it holds (`KeyedAsk::write_wire`, `GroupAsk::rides`).
        #[test]
        fn the_rest_is_asked_for_ahead_of_the_tokens_in_one_message() {
            let rest = [0x39, 0x07, 0x56, 0xff, 0xff, 0x03];
            for (keys, again) in [(None, None), (None, Some(6)), (Some(4), Some(6))] {
                let without = tokens("**", again);
                let without = KeyedAsk {
                    beside: AsksBeside {
                        keys,
                        ..without.beside
                    },
                    ..without
                };
                let with = KeyedAsk {
                    beside: AsksBeside {
                        rest: Some(7),
                        ..without.beside
                    },
                    ..without
                };
                let (mut bytes, alone) = laid(&GroupAsk::Keyed(without));
                // Behind the ask for the keys, where there is one, and the key declared.
                let at = 9 + 3 * usize::from(keys.is_some());
                bytes.splice(at..at, rest);
                let (whole, rides) = laid(&GroupAsk::Keyed(with));
                assert_eq!(whole, bytes, "{keys:?}, {again:?}");
                assert_eq!(rides, alone + u32::from(cfg!(feature = "link-loss-count")));
            }
        }

        /// Under a namespace the key is declared whole under it, and the rest names it by its number
        /// as ever. Turned red by an ask for another application's tokens (`KeyedAsk::namespace`).
        #[cfg(feature = "routing-namespace")]
        #[test]
        fn tokens_are_asked_for_under_the_namespace() {
            let whole = laid(&GroupAsk::Keyed(tokens("lab/one/**", None)));
            let ask = KeyedAsk {
                namespace: Some("lab"),
                ..tokens("one/**", None)
            };
            assert_eq!(laid(&GroupAsk::Keyed(ask)), whole);
        }

        /// No other ask names tokens that stand, nor a subscriber or a queryable on no key, and each is one
        /// message of the kinds it says. Turned red by a kind more or less (`GroupAsk::write_wire`).
        #[test]
        fn every_other_ask_is_one_interest_that_names_no_token_that_stands() {
            let key = GroupKey::literal("lab/one");
            let spelled = |kind: u8| {
                let mut wire = Vec::from([0x39, 0x07, 0x70 | kind, 0x00, 0x07]);
                wire.extend_from_slice(b"lab/one");
                wire
            };
            for (ask, wire) in [
                (GroupAsk::Keyexprs { id: 7 }, Vec::from([0x39, 0x07, 0x01])),
                (GroupAsk::End { id: 7 }, Vec::from([0x19, 0x07])),
                (
                    GroupAsk::Filter {
                        id: 7,
                        queryables: false,
                        key,
                    },
                    spelled(0x02),
                ),
                (
                    GroupAsk::Filter {
                        id: 7,
                        queryables: true,
                        key,
                    },
                    spelled(0x04),
                ),
            ] {
                let (bytes, rides) = laid(&ask);
                assert_eq!(bytes, wire, "{ask:?}");
                assert_eq!(
                    rides,
                    u32::from(cfg!(feature = "link-loss-count")),
                    "{ask:?}"
                );
            }
        }

        /// The widest heads of an ask for tokens take no more than what `frame_room` leaves them, so an
        /// ask whose key fits it is never cut into fragments. Turned red by a bound that counts them
        /// short (`BESIDE_HEADS`).
        #[cfg(feature = "session-unicast")]
        #[test]
        fn the_heads_of_an_ask_for_tokens_fit_beside_its_key() {
            // A frame's header, a 64-bit number and its QoS.
            const FRAME: usize = 1 + 9 + 2;
            let key = "k".repeat(20_000);
            let ask = KeyedAsk {
                id: u64::MAX,
                beside: AsksBeside {
                    keys: Some(u64::MAX),
                    rest: Some(u64::MAX),
                    again: Some(u64::MAX),
                },
                form: DeclareQosExt::Stamped,
                ..tokens(&key, None)
            };
            let (bytes, _) = laid(&GroupAsk::Keyed(ask));
            let heads = bytes.len() - key.len() + FRAME;
            assert!(heads <= crate::session_actions::BESIDE_HEADS, "{heads}");
        }
    }
}
