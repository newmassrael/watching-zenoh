// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session asks its group ([`GroupAsk`]), and the one writer of it ([`multicast_tx_ask`]).
//!
//! Every node of a group hears an ask, those not met yet among them, so whether one does harm is a
//! property of its form and of no member. A node whose keys are named by a list it was given stops
//! sending for good on an ask of tokens that spells its key, names none, or names it by a number of
//! that list; it goes on beside one that names its key by a number the asker declared just ahead of
//! it. So the tokens that stand are asked for in that form alone ([`TokenAsk`]), and the one other
//! form of [`GroupAsk`] that names tokens asks for none that stand ([`GroupAsk::TokensAgain`]).

use crate::wire_id::ExprId;
use core::num::NonZero;

/// The number a session declares the key of a [`TokenAsk`] under: the largest that neither the list
/// of keys it shares (`reserves`) nor the table the build is made with holds. A key it declares for
/// itself takes none of it (`SessionTables::declare_keyexpr`). `None` where every number is held: the
/// group is asked for no token then, in no other form either.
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
pub use written::{multicast_tx_ask, GroupAsk, TokenAsk};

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
        /// For every subscriber and queryable its members hold now, and their key expressions where
        /// the members declare them (`keyexprs`).
        Entities {
            /// The Interest's id.
            id: u64,
            /// Whether for the key expressions too, which a member answers ahead of what it names by
            /// them.
            keyexprs: bool,
        },
        /// For every key expression its members hold now.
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
        /// For the tokens its members hold now on a key.
        Tokens(TokenAsk<'a>),
        /// For each member to say its own tokens again ([`TOKENS_AGAIN`]), beside no ask for those that
        /// stand: a node of zenoh-pico answers it nothing.
        TokensAgain {
            /// The Interest's id.
            id: u64,
        },
    }

    /// An ask for the tokens a group's members hold on a key: the key declared under a number, the
    /// Interest that names it by that number, and the number taken back, so a member's table grows by
    /// none however often it is asked. Written in one body, which its sender sends in one frame
    /// (`SessionLinkActions::frame_room`): a member that heard the Interest heard what it names.
    #[derive(Clone, Copy, Debug)]
    pub struct TokenAsk<'a> {
        /// The Interest's id.
        pub id: u64,
        /// The key, literal.
        pub key: &'a str,
        /// The number it is declared under ([`super::ask_number`]).
        pub number: NonZero<ExprId>,
        /// The id of the ask for the members to say their tokens again
        /// ([`TOKENS_AGAIN`]) beside it, where one is made.
        pub again: Option<u64>,
        /// The id of the ask ahead of it for each key its members number, and the subscribers and
        /// queryables with them, where they are asked for those (`crate::peer_list`): it then asks for
        /// the keys on its own key too. A node that numbers its keys has said each of them, those no
        /// wildcard matches among them, by the end of either answer, and one that names them by a list
        /// ends one of the two alone.
        pub keys: Option<u64>,
        /// The form the session writes its declarations in.
        pub form: crate::policy::DeclareQosExt,
        /// The namespace of the session, which the key is written under.
        #[cfg(feature = "routing-namespace")]
        pub namespace: Option<&'a str>,
    }

    /// The ask `id` for each member to say its own tokens again.
    fn tokens_again(id: u64) -> Result<crate::lent_control::LentInterest<'static>, CodecError> {
        let ask = TOKENS_AGAIN;
        interest_exact(id, ask.kinds, ask.current, ask.future, None)
    }

    impl TokenAsk<'_> {
        /// Write it whole.
        fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
            let number = self.number.get();
            let mut kinds = InterestKinds::TOKENS;
            if let Some(id) = self.keys {
                kinds = kinds | InterestKinds::KEYEXPRS;
                let every = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
                let every = every | InterestKinds::KEYEXPRS;
                InterestOf(&interest_exact(id, every, true, false, None)?).write_wire(out)?;
            }
            let ask = interest_exact(self.id, kinds, true, false, Some((number, None)))?;
            let again = self.again.map(tokens_again).transpose()?;
            let named = LentDeclaration::Keyexpr {
                mapping_id: self.number,
                suffix: self.key,
            };
            let named = named.written_as(self.form);
            #[cfg(feature = "routing-namespace")]
            let named = named.under_namespace(self.namespace);
            named.write_wire(out)?;
            InterestOf(&ask).write_wire(out)?;
            if let Some(again) = &again {
                InterestOf(again).write_wire(out)?;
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
                Self::Tokens(ask) => return ask.write_wire(out),
                Self::End { id } => return InterestOf(&interest_final(id)).write_wire(out),
                Self::TokensAgain { id } => return InterestOf(&tokens_again(id)?).write_wire(out),
                Self::Entities { id, keyexprs } => {
                    let entities = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
                    let kinds = if keyexprs {
                        entities | InterestKinds::KEYEXPRS
                    } else {
                        entities
                    };
                    (id, kinds, None)
                }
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
            match self {
                Self::Tokens(ask) => match (ask.again, ask.keys) {
                    (None, None) => Rides::Three,
                    (Some(_), Some(_)) => Rides::Five,
                    _ => Rides::Four,
                },
                _ => Rides::Alone,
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
            message.under_namespace = matches!(ask, GroupAsk::Tokens(_));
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
        use super::super::*;
        use crate::declare_form::GroupKey;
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
                    matches!(ask, GroupAsk::Tokens(_)),
                    "{ask:?}"
                );
                #[cfg(feature = "link-loss-count")]
                let rides = message.outbound.conduit.rides.messages();
                #[cfg(not(feature = "link-loss-count"))]
                let rides = 0;
                (bytes, rides)
            })
        }

        fn tokens(key: &str, again: Option<u64>) -> TokenAsk<'_> {
            TokenAsk {
                id: 5,
                key,
                number: ask_number(|_| false).expect("a number"),
                again,
                keys: None,
                form: DeclareQosExt::Implied,
                #[cfg(feature = "routing-namespace")]
                namespace: None,
            }
        }

        /// The ask for the tokens on `**`, byte for byte as a zenoh-pico answers it and a node that
        /// names keys by a list goes on beside it. Turned red by a key spelled in the Interest, a
        /// number not declared ahead of it or not taken back behind it, or another order
        /// (`TokenAsk::write_wire`).
        #[test]
        fn tokens_are_asked_for_by_a_number_declared_and_taken_back() {
            let (bytes, rides) = laid(&GroupAsk::Tokens(tokens("**", Some(6))));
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
            let (bytes, rides) = laid(&GroupAsk::Tokens(tokens("**", None)));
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

        /// An ask for the keys the members number is laid ahead of the one on the key, which then asks for
        /// them too, in the frame that one rides: a zenoh-pico says every key it numbers in answer to the
        /// first, and a node that names keys by a list ends one of the two alone. Turned red by either
        /// left out, or by the two the other way round (`TokenAsk::write_wire`).
        #[test]
        fn the_keys_members_number_are_asked_for_ahead_of_the_tokens() {
            let keys = [0x39, 0x05, 0x07];
            let named = [0x1e, 0x20, 0xff, 0xff, 0x03, 0x00, 0x02, 0x2a, 0x2a];
            let stand = [0x39, 0x06, 0x59, 0xff, 0xff, 0x03];
            let again = [0x59, 0x07, 0x08];
            let over = [0x1e, 0x01, 0xff, 0xff, 0x03];
            let ask = |again| TokenAsk {
                id: 6,
                keys: Some(5),
                ..tokens("**", again)
            };
            let counted = |messages| u32::from(cfg!(feature = "link-loss-count")) * messages;
            let (bytes, rides) = laid(&GroupAsk::Tokens(ask(None)));
            assert_eq!(bytes, [&keys[..], &named, &stand, &over].concat());
            assert_eq!(rides, counted(4));
            let (bytes, rides) = laid(&GroupAsk::Tokens(ask(Some(7))));
            assert_eq!(bytes, [&keys[..], &named, &stand, &again, &over].concat());
            assert_eq!(rides, counted(5));
        }

        /// Under a namespace the key is declared whole under it, and the rest names it by its number
        /// as ever. Turned red by an ask for another application's tokens (`TokenAsk::namespace`).
        #[cfg(feature = "routing-namespace")]
        #[test]
        fn tokens_are_asked_for_under_the_namespace() {
            let whole = laid(&GroupAsk::Tokens(tokens("lab/one/**", None)));
            let ask = TokenAsk {
                namespace: Some("lab"),
                ..tokens("one/**", None)
            };
            assert_eq!(laid(&GroupAsk::Tokens(ask)), whole);
        }

        /// No other ask names tokens that stand, and each is one message of the kinds it says, on every
        /// key or on the one it names. Turned red by a kind more or less (`GroupAsk::write_wire`).
        #[test]
        fn every_other_ask_is_one_interest_that_names_no_token_that_stands() {
            let key = GroupKey::literal("lab/one");
            let spelled = |kind: u8| {
                let mut wire = Vec::from([0x39, 0x07, 0x70 | kind, 0x00, 0x07]);
                wire.extend_from_slice(b"lab/one");
                wire
            };
            for (ask, wire) in [
                (
                    GroupAsk::Entities {
                        id: 7,
                        keyexprs: false,
                    },
                    Vec::from([0x39, 0x07, 0x06]),
                ),
                (
                    GroupAsk::Entities {
                        id: 7,
                        keyexprs: true,
                    },
                    Vec::from([0x39, 0x07, 0x07]),
                ),
                (GroupAsk::Keyexprs { id: 7 }, Vec::from([0x39, 0x07, 0x01])),
                (GroupAsk::End { id: 7 }, Vec::from([0x19, 0x07])),
                (
                    GroupAsk::TokensAgain { id: 7 },
                    Vec::from([0x59, 0x07, 0x08]),
                ),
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
            let ask = TokenAsk {
                id: u64::MAX,
                again: Some(u64::MAX),
                keys: Some(u64::MAX),
                form: DeclareQosExt::Stamped,
                ..tokens(&key, None)
            };
            let (bytes, _) = laid(&GroupAsk::Tokens(ask));
            let heads = bytes.len() - key.len() + FRAME;
            assert!(heads <= crate::session_actions::BESIDE_HEADS, "{heads}");
        }
    }
}
