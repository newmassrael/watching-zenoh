// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer sent behind a query that waits, for the room its link lacks for the answers before it,
//! waits behind it: the program is handed a link's messages in the order the peer sent them, whatever
//! each of them is. The link is read on meanwhile, so what the peer owes reaches the session however
//! much waits; only once the room for what waits is full does a message that asks for no answer go
//! before a query it came behind, the oldest first, and none before another such.

use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::super::sim::{each_seed, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::super::{config_zid, params, CatchAll, Command, Stated, ROUTER_ZID};
use super::{declare, reply_own};
use crate::EngineHold;

/// The key of every query.
const ASKED: &str = "demo/line/asked";
/// The key of every put that names no other.
const PUT: &str = "demo/line/put";
/// More queries than any batch of the build holds.
const MOST: u32 = 8192;

/// What the program was handed: a query by its request id, a put by the number it carries and the last
/// part of its key.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Heard {
    Asked(u32),
    Put(u32, String),
}

/// A session whose link has no room and which keeps a query of it, answered the queries before it.
struct Waits {
    sim: Sim,
    router: StandIn,
    engine: EngineHold<IpEngine>,
    heard: Arc<Mutex<Vec<Heard>>>,
    /// The query that waits.
    kept: u32,
    /// The links the session is on.
    links: usize,
    /// How much the program was handed before the queries that fill the link.
    before: usize,
}

/// The payload of the put of `number`, `len` bytes long.
fn payload(number: u32, len: usize) -> Vec<u8> {
    let mut payload = number.to_le_bytes().to_vec();
    payload.resize(len.max(payload.len()), 0x5a);
    payload
}

/// The put of `number` the program hears on the last part `key` of its key.
fn put(number: u32, key: &str) -> Heard {
    Heard::Put(number, key.into())
}

/// What has the router put `number` in `len` bytes.
fn put_of(number: u32, len: usize) -> Command {
    let push = wz_session_core::push_build::build_push_literal(PUT, &payload(number, len))
        .expect("a put on a short key");
    Command::Tell(NetworkMessage::Push(Box::new(push)))
}

impl Waits {
    /// The scene once `before` ran, while the link has room still.
    fn after(seed: u64, before: impl FnOnce(&Sim, &StandIn, &EngineHold<IpEngine>)) -> Self {
        Self::of(
            seed,
            |_, config| config.dial(vec![format!("tcp/{STAND_IN_AT}")]),
            before,
        )
    }

    /// [`Self::after`] of the session `opens` states.
    fn of(
        seed: u64,
        opens: impl FnOnce(&Sim, Stated) -> Stated,
        before: impl FnOnce(&Sim, &StandIn, &EngineHold<IpEngine>),
    ) -> Self {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let config = sim.config().asking(|asks| crate::OpenAsks {
            zid: config_zid(0xf7),
            ..asks
        });
        let engine = sim.open_ip(opens(&sim, config));
        let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let into = heard.clone();
        declare(&engine, ASKED, move |engine, query, row| {
            into.lock().unwrap().push(Heard::Asked(row.rid));
            let _ = reply_own(engine, query, row, b"one");
        });
        let into = heard.clone();
        let _ = engine
            .declare_entity_on_wire(
                "demo/line/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Remote,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let number = sample.payload.first_chunk().copied();
                        let key = sample.keyexpr.rsplit('/').next().unwrap_or_default();
                        into.lock()
                            .unwrap()
                            .push(put(number.map_or(0, u32::from_le_bytes), key));
                    }),
                ),
            )
            .expect("a session with ids left declares");
        sim.steps_until(&engine, 0, "the router to see both declarations", || {
            router.seen(|s| s.declares) >= 2
        });
        before(&sim, &router, &engine);
        sim.rest(&engine);
        let before = core::mem::take(&mut *heard.lock().unwrap()).len();
        sim.withhold_room(STAND_IN_AT);
        let mut waits = Self {
            before,
            links: engine.faces_up(),
            sim,
            router,
            engine,
            heard,
            kept: 0,
        };
        while waits.heard().len() == waits.kept as usize {
            assert!(waits.kept < MOST, "a link of no room has a query wait");
            waits.kept += 1;
            waits.says(Command::Query(waits.kept, ASKED));
        }
        assert_eq!(
            waits.heard().len() + 1,
            waits.kept as usize,
            "CONTROL: the last asked waits"
        );
        waits.heard.lock().unwrap().clear();
        waits
    }

    /// The scene of a link just come up.
    fn new(seed: u64) -> Self {
        Self::after(seed, |_, _, _| {})
    }

    /// Have the router say `what`, and the session read it.
    fn says(&self, what: Command) {
        self.router.send(what);
        self.sim.turn();
        // A message left for want of room lies in the link and not in the stream.
        self.sim
            .steps_until(&self.engine, 0, "what the router said to be read", || {
                self.read_all() && !self.engine.leaves_a_record()
            });
    }

    /// Have the router say `what` where the session reads it not, or keeps it.
    #[cfg(all(feature = "grow-with-peers", not(wz_one_lock)))]
    fn says_in_vain(&self, what: Command) {
        self.router.send(what);
        self.sim.turn();
        let mut left = 20;
        self.sim
            .steps_until(&self.engine, 0, "steps with a link stopped", || {
                left -= 1;
                left == 0
            });
    }

    /// Whether the session read all the router said.
    fn read_all(&self) -> bool {
        self.sim.waiting_for_the_session() == 0
    }

    /// Have the router put `number` in `len` bytes.
    fn puts(&self, number: u32, len: usize) {
        self.says(put_of(number, len));
    }

    /// What the program was handed since the query that waits came.
    fn heard(&self) -> Vec<Heard> {
        self.heard.lock().unwrap().clone()
    }

    /// Give the link room, and run the session until it rests: what the program was handed in all.
    fn frees(&self) -> Vec<Heard> {
        self.sim.give_room(STAND_IN_AT);
        self.sim.rest(&self.engine);
        assert_eq!(self.engine.faces_up(), self.links, "each link stays up");
        assert_eq!(self.engine.queries_refused(), 0, "no query is refused");
        self.heard()
    }
}

