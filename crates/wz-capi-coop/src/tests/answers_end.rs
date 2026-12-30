// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer declared only as the answer to an Interest of the session's goes with that Interest:
//! zenoh's peer lets go of what it answered an Interest with as the Interest ends, and retracts it
//! no more (`zenoh/src/net/routing/dispatcher/local_resources.rs` @
//! `pub(crate) fn remove_simple_resource_interest(&mut self, simple_interest: InterestId) {`), so a
//! row kept past it would have its key match until the link ends. What the peer said unasked, and
//! what answers an Interest that is held still, stands until its own retraction. A router says
//! nothing unasked to a session that is a peer, whether it names the Interest it says it for or none:
//! what no Interest of the session's asks for is let go of there.
//!
//! The stand-in answers no Interest on its own (`Command::MuteInterests`): each test says what it
//! declares, under which id, and in answer to which Interest.

use wz_capi_port::{FilterId, FilterPlane, FilteredPut, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::WhatAmI;
use wz_session_core_test_support as fx;

use super::sim::{IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{CatchAll, Command, DoorPut};
use crate::EngineHold;

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_0a57;

/// The key the session asks about and the peer declares on.
const KEY: &str = "demo/ends/key";
/// A key that includes [`KEY`].
const WIDE: &str = "demo/ends/**";

/// Each plane the build has a filter count.
const PLANES: &[FilterPlane] = &[
    FilterPlane::Subscribers,
    #[cfg(any(feature = "query", feature = "queryable"))]
    FilterPlane::Queryables {
        complete_required: false,
    },
];

/// A session linked to a stand-in that says what the test has it say.
struct World {
    sim: Sim,
    router: StandIn,
    engine: EngineHold<IpEngine>,
}

impl World {
    /// A client of a router.
    fn new() -> Self {
        Self::between((WhatAmI::Client, WhatAmI::Router))
    }

    /// A session that is `own`, linked to a node that announces itself as `far`.
    fn between((own, far): (WhatAmI, WhatAmI)) -> Self {
        let sim = Sim::new(SEED);
        let router =
            sim.tcp_stand_in_announcing(STAND_IN_AT, super::ROUTER_ZID, far, CatchAll::None);
        let engine = sim.open_ip(sim.stream_config().with(|config| crate::CoopConfig {
            whatami: own,
            ..config
        }));
        router.send(Command::MuteInterests);
        sim.rest(&engine);
        Self {
            sim,
            router,
            engine,
        }
    }

    /// A filter of `plane` on `key` that asks the peers, for an aggregated answer where
    /// `aggregate`, and the id of its Interest.
    fn filter(&self, plane: FilterPlane, key: &'static str, aggregate: bool) -> (FilterId, u64) {
        let ask = InterestAsk {
            mapping_id: 0,
            suffix: Some(key),
            aggregate,
        };
        let filter = self
            .engine
            .declare_write_filter(
                plane,
                key,
                &WireKey::literal(),
                Some(ask),
                Locality::Remote,
                None,
            )
            .expect("a row is free")
            .id;
        self.sim.rest(&self.engine);
        let asked = self.router.seen(|seen| seen.interest_ids.last().copied());
        (filter, asked.expect("the filter's Interest arrived"))
    }

    /// End the filter, its Interest with it.
    fn end(&self, filter: FilterId) {
        self.engine.undeclare_write_filter(filter);
        self.sim.rest(&self.engine);
    }

    /// Whether `filter` has a match.
    fn matches(&self, filter: FilterId) -> bool {
        !self.engine.write_filter_active(filter)
    }

    /// Whether a filter of `plane` on [`KEY`] declared now has a match before its Interest is
    /// answered: what the session holds of the peer. It ends as it is read.
    fn holds(&self, plane: FilterPlane) -> bool {
        let (filter, _) = self.filter(plane, KEY, false);
        let matches = self.matches(filter);
        self.end(filter);
        matches
    }

    /// The peer declares entity `id` of `plane` on `key`, in answer to the Interest `answers`
    /// where it names one and unasked otherwise.
    fn says(&self, plane: FilterPlane, id: u64, key: &str, answers: Option<u64>) {
        let declare = match plane {
            FilterPlane::Subscribers => fx::declare(fx::decl_subscriber(id, 0, Some(key))),
            _ => fx::declare(fx::decl_queryable(id, 0, Some(key))),
        };
        self.tells(match answers {
            Some(interest) => fx::answering(declare, interest),
            None => declare,
        });
    }

    /// The peer retracts entity `id` of `plane`.
    fn retracts(&self, plane: FilterPlane, id: u64) {
        self.tells(match plane {
            FilterPlane::Subscribers => fx::declare(fx::undecl_subscriber(id)),
            _ => fx::declare(fx::undecl_queryable(id)),
        });
    }

    fn tells(&self, declare: wz_session_core::transport_profile::owned::DeclareOwned) {
        let declare = NetworkMessage::Declare(Box::new(fx::stamped(declare)));
        self.router.send(Command::Tell(declare));
        self.sim.rest(&self.engine);
    }
}

/// A peer that says one subscriber under two ids, unasked and in answer to the session's Interest,
/// retracts the first alone once that Interest ended and the subscriber goes, and nothing of it is
/// held: a later filter has no match. In both orders, on either plane. The CONTROL is the match
/// while the first id stands. Turned red by a row that outlives the Interest it answered
/// (`EngineState::let_go_answers`).
#[test]
fn what_a_peer_says_twice_goes_with_its_own_retraction() {
    for &plane in PLANES {
        for answer_first in [false, true] {
            let world = World::new();
            let (filter, interest) = world.filter(plane, KEY, true);
            let own = || world.says(plane, 1, KEY, None);
            if !answer_first {
                own();
            }
            world.says(plane, 5, KEY, Some(interest));
            if answer_first {
                own();
            }
            assert!(world.matches(filter), "{plane:?}");
            world.end(filter);
            assert!(world.holds(plane), "CONTROL {plane:?}: its own id stands");
            world.retracts(plane, 1);
            assert!(!world.holds(plane), "{plane:?}, {answer_first}");
        }
    }
}

/// What a peer said in answer alone goes as the Interest ends, whatever the peer retracts of it
/// later. The CONTROL is what it said unasked under the same id after the answer, which stands
/// until its retraction. Turned red by an answer kept past its Interest, or by a mark the peer's
/// own declaration leaves (`RowSaid::answers`).
#[test]
fn what_a_peer_said_in_answer_alone_goes_with_the_interest() {
    for &plane in PLANES {
        for unasked in [false, true] {
            let world = World::new();
            let (filter, interest) = world.filter(plane, KEY, false);
            world.says(plane, 5, KEY, Some(interest));
            if unasked {
                world.says(plane, 5, KEY, None);
            }
            world.end(filter);
            assert_eq!(world.holds(plane), unasked, "{plane:?}");
            world.retracts(plane, 5);
            assert!(!world.holds(plane), "{plane:?}, {unasked}");
        }
    }
}

/// An id the peer said unasked first stands though it answers an Interest with it too. Turned red
/// by an answer that marks a row the peer holds told unasked.
#[test]
fn an_id_said_unasked_stands_past_the_interest_it_answers() {
    for &plane in PLANES {
        let world = World::new();
        let (filter, interest) = world.filter(plane, KEY, false);
        world.says(plane, 5, KEY, None);
        world.says(plane, 5, KEY, Some(interest));
        world.end(filter);
        assert!(world.holds(plane), "{plane:?}");
        world.retracts(plane, 5);
        assert!(!world.holds(plane), "{plane:?}");
    }
}

/// An answer that another Interest of the session's asks for still stands with that one, and goes
/// with the last. Turned red by an end that takes every answer
/// (`SessionTables::asks_peers_for`).
#[test]
fn an_answer_another_interest_asks_for_stands_with_that_one() {
    for &plane in PLANES {
        let world = World::new();
        let (first, interest) = world.filter(plane, KEY, false);
        let (second, _) = world.filter(plane, WIDE, false);
        world.says(plane, 5, KEY, Some(interest));
        world.end(first);
        assert!(world.matches(second), "{plane:?}: it asks for it too");
        world.end(second);
        assert!(!world.holds(plane), "{plane:?}: none asks for it");
    }
}

/// An aggregated Interest asks for one declaration, on its own key: another's answer on a key it
/// meets goes with its own Interest and leaves the aggregated one its own answer alone. Turned red
/// by an aggregated filter read as asking for every key it meets.
#[test]
fn an_aggregated_interest_asks_for_its_own_key_alone() {
    for &plane in PLANES {
        let world = World::new();
        let (first, interest) = world.filter(plane, KEY, true);
        let (wide, widely) = world.filter(plane, WIDE, true);
        world.says(plane, 5, KEY, Some(interest));
        world.says(plane, 6, WIDE, Some(widely));
        world.end(first);
        assert!(world.matches(wide), "{plane:?}: by its own answer");
        world.retracts(plane, 6);
        assert!(!world.matches(wide), "{plane:?}");
    }
}

/// An answer that comes after its Interest ended is bound to nothing: no retraction of it is to
/// come. The CONTROL is the same declaration said unasked. Turned red by an answer bound whatever it
/// answers (`registry::answer_of`).
#[cfg(not(feature = "router"))]
#[test]
fn an_answer_to_an_interest_that_ended_is_no_declaration() {
    for &plane in PLANES {
        let world = World::new();
        let (filter, interest) = world.filter(plane, KEY, false);
        world.end(filter);
        world.says(plane, 5, KEY, Some(interest));
        assert!(!world.holds(plane), "{plane:?}");
        world.says(plane, 5, KEY, None);
        assert!(world.holds(plane), "CONTROL {plane:?}: said unasked");
    }
}

/// The roles of a session and of the node it meets where that node says what it declares unasked, or
/// retracts what it said past the end of the Interest it said it for.
const RETRACTS: [(WhatAmI, WhatAmI); 3] = [
    (WhatAmI::Peer, WhatAmI::Peer),
    (WhatAmI::Client, WhatAmI::Router),
    (WhatAmI::Client, WhatAmI::Peer),
];
/// Those where it does neither.
const LETS_GO: (WhatAmI, WhatAmI) = (WhatAmI::Peer, WhatAmI::Router);

/// What a router said for an Interest of a peer's goes with that Interest, whether it stood as the
/// Interest was asked, and names it, or came after, and names none: a later filter on the key has no
/// match, holds its puts back once the router ended its answer, and hears the entity again as it
/// comes again. On either plane. The CONTROL is the match while the Interest is held. Turned red by a
/// row that names no Interest kept until a retraction no router sends (`registry::hold_as_asked`).
#[test]
fn what_a_router_said_for_a_peers_interest_goes_with_it() {
    for &plane in PLANES {
        for names_it in [true, false] {
            let world = World::between(LETS_GO);
            let (filter, interest) = world.filter(plane, KEY, false);
            world.says(plane, 2, KEY, names_it.then_some(interest));
            assert!(world.matches(filter), "CONTROL {plane:?}, {names_it}");
            world.end(filter);

            let (again, interest) = world.filter(plane, KEY, false);
            world.tells(fx::declare_envelope_decl_final_with_interest(interest));
            assert!(!world.matches(again), "{plane:?}, {names_it}");
            if plane == FilterPlane::Subscribers {
                let put = world.engine.put_bare(again, b"x");
                assert_eq!(put, FilteredPut::Suppressed);
            }
            world.says(plane, 3, KEY, None);
            assert!(world.matches(again), "{plane:?}: it came again");
            world.retracts(plane, 3);
            assert!(!world.matches(again), "{plane:?}: and went");
        }
    }
}

/// What a router said while two Interests of a peer's asked for it stands with the one left, whichever
/// ends first, and goes with the last; its retraction after that moves nothing. Turned red by an end
/// that takes what another Interest asks for, or that leaves it for a retraction.
#[test]
fn what_a_router_said_for_two_interests_goes_with_the_last() {
    for &plane in PLANES {
        for wide_first in [false, true] {
            for names_it in [true, false] {
                let world = World::between(LETS_GO);
                let (narrow, interest) = world.filter(plane, KEY, false);
                let (wide, _) = world.filter(plane, WIDE, false);
                world.says(plane, 2, KEY, names_it.then_some(interest));
                let (first, last) = if wide_first {
                    (wide, narrow)
                } else {
                    (narrow, wide)
                };
                world.end(first);
                let of = (plane, wide_first, names_it);
                assert!(world.matches(last), "{of:?}: the other asks for it");
                world.end(last);
                assert!(!world.holds(plane), "{of:?}: none does");
                world.retracts(plane, 2);
                assert!(!world.holds(plane), "{of:?}");
            }
        }
    }
}

/// What a node said unasked stands past the end of every Interest where the node retracts it still:
/// a peer's to a peer, a router's to a client and a peer's to a client. Turned red by an Interest's
/// end that lets go of it whatever the two nodes are (`FaceRow::tells_as_asked`).
#[test]
fn what_a_node_retracts_past_the_interest_stands_until_then() {
    for roles in RETRACTS {
        for &plane in PLANES {
            let world = World::between(roles);
            let (filter, _) = world.filter(plane, KEY, false);
            world.says(plane, 2, KEY, None);
            assert!(world.matches(filter), "CONTROL {roles:?}, {plane:?}");
            world.end(filter);
            assert!(world.holds(plane), "{roles:?}, {plane:?}");
            world.retracts(plane, 2);
            assert!(!world.holds(plane), "{roles:?}, {plane:?}");
        }
    }
}

/// What a router said before it read the end of a peer's Interest, and the peer reads after it sent
/// that end, is held by none: the router let go of it as it read the end. The CONTROL is the same of
/// nodes that retract it. Turned red by such a row bound with no Interest left to end it.
#[cfg(not(feature = "router"))]
#[test]
fn what_a_router_said_as_the_interest_ended_is_not_held() {
    for roles in RETRACTS.into_iter().chain([LETS_GO]) {
        for &plane in PLANES {
            let world = World::between(roles);
            let (filter, _) = world.filter(plane, KEY, false);
            world.end(filter);
            world.says(plane, 2, KEY, None);
            let holds = world.holds(plane);
            assert_eq!(holds, roles != LETS_GO, "{roles:?}, {plane:?}");
        }
    }
}

/// zenoh reads a peer's Interest as asking no aggregated answer
/// (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `"Ignoring aggregate interest option from peer (unsupported)"`), so what a router says on a key
/// such an Interest meets stands with it, and goes with it. Turned red by an aggregated Interest of a
/// peer's read as asking for its own key alone, which drops what the router says it.
#[test]
fn a_peers_aggregated_interest_asks_a_router_for_each_key_it_meets() {
    for &plane in PLANES {
        for names_it in [true, false] {
            let world = World::between(LETS_GO);
            let (wide, interest) = world.filter(plane, WIDE, true);
            world.says(plane, 2, KEY, names_it.then_some(interest));
            assert!(world.matches(wide), "{plane:?}, {names_it}");
            world.end(wide);
            assert!(!world.holds(plane), "{plane:?}, {names_it}");
        }
    }
}

/// A matching listener declared on a key asks the peers by a filter of its own, and what answered
/// it goes with the listener. Turned red by an end that is read of a filter's own undeclaration
/// alone.
#[cfg(feature = "key-matching-listener")]
#[test]
fn an_answer_to_a_key_listener_goes_with_the_listener() {
    let world = World::new();
    let (sink, heard) = super::heard();
    let listener = world
        .engine
        .declare_matching_listener(FilterPlane::Subscribers, KEY, sink, false)
        .expect("a row is free");
    world.sim.rest(&world.engine);
    let interest = world.router.seen(|seen| seen.interest_ids.last().copied());
    let interest = interest.expect("the listener's Interest arrived");
    world.says(FilterPlane::Subscribers, 5, KEY, Some(interest));
    assert_eq!(*heard.lock().unwrap(), [true], "CONTROL: it matched");
    world.engine.undeclare_matching_listener(listener);
    world.sim.rest(&world.engine);
    assert!(!world.holds(FilterPlane::Subscribers));
}

/// A declaration watch is told that what answered an Interest alone is gone, by the call that ends
/// the Interest, and nothing of the peer's retraction after it. Turned red by an end that lets a row
/// go and tells no watch, which would hold it declared for good.
#[cfg(feature = "remote-declaration-watch")]
#[test]
fn a_watch_is_told_an_answer_goes_with_its_interest() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::DeclWatchSink;
    use wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};

    /// What the watch was told of a declaration.
    #[derive(Debug, PartialEq)]
    struct Told {
        declared: bool,
        id: u64,
        key: String,
        names_peer: bool,
    }

    let world = World::new();
    let told: Arc<Mutex<Vec<Told>>> = Arc::default();
    let into = Arc::clone(&told);
    let sink = DeclWatchSink::shared(move |event: DeclWatchEvent<'_>| {
        let (declared, id, key, names_peer) = match event {
            DeclWatchEvent::Declared {
                id, keyexpr, peer, ..
            } => (true, id, keyexpr.to_owned(), peer.is_some()),
            DeclWatchEvent::Undeclared {
                id, keyexpr, peer, ..
            } => (false, id, keyexpr.to_owned(), peer.is_some()),
            _ => return,
        };
        into.lock().unwrap().push(Told {
            declared,
            id,
            key,
            names_peer,
        });
    });
    world
        .engine
        .declare_decl_watch(DeclPlane::Subscribers, DeclWatchKey::default(), sink)
        .expect("a watch of a kind this build hears");
    let plane = FilterPlane::Subscribers;
    let (filter, interest) = world.filter(plane, KEY, false);
    world.says(plane, 5, KEY, Some(interest));
    let row = |declared| Told {
        declared,
        id: 5,
        key: KEY.to_owned(),
        names_peer: true,
    };
    assert_eq!(*told.lock().unwrap(), [row(true)], "CONTROL");
    world.engine.undeclare_write_filter(filter);
    assert_eq!(*told.lock().unwrap(), [row(true), row(false)]);
    world.retracts(plane, 5);
    assert_eq!(told.lock().unwrap().len(), 2, "told once");
}

