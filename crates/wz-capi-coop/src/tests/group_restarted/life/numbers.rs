// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a node names its keys by, and a session that did not hear it say one of them, or heard a life of
//! its that is over say it.

use std::sync::{Arc, Mutex};

use wz_capi_port::SubscriberSink;
use wz_session_core::interest_build::interest_body;
use wz_session_core::locality::Locality;
use wz_session_core::push_build::build_push_aliased;
use wz_session_core::sink::SampleRef;

use super::*;

const NUMBER: u16 = 5;
const VALUE: &str = "demo/value/new";
const OF_BEFORE: &str = "demo/value/old";

/// The keys a subscriber of the session's was handed values on, in turn.
type Handed = Arc<Mutex<Vec<String>>>;

/// A node that says its keys by numbers of its own, and answers an ask for them.
struct Numbering {
    node: Living,
    says: Option<&'static str>,
}

fn declares(sn: u64, key: &str, asked: Option<u64>) -> Vec<u8> {
    let said = fx::declare(fx::decl_kexpr(NUMBER.into(), key));
    let said = match asked {
        Some(asked) => fx::answering(said, asked),
        None => said,
    };
    encode_frame_with_declare(sn, fx::stamped(said), true)
}

impl Numbering {
    /// It declares `key` by its number, unasked.
    fn numbers(&mut self, world: &Hears, key: &'static str, reaches: bool) {
        self.says = Some(key);
        self.node.changes += 1;
        self.node.says(world, reaches, |sn| declares(sn, key, None));
    }

    /// It sends a value by the number.
    fn sends(&mut self, world: &Hears) {
        self.node.says(world, true, |sn| {
            let push = build_push_aliased(NUMBER, None, b"v").expect("a put by a number");
            wz_session_core::frame_encode::encode_frame_with_push(sn, push, true)
        });
    }

    /// It goes on for `ms`, and answers what it is asked, the keys it numbers first.
    fn goes_on(&mut self, world: &mut Hears, ms: u64) {
        for ms in 1..=ms {
            world.passes_heard(1);
            if ms % BEACON_MS == 0 {
                self.node.beacons(world);
            }
            let for_keys = asks_for_keys(world);
            for ask in world.takes_asked() {
                if let Some(key) = self.says.filter(|_| for_keys.contains(&ask.id)) {
                    let asked = ask.id;
                    self.node
                        .says(world, true, |sn| declares(sn, key, Some(asked)));
                }
                self.node.answers(world, ask);
            }
        }
    }
}

/// The ids of the session's Interests since the last time they were read that are for the keys a node
/// numbers.
fn asks_for_keys(world: &Hears) -> Vec<u64> {
    let mut ids = Vec::new();
    let said = world.network.datagrams.lock().unwrap();
    for (_, datagram) in &said[world.read..] {
        walk_datagram(datagram, |message| {
            if let Some(NetworkMessage::Interest(asked)) = message {
                let body = interest_body(&asked.header_c_or_f);
                ids.extend(body.filter(|body| body.ke()).map(|_| asked.interest_id));
            }
        });
    }
    ids
}

/// A settled node that says its life where `named`, and a subscriber of the session's.
fn numbering(named: bool) -> (Hears, Numbering, Handed) {
    let (world, node) = settled_one(named);
    let handed = Handed::default();
    let into = Arc::clone(&handed);
    let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
        into.lock().unwrap().push(sample.keyexpr.to_owned());
    });
    let values = ListenerAsk::subscriber(Locality::Any, sink);
    let key = WireKey::literal();
    (world.session)
        .declare_entity_on_wire("demo/value/**", key, None, values)
        .expect("a session with ids left declares");
    (world, Numbering { node, says: None }, handed)
}

/// Where the word that numbers the node's key went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Went {
    /// It was lost, in the life the session holds.
    Lost,
    /// It was lost, in a life whose first JOIN was lost with it.
    LostWithTheJoin,
    /// It was heard ahead of any JOIN of its life, as a frame of the life before is.
    AheadOfTheJoin,
}

/// The key of a number a node says is known again within the time of an ask where the word that said it
/// may have been lost, or may have been of a life that is over: its values are handed out from there on.
/// The CONTROL is the value it sent by it ahead of the JOIN that says its life. Turned red by an ask of
/// what a node declares that is not for the keys it numbers (`GroupAsk::Entities`).
#[test]
fn a_key_a_node_numbers_is_asked_for_where_its_word_may_be_lost() {
    let mut wrong = Vec::new();
    for named in [true, false] {
        for went in [Went::Lost, Went::LostWithTheJoin, Went::AheadOfTheJoin] {
            let (mut world, mut of, handed) = numbering(named);
            let heard = of.node.next;
            if went != Went::Lost {
                of.node.starts_again(OLD_AT);
                // It sent as many as the life before did, each lost.
                of.node.next = heard;
            }
            let ahead = went == Went::AheadOfTheJoin;
            of.numbers(&world, VALUE, ahead);
            if ahead {
                of.sends(&world);
                let read = core::mem::take(&mut *handed.lock().unwrap());
                assert_eq!(read, [VALUE], "CONTROL: named {named}");
            }
            of.node.beacons(&world);
            of.goes_on(&mut world, LEASE_MS);
            of.sends(&world);
            let read = handed.lock().unwrap().clone();
            if read != [VALUE] {
                wrong.push((named, went, read));
            }
            SessionDrive::close(&*world.session);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// A value sent by a number the life before said is handed out under no key of that life's once the node
/// says that it is in another: what it said since its last JOIN may be of either. It is under the key
/// this one gives it once the node answered with that. Turned red by a life that is over whose numbers
/// are held on for being said late in it (`MemberRows::ended_of`).
#[test]
fn a_number_names_no_key_of_a_life_that_is_over() {
    let (mut world, mut of, handed) = numbering(true);
    of.numbers(&world, OF_BEFORE, true);
    of.sends(&world);
    let read = core::mem::take(&mut *handed.lock().unwrap());
    assert_eq!(read, [OF_BEFORE], "CONTROL: of the life that says it");
    let heard = of.node.next;
    of.node.starts_again(OLD_AT);
    of.node.next = heard;
    of.numbers(&world, VALUE, false);
    of.node.beacons(&world);
    of.sends(&world);
    assert_eq!(*handed.lock().unwrap(), [""; 0], "of neither");
    of.goes_on(&mut world, LEASE_MS);
    of.sends(&world);
    assert_eq!(*handed.lock().unwrap(), [VALUE]);
    SessionDrive::close(&*world.session);
}