/// Puts and a query a peer sends behind a query that waits are handed behind it, each in its place,
/// whether they came one to a frame or several, and none is handed while it waits, though all are read.
/// Turned red by a put handed as it is read (`EventSink::stands_behind`), or by one handed out of its
/// place among the queries (`DirectSink::hand_kept`).
#[test]
fn puts_behind_a_query_that_waits_are_heard_after_it_in_their_order() {
    each_seed(|seed| {
        let waits = Waits::new(seed);
        let kept = waits.kept;
        waits.puts(1, 8);
        waits.puts(2, 8);
        waits.says(Command::PushBetweenQueries(kept + 1, ASKED, PUT));
        waits.puts(3, 8);
        assert!(waits.read_all(), "CONTROL: seed {seed:#x}: all was read");
        assert_eq!(waits.heard(), [], "seed {seed:#x}: the query waits");
        let between = u32::from_le_bytes(*b"betw");
        assert_eq!(
            waits.frees(),
            [
                Heard::Asked(kept),
                put(1, "put"),
                put(2, "put"),
                Heard::Asked(kept + 1),
                put(between, "put"),
                Heard::Asked(kept + 2),
                put(3, "put"),
            ],
            "seed {seed:#x}"
        );
    });
}

/// The puts of a key the read knows by their bytes, of one put before the query, are heard behind the
/// query as any are. The CONTROL is that those before it were heard at once. Turned red by a read that
/// hands a put it knows before it asks what the put stands behind (`LentWalk::take_front`).
#[test]
fn a_put_known_by_the_ones_before_the_query_is_heard_behind_it() {
    each_seed(|seed| {
        let waits = Waits::after(seed, |sim, router, engine| {
            for _ in 0..3 {
                router.send(put_of(0, 8));
                sim.turn();
                sim.rest(engine);
            }
        });
        assert_eq!(waits.before, 3, "CONTROL: seed {seed:#x}");
        waits.puts(1, 8);
        waits.puts(2, 8);
        assert_eq!(waits.heard(), [], "seed {seed:#x}: the query waits");
        assert_eq!(
            waits.frees(),
            [Heard::Asked(waits.kept), put(1, "put"), put(2, "put")],
            "seed {seed:#x}"
        );
    });
}