/// A token that answers a snapshot after the snapshot ended is no declaration: zenoh answers an
/// Interest for what is alive now under the id `0`
/// (`zenoh/src/net/routing/hat/broker/interests.rs` @ `TokenId::default()`) and tells nothing of the
/// token after, so nothing would take it back. The CONTROL is one under an id, which its peer
/// retracts by it. Turned red by a late answer bound as a token that stands
/// (`registry::lend_token`).
#[cfg(feature = "liveliness-get")]
#[test]
fn a_token_that_answers_an_ended_snapshot_is_no_declaration() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{GetOf, GetOrder, ListenerAsk, LivelinessSink, ReplyCallback};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::reply_sink::ReplyRef;

    for (id, stands) in [(0, false), (9, true)] {
        let world = World::new();
        let ended = Arc::new(());
        let held = Arc::clone(&ended);
        let callback = ReplyCallback::shared(move |_: &ReplyRef<'_>| {
            let _ = &held;
        });
        let wire = WireKey::literal();
        let order = GetOrder::plain(KEY, &wire, GetOf::tokens(50));
        assert_eq!(world.engine.issue_get(&order, None, callback), Ok(1));
        world.sim.rest(&world.engine);
        let interest = world.router.seen(|seen| seen.interest_ids.last().copied());
        let interest = interest.expect("the snapshot's Interest arrived");
        world.sim.advance_ms(60);
        world.sim.rest(&world.engine);
        assert_eq!(Arc::strong_count(&ended), 1, "the snapshot ended");
        let token = fx::declare(fx::decl_token(id, 0, Some(KEY)));
        world.tells(fx::answering(token, interest));
        let told: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = Arc::clone(&told);
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            into.lock().unwrap().push(sample.keyexpr.to_owned());
        });
        let ask = ListenerAsk::liveliness_subscriber(true, sink);
        world
            .engine
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
            .expect("the session declares its liveliness subscriber");
        world.sim.rest(&world.engine);
        assert_eq!(told.lock().unwrap().len(), usize::from(stands), "id {id}");
    }
}

