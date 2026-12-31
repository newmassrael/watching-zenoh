// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A group with a zenoh-pico member in it, which reads what the others declare as zenoh-pico's
//! receive does ([`Stock`]): it keeps what every member declared in one table of the session's, by
//! the id alone, and ends its transport of the whole group at an error of one message
//! (`vendor/zenoh-pico/src/transport/multicast/read.c` @
//! `_Z_WARN("Multicast read task failed");`). It says nothing here: it reads every datagram the
//! members of this crate sent, in the order they sent them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use wz_capi_port::SessionDrive;
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::wireexpr_resolve::id_and_suffix;

use super::ended::{declare, Kind};
use super::{each_seed, member_config, members_know_each_other, Network, Turns, GROUP};
use crate::tests::group_wire::{beacon, hand_in, walk_datagram};

/// Of what kind an entity is, as zenoh-pico keeps it beside its id (`_z_declare_type_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Of {
    Subscriber,
    Queryable,
    Token,
}

/// What a message says of an entity.
enum Said {
    Declared(Of, u64, String),
    Ended(Of, u64),
    /// Nothing the tables keep.
    Other,
}

fn said(message: &NetworkMessage) -> Said {
    let NetworkMessage::Declare(declare) = message else {
        return Said::Other;
    };
    macro_rules! declared {
        ($of:expr, $d:expr) => {{
            let (id, suffix) = id_and_suffix(&$d.keyexpr.body);
            assert_eq!(id, 0, "a member declares no keyexpr to the group");
            Said::Declared($of, $d.id, suffix.unwrap_or_default().to_owned())
        }};
    }
    match &declare.body {
        DeclareVariantIn::CodecZenohDeclSubscriber(d) => declared!(Of::Subscriber, d),
        DeclareVariantIn::CodecZenohDeclQueryable(d) => declared!(Of::Queryable, d),
        DeclareVariantIn::CodecZenohDeclToken(d) => declared!(Of::Token, d),
        DeclareVariantIn::CodecZenohUndeclSubscriber(d) => Said::Ended(Of::Subscriber, d.id),
        DeclareVariantIn::CodecZenohUndeclQueryable(d) => Said::Ended(Of::Queryable, d.id),
        DeclareVariantIn::CodecZenohUndeclToken(d) => Said::Ended(Of::Token, d.id),
        _ => Said::Other,
    }
}