/// A put longer than a frame that a peer sends behind a query that waits is handed whole behind it, and
/// the put after it behind both. Turned red by a message rejoined from its fragments handed as its last
/// is read (`drive::leaves_answer`).
#[test]
fn a_put_in_fragments_behind_a_query_that_waits_is_heard_whole_after_it() {
    each_seed(|seed| {
        let waits = Waits::new(seed);
        // The batch the router advertises: the ends agree on no more, so the put with its head and
        // key is past a frame, and it stays a message the session rejoins and the store keeps.
        let past_a_frame = usize::from(params(WhatAmI::Router, ROUTER_ZID).batch_size);
        waits.puts(1, past_a_frame);
        waits.puts(2, 8);
        assert!(waits.read_all(), "CONTROL: seed {seed:#x}: both were read");
        assert_eq!(waits.heard(), [], "seed {seed:#x}: the query waits");
        assert_eq!(
            waits.frees(),
            [Heard::Asked(waits.kept), put(1, "put"), put(2, "put")],
            "seed {seed:#x}"
        );
    });
}

/// The key a put behind a query that waits names by a number is the one the number stood for as it was
/// sent: a number told behind the query is known to the put behind it, and one given to another key
/// after the put is of no matter to it. Each put is heard once, and each query. Turned red by a number
/// told that waits while what names it does not (`EventSink::keep_in_line`), or by one bound again
/// before the puts that name the key it stood for.
#[cfg(all(feature = "listen", feature = "query"))]
#[test]
fn a_put_behind_a_query_that_waits_is_heard_on_the_key_its_number_stood_for() {
    each_seed(|seed| {
        let waits = Waits::new(seed);
        waits.says(Command::DeclareKeyexpr(7, "demo/line/a"));
        waits.says(Command::PushById(7, None, &[1, 0, 0, 0]));
        assert_eq!(waits.heard(), [], "seed {seed:#x}: the query waits");
        waits.says(Command::RebindKeyexpr(7, "demo/line/b"));
        waits.says(Command::PushById(7, None, &[2, 0, 0, 0]));
        assert!(waits.read_all(), "CONTROL: seed {seed:#x}: all was read");
        let heard = waits.frees();
        let puts: Vec<_> = heard
            .iter()
            .filter(|heard| matches!(heard, Heard::Put(..)))
            .cloned()
            .collect();
        assert_eq!(puts, [put(1, "a"), put(2, "b")], "seed {seed:#x}");
        assert_eq!(heard.len(), 3, "seed {seed:#x}: and the query: {heard:?}");
    });
}

/// However many puts a peer sends behind a query that waits, each is read, so what the peer owes the
/// session is not held up in the stream; the query is handed no earlier for it, and once the store is
/// full the oldest puts are handed before it. No put is handed before another: they are heard once each,
/// in the order sent, and the newest behind the query, and the session counts those that went before it.
/// The CONTROLs are that some were heard before the query and that they take more than the store. Turned
/// red by a read that stops for the puts it keeps (`parked::KeptRecords::takes_another`), or by the
/// newest handed past those kept.
#[test]
fn puts_past_the_room_for_what_waits_go_before_the_query_oldest_first() {
    /// The payload of each.
    const LEN: usize = 200;
    each_seed(|seed| {
        let waits = Waits::new(seed);
        let sent = u32::try_from(3 * crate::engine::KEPT_RECORD_BYTES / LEN).expect("a count");
        for number in 1..=sent {
            waits.puts(number, LEN);
        }
        let before = waits.heard();
        assert!(
            !before.is_empty(),
            "CONTROL: seed {seed:#x}: past the store"
        );
        assert!(
            before.iter().all(|heard| matches!(heard, Heard::Put(..))),
            "seed {seed:#x}: the query is handed with no room for its answer"
        );
        assert_eq!(
            waits.engine.records_passed() as usize,
            before.len(),
            "seed {seed:#x}: each counted"
        );
        let mut heard = waits.frees();
        let at = heard
            .iter()
            .position(|heard| *heard == Heard::Asked(waits.kept))
            .expect("the query is handed");
        assert_eq!(at, before.len(), "seed {seed:#x}: behind those alone");
        assert!(
            at + 1 < heard.len(),
            "seed {seed:#x}: some waited behind it"
        );
        heard.remove(at);
        let each_once: Vec<_> = (1..=sent).map(|number| put(number, "put")).collect();
        assert_eq!(heard, each_once, "seed {seed:#x}");
    });
}