/// A token said in answer to a liveliness subscriber's Interest stands past it: the peer goes on
/// retracting it, by its id and no key (`zenoh/src/net/routing/hat/peer/token.rs` @
/// `ext_wire_expr: WireExprType::null(),`), so a later subscriber is told it went. Turned red by a
/// token let go of with the Interest it answered.
#[cfg(feature = "liveliness")]
#[test]
fn a_token_said_in_answer_stands_until_its_retraction() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{ListenerAsk, LivelinessSink};
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

    let world = World::new();
    let subscriber = |history| {
        let told: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
        let into = Arc::clone(&told);
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            let row = (sample.kind, sample.keyexpr.to_owned());
            into.lock().unwrap().push(row);
        });
        let ask = ListenerAsk::liveliness_subscriber(history, sink);
        let row = world
            .engine
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
            .expect("the session declares its liveliness subscriber")
            .id;
        world.sim.rest(&world.engine);
        (row, told)
    };
    let (first, heard) = subscriber(true);
    let interest = world.router.seen(|seen| seen.interest_ids.last().copied());
    let interest = interest.expect("the subscriber's Interest arrived");
    let token = fx::declare(fx::decl_token(9, 0, Some(KEY)));
    world.tells(fx::answering(token, interest));
    let put = (LivelinessSampleKind::Put, KEY.to_owned());
    assert_eq!(*heard.lock().unwrap(), [put], "CONTROL");
    world.engine.undeclare_entity(first);
    world.sim.rest(&world.engine);

    let (_second, heard) = subscriber(false);
    world.tells(fx::declare(fx::undecl_token(9)));
    let gone = (LivelinessSampleKind::Delete, KEY.to_owned());
    assert_eq!(*heard.lock().unwrap(), [gone]);
}