/// The zenoh-pico member.
#[derive(Default)]
struct Stock {
    /// The members whose JOIN it heard on its transport: it drops the frame of any other
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_Z_INFO("Dropping _Z_FRAME from unknown peer");`).
    members: BTreeSet<u8>,
    /// Every member's tokens by their id, of the session and not of its transport: emptied where it
    /// ends one (`vendor/zenoh-pico/src/session/liveliness.c` @
    /// `z_result_t _z_liveliness_subscription_undeclare_all(_z_session_t *zn) {`).
    tokens: BTreeMap<u64, String>,
    /// Every member's entities by their id and kind, which outlive its transport
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `static _z_declare_data_t *_unsafe_z_get_declare(`).
    declares: BTreeMap<(Of, u64), String>,
    /// How many times it ended its transport and opened another.
    reopened: usize,
}

impl Stock {
    /// What a member that stood in the group all along made of what the members sent.
    fn that_heard(network: &Network) -> Self {
        let mut stock = Self::default();
        for (from, datagram) in network.datagrams.lock().unwrap().iter() {
            stock.reads(*from, datagram);
        }
        stock
    }

    /// One datagram, whose rest is dropped at the message that ends the transport.
    fn reads(&mut self, from: u8, datagram: &[u8]) {
        let mut failed = false;
        walk_datagram(datagram, |message| match message {
            _ if failed => {}
            None => {
                self.members.insert(from);
            }
            Some(message) if self.members.contains(&from) => {
                failed = self.takes(said(&message)).is_err();
            }
            Some(_) => {}
        });
        if failed {
            self.reopened += 1;
            self.members.clear();
            self.tokens.clear();
        }
    }

    /// One message; `Err` is the error that ends the transport.
    fn takes(&mut self, said: Said) -> Result<(), ()> {
        match said {
            Said::Declared(of, id, key) => {
                if of == Of::Token {
                    // `_z_keyexpr_equals(pkeyexpr, &ke) ? _Z_RES_OK : _Z_ERR_KEYEXPR_NOT_MATCH`.
                    let held = self.tokens.entry(id).or_insert_with(|| key.clone());
                    if *held != key {
                        return Err(());
                    }
                }
                // One held already stays as it is, its key not compared.
                self.declares.entry((of, id)).or_insert(key);
            }
            Said::Ended(of, id) => {
                if of == Of::Token {
                    self.tokens.remove(&id).ok_or(())?;
                }
                self.declares.remove(&(of, id)).ok_or(())?;
            }
            Said::Other => {}
        }
        Ok(())
    }

    /// The keys of the entities it holds.
    fn keys(&self) -> Vec<&str> {
        let mut keys: Vec<_> = self.declares.values().map(String::as_str).collect();
        keys.sort_unstable();
        keys
    }
}

/// The members that join after the declarations, each of which asks the group what it declared.
const JOINING: [u8; 3] = [3, 4, 5];

/// Two members each declare an entity of `kind` on a key of its own, each numbered as `numbered`
/// says where it is stated and as their sessions number them otherwise, and three members join one after
/// another, ask and leave: the zenoh-pico member of the group with the two standing, and once each
/// ended its entity.
fn group_of(seed: u64, kind: Kind, numbered: Option<[u32; 2]>) -> [Stock; 2] {
    let turns = Turns::new(seed);
    let network = Arc::new(Network::default());
    let open = |member| {
        let session = turns.open(&network, member, member_config(member, GROUP));
        session.expect("the member joins")
    };
    let holders = [open(1), open(2)];
    members_know_each_other(&turns, &holders[0], &holders[1]);
    let declared = |at: usize, key| {
        let member = &holders[at];
        if let Some(ids) = numbered {
            member.entity_ids_from(Some(ids[at]));
        }
        (member, declare(member, key, kind))
    };
    let entities = [declared(0, "demo/stock/1"), declared(1, "demo/stock/2")];
    turns.for_ms(200);
    for member in JOINING {
        let joining = open(member);
        turns.for_ms(200);
        SessionDrive::close(&*joining);
        turns.for_ms(200);
    }
    let standing = Stock::that_heard(&network);
    for (member, entity) in entities {
        member.undeclare_entity(entity);
        turns.for_ms(200);
    }
    let ended = Stock::that_heard(&network);
    for member in &holders {
        SessionDrive::close(&**member);
    }
    [standing, ended]
}

const KINDS: &[Kind] = &[
    Kind::Token,
    Kind::Subscriber,
    #[cfg(feature = "queryable")]
    Kind::Queryable(true),
];

/// A zenoh-pico member keeps its one transport of the group, and holds what each of two members
/// declared, whatever members join and ask, and holds nothing of them once they ended it. Turned red
/// by two members that number what they declare alike: zenoh-pico ends its transport at the second
/// token of an id, of another key, and drops the second subscriber or queryable of one unsaid. Run
/// under each seed of `SEEDS`.
#[test]
fn a_pico_member_holds_what_each_member_declares_on_one_transport() {
    for &kind in KINDS {
        each_seed(|seed| {
            let [standing, ended] = group_of(seed, kind, None);
            assert_eq!(standing.reopened, 0, "{kind:?}: its transport stands");
            assert_eq!(
                standing.keys(),
                ["demo/stock/1", "demo/stock/2"],
                "{kind:?}"
            );
            assert_eq!(ended.reopened, 0, "{kind:?}: and at their ends");
            assert_eq!(ended.keys(), [""; 0], "{kind:?}: ended");
        });
    }
}

/// The CONTROL of the member modelled: of two members made to number alike, it ends its transport at
/// the second's token, once as no member that joins asks for tokens, and at no subscriber or queryable,
/// of which it holds the first's alone; of two made to number apart it holds both, on one
/// transport. Turned red by a model that keeps what it is told by member, or that takes a second
/// key of an id. Run under each seed of `SEEDS`.
#[test]
fn a_pico_member_reads_two_members_that_number_alike_as_one() {
    for &kind in KINDS {
        each_seed(|seed| {
            let [standing, ended] = group_of(seed, kind, Some([7, 1 << 20]));
            assert_eq!(ended.reopened, 0, "{kind:?}: numbered apart");
            assert_eq!(
                standing.keys(),
                ["demo/stock/1", "demo/stock/2"],
                "{kind:?}"
            );
            assert_eq!(ended.keys(), [""; 0], "{kind:?}");
            let [standing, _] = group_of(seed, kind, Some([7, 7]));
            let reopened = usize::from(matches!(kind, Kind::Token));
            assert_eq!(standing.reopened, reopened, "{kind:?}");
            assert_eq!(standing.keys(), ["demo/stock/1"], "{kind:?}");
        });
    }
}

/// A node that ends without a word and opens again under its zid keeps its zenoh-pico neighbour's
/// transport of the group, whatever it declares then: that member holds the tokens of the node's
/// session before by their ids, and lets go of none at its lease
/// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @
/// `_z_interest_peer_disconnected(s, &peer->common);`). It holds the new one beside the old, and
/// ends the new one alone. Turned red by a session that counts from the place its zid alone gives,
/// which is the one before's (`wz_session_core::wire_id::RequestNames::entities_from`). Run under
/// each seed of `SEEDS`.
#[test]
fn a_node_that_opens_again_ends_no_transport_of_a_pico_member() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let before = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the member joins");
        declare(&before, "demo/stock/before", Kind::Token);
        turns.for_ms(200);
        // Its end is heard by none.
        let heard = network.datagrams.lock().unwrap().len();
        SessionDrive::close(&*before);
        turns.for_ms(200);
        network.datagrams.lock().unwrap().truncate(heard);
        let again = turns
            .open_again(&network, 1, member_config(1, GROUP))
            .expect("the member joins again");
        let token = declare(&again, "demo/stock/again", Kind::Token);
        turns.for_ms(200);
        let standing = Stock::that_heard(&network);
        assert_eq!(standing.reopened, 0, "its transport stands");
        assert_eq!(standing.keys(), ["demo/stock/again", "demo/stock/before"]);
        again.undeclare_entity(token);
        turns.for_ms(200);
        let ended = Stock::that_heard(&network);
        assert_eq!(ended.reopened, 0, "and at the end of the new one");
        assert_eq!(ended.keys(), ["demo/stock/before"]);
        SessionDrive::close(&*again);
    });
}

/// Two zenoh-pico members that each hold a token, of one id as each counts its ids from 1, and
/// answer what the others ask as zenoh-pico does (`vendor/zenoh-pico/src/session/interest.c` @
/// `static z_result_t _z_interest_send_decl_token(`).
const HOLDERS: [(u8, &str); 2] = [(11, "demo/stock/1"), (12, "demo/stock/2")];

/// How many times a third zenoh-pico member, which joined after the tokens were declared, opens its
/// transport anew while a member of this crate comes and goes `comings` times, declaring a
/// subscriber each time, and with `watches` a liveliness subscriber with history on that key.
fn third_reopens(seed: u64, comings: usize, watches: Option<&str>) -> usize {
    use wz_session_core::frame_encode::encode_frame_with_declare;
    use wz_session_core::interest_build::interest_body;
    use wz_session_core::keyexpr_match::keyexpr_intersects;
    use wz_session_core_test_support as fx;

    let turns = Turns::new(seed);
    let network = Arc::new(Network::default());
    let mut third = Stock::default();
    let mut read = 0;
    for _ in 0..comings {
        let coming = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the member joins");
        for (holder, _) in HOLDERS {
            hand_in(&network, 1, holder, &beacon(holder));
        }
        declare(&coming, "demo/stock/data", Kind::Subscriber);
        let _watch = watches.map(|key| super::alive::subscribe(&coming, key, true));
        // The number of a holder's next frame: each says as much as the other of its number.
        let mut frame = 0;
        for _ in 0..200 {
            turns.turn();
            let mut asked = Vec::new();
            let datagrams = network.datagrams.lock().unwrap().split_off(read);
            // The keys the datagram declared by number, as an ask of tokens names its own.
            let mut named = Vec::new();
            for (_, datagram) in &datagrams {
                walk_datagram(datagram, |message| {
                    let interest = match message {
                        Some(NetworkMessage::Interest(interest)) => interest,
                        Some(NetworkMessage::Declare(declare)) => {
                            if let DeclareVariantIn::CodecZenohDeclKexpr(key) = &declare.body {
                                let (_, suffix) = id_and_suffix(&key.keyexpr.body);
                                named.push((key.id, suffix.unwrap_or_default().to_owned()));
                            }
                            return;
                        }
                        _ => return,
                    };
                    let Some(body) = interest_body(&interest.header_c_or_f) else {
                        return;
                    };
                    if !interest.c() {
                        return;
                    }
                    let key = body.keyexpr.as_option().map(|key| {
                        let (id, suffix) = id_and_suffix(&key.body);
                        let by_number = named.iter().rfind(|(number, _)| *number == u64::from(id));
                        match (suffix, by_number) {
                            (Some(suffix), _) => suffix.to_owned(),
                            (None, Some((_, text))) => text.clone(),
                            (None, None) => String::new(),
                        }
                    });
                    asked.push((interest.interest_id, body.to(), key));
                });
            }
            network.datagrams.lock().unwrap().extend(datagrams);
            read = network.datagrams.lock().unwrap().len();
            for (id, tokens, key) in asked {
                let end = fx::declare_envelope_decl_final_with_interest(id);
                for (holder, held) in HOLDERS {
                    let meets = key.as_ref().is_none_or(|key| keyexpr_intersects(key, held));
                    let mut number = frame;
                    if tokens && meets {
                        let token = fx::declare_envelope_decl_token_with_interest(
                            fx::decl_token(1, 0, Some(held)),
                            id,
                        );
                        let token = encode_frame_with_declare(number, fx::stamped(token), true);
                        hand_in(&network, 1, holder, &token);
                        number += 1;
                        if third
                            .takes(Said::Declared(Of::Token, 1, held.to_owned()))
                            .is_err()
                        {
                            third.reopened += 1;
                            third.tokens.clear();
                        }
                    }
                    let end = encode_frame_with_declare(number, fx::stamped(end.clone()), true);
                    hand_in(&network, 1, holder, &end);
                }
                frame += 2;
            }
        }
        SessionDrive::close(&*coming);
        turns.for_ms(200);
    }
    third.reopened
}

/// A member of this crate that joins a group and leaves it, once or five times, has no zenoh-pico
/// member of it open its transport anew over the tokens two others hold under one id: it asks the
/// group for no token no program of it asked for. One whose program declares a liveliness subscriber
/// asks once, on that key, and only a key both tokens meet has the third member read the two: the
/// CONTROL of the scene. Turned red by an ask for the tokens as a session joins
/// (`Groups::ask_returned`), or by one asked again while its subscriber stands. Run under each seed
/// of `SEEDS`.
#[test]
fn a_member_that_comes_and_goes_asks_for_no_token_unasked() {
    each_seed(|seed| {
        for comings in [1, 5] {
            assert_eq!(third_reopens(seed, comings, None), 0, "{comings} comings");
        }
        assert_eq!(third_reopens(seed, 1, Some("demo/stock/1")), 0);
        assert_eq!(third_reopens(seed, 1, Some("demo/stock/*")), 1, "CONTROL");
    });
}