/// A query a peer sends that finds no room to wait in has the puts read before it go first, and stays in
/// the stream once none is left; a put behind it stays with it. Each query is answered once the link has
/// room, and nothing goes before what the peer sent before it but those puts. Turned red by a read that
/// stops at the query with the puts kept (`Session::line_next` that asks nothing of a record left).
#[cfg(all(feature = "grow-with-peers", not(wz_one_lock)))]
#[test]
fn a_query_with_no_room_to_wait_has_the_puts_before_it_go_first() {
    each_seed(|seed| {
        let waits = Waits::new(seed);
        let kept = waits.kept;
        waits.puts(1, 8);
        waits.puts(2, 8);
        assert_eq!(waits.heard(), [], "CONTROL: seed {seed:#x}");
        waits.router.send(Command::QueryLong(
            kept + 1,
            ASKED,
            crate::engine::KEPT_RECORD_BYTES + 1,
        ));
        waits.sim.turn();
        waits
            .sim
            .steps_until(&waits.engine, 0, "the puts to give way", || {
                waits.heard().len() == 2
            });
        waits.says_in_vain(put_of(3, 8));
        assert!(
            waits.engine.reads_stopped_for_room(),
            "seed {seed:#x}: the query stays where its link holds it"
        );
        let gone = [put(1, "put"), put(2, "put")];
        assert_eq!(waits.heard(), gone, "seed {seed:#x}: the puts alone");
        assert_eq!(waits.engine.records_passed(), 2, "seed {seed:#x}");
        let behind = [Heard::Asked(kept), Heard::Asked(kept + 1), put(3, "put")];
        assert_eq!(
            waits.frees(),
            [&gone[..], &behind].concat(),
            "seed {seed:#x}"
        );
    });
}

/// The puts that wait behind the query of one peer hold no room a query of another peer has none for: they
/// go first, and what the first peer sends after that waits as before. Once the links have room each
/// peer's queries are answered in their order, its puts kept behind them. The CONTROL is that they waited
/// until the other peer's query came. Turned red by a query that only asks for the room its own link's
/// records have (`Session::want_room`), whose link two sessions could then stop for good.
#[cfg(all(feature = "listen", feature = "grow-with-peers", not(wz_one_lock)))]
#[test]
fn a_query_with_no_room_has_the_puts_of_another_peer_go_first() {
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    /// Past every query id of the first peer.
    const FROM: u32 = 2 * MOST;
    each_seed(|seed| {
        let mut beside = None;
        let waits = Waits::of(
            seed,
            |sim, config| {
                beside = Some(sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None));
                config
                    .with(|config| crate::CoopConfig {
                        whatami: wz_session_core::WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        dial_set: crate::DialSet::Every,
                        ..asks
                    })
                    .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}")))
            },
            |sim, _, engine| {
                sim.steps_until(engine, 0, "both links to be up", || engine.faces_up() == 2);
            },
        );
        let beside = beside.expect("the second peer");
        waits.sim.withhold_room(BESIDE_AT);
        let mut asked = FROM;
        while waits.heard().len() == (asked - FROM) as usize {
            assert!(asked < FROM + MOST, "a link of no room has a query wait");
            asked += 1;
            beside.send(Command::Query(asked, ASKED));
            waits.sim.turn();
            waits
                .sim
                .steps_until(&waits.engine, 0, "the query to be read", || {
                    waits.read_all()
                });
        }
        waits.heard.lock().unwrap().clear();
        waits.puts(1, 8);
        waits.puts(2, 8);
        assert_eq!(waits.heard(), [], "CONTROL: seed {seed:#x}");
        let long = crate::engine::KEPT_RECORD_BYTES + 1;
        beside.send(Command::QueryLong(asked + 1, ASKED, long));
        waits.sim.turn();
        waits
            .sim
            .steps_until(&waits.engine, 0, "the puts to give way", || {
                waits.heard().len() == 2
            });
        assert_eq!(waits.heard(), [put(1, "put"), put(2, "put")]);
        waits.says_in_vain(put_of(3, 8));
        assert_eq!(waits.heard().len(), 2, "seed {seed:#x}: the third waits");
        waits.sim.give_room(BESIDE_AT);
        let heard = waits.frees();
        let of = |theirs: bool| -> Vec<Heard> {
            let from = |heard: &&Heard| matches!(heard, Heard::Asked(rid) if *rid > FROM);
            heard
                .iter()
                .filter(|heard| from(heard) == theirs)
                .cloned()
                .collect()
        };
        assert_eq!(of(true), [Heard::Asked(asked), Heard::Asked(asked + 1)]);
        assert_eq!(
            of(false),
            [
                put(1, "put"),
                put(2, "put"),
                Heard::Asked(waits.kept),
                put(3, "put")
            ],
            "seed {seed:#x}"
        );
    });
}

/// The replies and the end of a get of the program's own, read behind a query that waits, reach it
/// behind the put that came before them, and are all read. Turned red by a reply handed as it is read,
/// before a put sent before it.
#[cfg(feature = "query")]
#[test]
fn a_reply_behind_a_query_that_waits_is_heard_after_the_put_before_it() {
    use super::super::get::{ask, remote_get};
    each_seed(|seed| {
        let mut asked = None;
        let waits = Waits::after(seed, |sim, router, engine| {
            router.send(Command::Silence);
            let (issued, leg) = ask(engine, "demo/other", &remote_get(), None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.steps_until(engine, 0, "the router to be asked", || {
                router.seen(|s| !s.request_ids.is_empty())
            });
            asked = Some((router.seen(|s| s.request_ids[0]), leg));
        });
        let (rid, leg) = asked.expect("the get was asked");
        waits.puts(1, 8);
        waits.says(Command::ReplyBatch(rid, "demo/other", 1));
        waits.says(Command::EndReplies(rid));
        assert!(waits.read_all(), "CONTROL: seed {seed:#x}: all was read");
        {
            let leg = leg.lock().unwrap();
            assert!(
                !leg.ended && leg.replies.is_empty(),
                "seed {seed:#x}: heard before the put sent before it"
            );
        }
        assert_eq!(waits.heard(), [], "seed {seed:#x}: the query waits");
        assert_eq!(
            waits.frees(),
            [Heard::Asked(waits.kept), put(1, "put")],
            "seed {seed:#x}"
        );
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "seed {seed:#x}: the get ends");
        assert_eq!(leg.replies.len(), 1, "seed {seed:#x}: with its reply");
    });
}

/// A subscriber that asks for a publisher's history is handed the values put live while the history was
/// owed, though the history's last value and its end come behind them and all of it behind a query that
/// waits: the values are read where they were sent, before the history that covers them, whether the
/// store has room for all of it or is full of what came before. Turned red by a reply or an end of
/// replies handed before the puts sent before it: a subscriber then takes the history's last for the
/// last delivered, and drops the values it covers.
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness"
))]
#[test]
fn a_history_behind_a_query_that_waits_takes_no_value_put_before_its_end() {
    use wz_ext_pubsub::advanced_subscriber::{
        AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
    };
    use wz_session_core::sample::SourceInfo;
    /// The payload of the puts that fill the store first.
    const LEN: usize = 200;
    each_seed(|seed| {
        for fills in [0, 2 * crate::engine::KEPT_RECORD_BYTES / LEN] {
            let delivered: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = delivered.clone();
            let mut asked = None;
            let waits = Waits::after(seed, |sim, router, engine| {
                router.send(Command::Silence);
                let subscriber = EngineSubscriber::declare(
                    engine,
                    "demo/data",
                    AdvancedSubscriberOptions::default().with_history(HistoryConfig::new()),
                    move |sample| {
                        into.lock()
                            .unwrap()
                            .push(sample.with_view(|view| view.payload[0]));
                    },
                )
                .expect("the subscriber declares on the cooperative engine");
                sim.steps_until(engine, 0, "the router to be asked", || {
                    router.seen(|s| !s.request_ids.is_empty())
                });
                asked = Some((router.seen(|s| s.request_ids[0]), subscriber));
            });
            let (rid, _subscriber) = asked.expect("the history was asked for");
            for number in 0..fills {
                waits.puts(u32::try_from(number).expect("a count"), LEN);
            }
            waits.says(Command::PushSequenced("demo/data", &[4], 4));
            waits.says(Command::PushSequenced("demo/data", &[5], 5));
            let key = wz_session_core::wire_key::WireKey::literal("demo/data").expect("a key");
            let last = wz_session_core::response_build::ResponseReplyBuilder::new(rid, key, &[5])
                .source_info(&SourceInfo::new(&[2], 7, 5))
                .build()
                .expect("a reply of a few bytes");
            waits.says(Command::Tell(NetworkMessage::Response(Box::new(last))));
            waits.says(Command::EndReplies(rid));
            assert!(waits.read_all(), "CONTROL: seed {seed:#x}: all was read");
            waits.frees();
            assert_eq!(
                *delivered.lock().unwrap(),
                [4, 5],
                "seed {seed:#x}: behind {fills} puts"
            );
        }
    });
}
