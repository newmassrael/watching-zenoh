//! The declarations of a link told in turns (`declaration-sync-pacing`): a paced replay
//! sends a burst a turn and waits the interval between turns, a declaration made while it goes on
//! is told once, in its turn, a retraction is sent only if the peer was told of the entry, a
//! replay is not resumed on another link, and an unpaced one is a single turn. Both forms tell a
//! new peer the same declarations in the same order, in a build of either domain of the policy.
//! A replay to a peer the session meets as the peer hat's two north-bound peers ends, when the
//! config says so, with the `DeclareFinal` of the initial interest, once and after the last turn,
//! in a build that answers Interests (`interest-answer`); a build that answers none sends it to
//! no face.
//!
//! The sessions and the peers they lose and dial again run in the simulated world
//! ([`super::sim`]), so a turn comes when the test moves the clock to it and an absence is read
//! once the world rests.

use crate::EngineHold;
#[cfg(all(feature = "std", not(wz_told_at_once)))]
use core::sync::atomic::Ordering;

use wz_capi_port::{EntityRow, PeerLists, SessionApi, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{CatchAll, Command, Stated, ROUTER_ZID};
use crate::{CoopConfig, CoopLinks, Session};

/// Declare a subscriber on `key` that hears nothing, for the declaration it makes.
fn subscribe<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    key: &str,
) -> EntityRow {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("a session with ids left declares")
        .id
}

/// How many declarations the router has been told.
fn told(router: &StandIn) -> usize {
    router.seen(|seen| seen.declares)
}

/// The ids of the subscribers `router` was declared, in the order the declarations arrived.
fn told_subscribers(router: &StandIn) -> Vec<u64> {
    router.seen(|seen| seen.subscribers.clone())
}

/// `config`, dialling its peer again 50 ms after the link to it is lost.
fn redialling(config: Stated) -> Stated {
    config.with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    })
}

/// End `engine`'s link from its peer's side: `peer` closes it and goes, and the session has read
/// that it did.
fn lose(sim: &Sim, engine: &SimEngine, peer: StandIn) {
    peer.send(Command::Close);
    drop(peer);
    sim.reads_until(engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
}

/// Step `engine` until `done`, the clock going on 10 ms a step.
fn until(sim: &Sim, engine: &SimEngine, what: &str, done: impl FnMut() -> bool) {
    sim.steps_with_time(engine, 10, what, done);
}

/// Step `engine` through the next `ms` and to the world's rest, so what its peer is going to be
/// told by then has reached it.
fn pass(sim: &Sim, engine: &SimEngine, ms: u64) {
    let clock = sim.clock();
    let past = clock.now_us() + ms * 1_000;
    until(sim, engine, "the time to pass", || clock.now_us() >= past);
    sim.rest(engine);
}

/// A session that holds `keys` as subscribers, whose link is lost and dialled again with the
/// declarations paced as `pacing` says: the new router, the session, and the subscribers' ids, as
/// soon as the new link is established and its first turn is sent.
fn reconnected(
    sim: &Sim,
    keys: &[&str],
    pacing: Option<ReplayPacing>,
) -> (StandIn, EngineHold<SimEngine>, Vec<EntityRow>) {
    let (router, engine, ids, _) = reconnected_after(sim, keys, pacing);
    (router, engine, ids)
}

/// [`reconnected`], and the ids of the subscribers the first router was declared as the session
/// made them, in the order it made them.
fn reconnected_after(
    sim: &Sim,
    keys: &[&str],
    pacing: Option<ReplayPacing>,
) -> (StandIn, EngineHold<SimEngine>, Vec<EntityRow>, Vec<u64>) {
    let first = sim.stand_in(CatchAll::None);
    let engine = sim.open(redialling(sim.config()));
    let ids: Vec<EntityRow> = keys.iter().map(|key| subscribe(&engine, key)).collect();
    until(
        sim,
        &engine,
        "the router to be told every subscriber",
        || told(&first) == keys.len(),
    );
    let live = told_subscribers(&first);
    lose(sim, &engine, first);
    engine
        .set_replay_pacing(pacing)
        .expect("a test states a pace only where the build reaches one");
    let second = sim.stand_in(CatchAll::None);
    until(sim, &engine, "the first turn of the replay", || {
        told(&second) >= 1
    });
    (second, engine, ids, live)
}

/// A paced replay tells a burst, then waits the interval: five subscribers at two a turn reach the
/// router as two, two and one, and the session is not synced until the last turn. The CONTROL is
/// that every declaration did arrive, once.
#[test]
fn a_paced_replay_tells_a_burst_a_turn_and_waits_between_turns() {
    // A build that reaches no pace replays in one lap whatever is stated.
    if !ReplayPacing::REACHABLE {
        return;
    }
    let interval_ms = 400;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let pace = ReplayPacing::new(2, interval_ms);
        let (router, engine, _) = reconnected(&sim, &["a/1", "a/2", "a/3", "a/4", "a/5"], pace);
        let clock = sim.clock();
        let first_seen = clock.now_us();
        assert!(
            told(&router) <= 2,
            "the first turn is a burst of two, not the five the session holds (seed {seed:#x})"
        );
        assert!(
            !engine.declarations_synced(),
            "three declarations are still owed (seed {seed:#x})"
        );
        // Well inside the first interval nothing more has gone out.
        pass(&sim, &engine, interval_ms / 2);
        assert_eq!(
            told(&router),
            2,
            "the second turn is an interval away (seed {seed:#x})"
        );
        until(&sim, &engine, "the replay to finish", || {
            engine.declarations_synced()
        });
        // Three turns are two intervals long, less the step the first was seen in: one interval
        // would be two turns and none an unpaced replay.
        let took = clock.now_us() - first_seen;
        assert!(
            took >= (interval_ms + interval_ms / 2) * 1_000,
            "three turns take two intervals, took {took} us (seed {seed:#x})"
        );
        sim.rest(&engine);
        assert_eq!(told(&router), 5, "every one arrived (seed {seed:#x})");
        pass(&sim, &engine, interval_ms);
        assert_eq!(told(&router), 5, "each was told once (seed {seed:#x})");
    });
}

/// A declaration made while the replay goes on is told once, in its turn: it is stored behind the
/// cursor and the replay reaches it, so it is not sent at once and not sent twice.
#[test]
fn a_declaration_made_during_the_replay_is_told_once_in_its_turn() {
    // A build that reaches no pace replays in one lap whatever is stated.
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let pace = ReplayPacing::new(1, 300);
        let (router, engine, _) = reconnected(&sim, &["b/1", "b/2", "b/3"], pace);
        assert_eq!(told(&router), 1, "one declaration a turn (seed {seed:#x})");
        subscribe(&engine, "b/4");
        pass(&sim, &engine, 100);
        assert_eq!(
            told(&router),
            1,
            "the new subscriber waits for its turn behind the ones not yet told (seed {seed:#x})"
        );
        until(&sim, &engine, "the replay to finish", || {
            engine.declarations_synced()
        });
        pass(&sim, &engine, 600);
        assert_eq!(
            told(&router),
            4,
            "three held and one made, each told once (seed {seed:#x})"
        );
    });
}

/// A retraction made while the replay goes on is sent only if the peer was told of the entry: the
/// subscriber the replay has passed is retracted on the wire, the one it has not reached is
/// dropped and the peer never hears of it.
#[test]
fn a_retraction_during_the_replay_is_sent_only_if_the_peer_was_told() {
    // A build that reaches no pace replays in one lap whatever is stated.
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let pace = ReplayPacing::new(1, 300);
        let (router, engine, ids) = reconnected(&sim, &["c/1", "c/2", "c/3", "c/4"], pace);
        assert_eq!(told(&router), 1, "only c/1 was told (seed {seed:#x})");
        let named: Vec<u64> = ids
            .iter()
            .map(|&id| u64::from(engine.entity_id_of(id).expect("the subscriber stands")))
            .collect();
        engine.undeclare_entity(ids[0]);
        engine.undeclare_entity(ids[3]);
        until(&sim, &engine, "the replay to finish", || {
            engine.declarations_synced()
        });
        pass(&sim, &engine, 600);
        assert_eq!(
            told_subscribers(&router),
            named[..3],
            "c/1, c/2 and c/3, each once, and never c/4 (seed {seed:#x})"
        );
        assert_eq!(
            router.seen(|seen| seen.undeclared_subscribers.clone()),
            named[..1],
            "c/1 alone is retracted: c/4 was never told (seed {seed:#x})"
        );
        assert_eq!(told(&router), 4, "and nothing else (seed {seed:#x})");
    });
}

/// A replay is not resumed on another link: one cut short by a lost link begins again from the
/// first entry on the next, whose peer holds nothing.
#[test]
fn a_replay_cut_short_by_a_lost_link_begins_again_on_the_next() {
    // A build that reaches no pace replays in one lap whatever is stated.
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let pace = ReplayPacing::new(1, 500);
        let (router, engine, _) = reconnected(&sim, &["d/1", "d/2", "d/3"], pace);
        assert_eq!(told(&router), 1, "seed {seed:#x}");
        lose(&sim, &engine, router);
        assert!(
            engine.declarations_synced(),
            "a session with no link established owes nothing yet (seed {seed:#x})"
        );
        let next = sim.stand_in(CatchAll::None);
        until(&sim, &engine, "the first turn on the new link", || {
            told(&next) >= 1
        });
        until(&sim, &engine, "the replay to finish", || {
            engine.declarations_synced()
        });
        pass(&sim, &engine, 600);
        assert_eq!(
            told(&next),
            3,
            "the new peer was told all three, once (seed {seed:#x})"
        );
    });
}

/// A session opened under a snapshot holds that snapshot and replays at the pace it states, not
/// at the build's; the open that resolves its own snapshot holds the build's.
#[test]
fn a_session_replays_at_the_pace_of_the_snapshot_it_is_handed() {
    use wz_session_core::policy::{DeclarationSyncPacing, SessionPolicy};
    let build = SessionPolicy::defaults();
    let other = if build.declaration_sync_pacing() {
        DeclarationSyncPacing::Off
    } else {
        DeclarationSyncPacing::On
    };
    let mut handed = SessionPolicy::defaults();
    if handed.select_declaration_sync_pacing(other).is_err() {
        // The build allows one value: there is no other snapshot to hand.
        return;
    }
    let sim = Sim::new(1);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open_under(sim.config(), handed);
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let (pacing, held) = engine.policy_in_force().expect("the session is open");
    assert_eq!(held, handed);
    assert_eq!(pacing, ReplayPacing::of_snapshot(&handed, &limits));
    assert_ne!(pacing, ReplayPacing::of_snapshot(&build, &limits));

    // Control: the open that resolves its own snapshot holds the build's and its pace.
    let sim = Sim::new(1);
    let _router = sim.stand_in(CatchAll::None);
    let own = sim.open(sim.config());
    let (pacing, held) = own.policy_in_force().expect("the session is open");
    assert_eq!(held, build);
    assert_eq!(pacing, ReplayPacing::of_snapshot(&build, &limits));
}

/// The pace limits of the snapshot a session opens with are the pace it replays at: a burst the
/// config's limits state is the burst of the dial face's pace, not the build's.
#[test]
fn a_session_replays_at_the_pace_limits_of_the_snapshot_it_is_handed() {
    use wz_session_core::policy::{DeclarationSyncPacing, SessionPolicy};
    let mut paced = SessionPolicy::defaults();
    if paced
        .select_declaration_sync_pacing(DeclarationSyncPacing::On)
        .is_err()
    {
        // The build keeps pacing off: no snapshot paces a replay.
        return;
    }
    let mut limits = wz_session_core::limits::SessionLimits::defaults();
    if limits.select_declaration_sync_burst_messages(3).is_err() {
        // A build of one value refuses another: there is no other snapshot to hand.
        return;
    }
    let sim = Sim::new(1);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open_under(sim.config().under(limits), paced);
    let (pacing, _) = engine.policy_in_force().expect("the session is open");
    assert_eq!(pacing.map(|pace| pace.burst()), Some(3));
}

/// Without a pace the replay is one turn: everything the session holds goes out when the link
/// comes up, and the session is synced at once.
#[test]
fn an_unpaced_replay_is_one_turn() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine, _) = reconnected(&sim, &["e/1", "e/2", "e/3", "e/4"], None);
        sim.rest(&engine);
        assert_eq!(
            told(&router),
            4,
            "every declaration, the clock standing still (seed {seed:#x})"
        );
        assert!(engine.declarations_synced(), "seed {seed:#x}");
    });
}

/// Each form of the replay tells the new peer the declarations the first peer was told as the
/// session made them, every one and in the same order: the one turn of an unpaced session, which
/// a build that reaches no pace makes as one lap when the link comes up, and the turns of a paced
/// one, which a build that reaches no pace holds no code of. The CONTROL is that the first peer
/// was told every subscriber, so the order compared is a whole one.
#[test]
fn every_form_of_the_replay_tells_the_new_peer_the_same_declarations_in_the_same_order() {
    let keys = ["f/1", "f/2", "f/3", "f/4", "f/5"];
    let mut forms = vec![None];
    if ReplayPacing::REACHABLE {
        forms.push(ReplayPacing::new(2, 50));
    }
    each_seed(|seed| {
        for &pacing in &forms {
            let sim = Sim::new(seed);
            let (router, engine, ids, live) = reconnected_after(&sim, &keys, pacing);
            assert_eq!(
                live.len(),
                keys.len(),
                "{pacing:?}: the first peer was told each (seed {seed:#x})"
            );
            until(&sim, &engine, "the replay to finish", || {
                engine.declarations_synced() && told(&router) == keys.len()
            });
            assert_eq!(
                told_subscribers(&router),
                live,
                "{pacing:?}: the new peer is told what the first was, in its order (seed {seed:#x})"
            );
            let held: Vec<u64> = ids
                .iter()
                .map(|&id| u64::from(engine.entity_id_of(id).expect("the subscriber stands")))
                .collect();
            assert_eq!(
                live, held,
                "{pacing:?}: the order the session made them in (seed {seed:#x})"
            );
        }
    });
}

/// The replay to a new peer tells a key expression declaration before a subscriber that names it,
/// though the session made another subscriber before that declaration: what a kind depends on is
/// told first (`engine/replay.rs`'s order), as zenoh-pico's push to a new peer sends its resources
/// before its subscribers. Turned red by a replay that tells the entities before the key
/// expressions, which names the subscriber by an id its new peer does not hold yet.
#[test]
fn the_replay_tells_a_key_expression_before_the_subscriber_that_names_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let engine = sim.open(redialling(sim.config()));
        let literal = subscribe(&engine, "k/before");
        let hold = engine
            .acquire_keyexpr("k/named")
            .expect("room for a key expression declaration");
        let id = crate::tests::held_mapping(&hold);
        let named = engine
            .declare_entity_on_wire(
                "k/named/a",
                WireKey::aliased_tail(id, "/a".len()),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares")
            .id;
        until(
            &sim,
            &engine,
            "the router to be told the three declarations",
            || told(&first) == 3,
        );
        assert_eq!(
            first.seen(|seen| seen.declared_kinds.clone()),
            ["subscriber", "keyexpr", "subscriber"],
            "CONTROL: the live link is told each as the session makes it (seed {seed:#x})"
        );
        lose(&sim, &engine, first);
        let second = sim.stand_in(CatchAll::None);
        until(&sim, &engine, "the replay to finish", || {
            engine.declarations_synced() && told(&second) == 3
        });
        assert_eq!(
            second.seen(|seen| seen.declared_kinds.clone()),
            ["keyexpr", "subscriber", "subscriber"],
            "the key expression is told before every subscriber (seed {seed:#x})"
        );
        engine.undeclare_entity(named);
        engine.undeclare_entity(literal);
        hold.release(&*engine);
    });
}

/// A session that holds three key expression declarations, whose link is lost and dialled again
/// with its replay paced at one declaration a turn and `interval_ms` between turns, opened under
/// the build's own resolution of its policies as `select` changes it: the new router, the
/// session, the holds, and the id and key of the last declaration, which the replay has not told
/// the new link yet, as soon as its first turn arrived.
#[cfg(feature = "push")]
struct Owing {
    router: StandIn,
    engine: EngineHold<SimEngine>,
    holds: Vec<wz_capi_port::KeyHold>,
    id: wz_session_core::wire_id::ExprId,
    key: &'static str,
}

#[cfg(feature = "push")]
impl Owing {
    fn on_a_new_link(
        sim: &Sim,
        interval_ms: u64,
        select: fn(&mut wz_session_core::policy::SessionPolicy),
    ) -> Self {
        let first = sim.stand_in(CatchAll::None);
        let config = redialling(sim.config());
        let mut policy = crate::engine::resolve_policy(&config);
        select(&mut policy);
        let engine = sim.open_under(config, policy);
        let keys = ["owed/a", "owed/b", "owed/c"];
        let holds: Vec<_> = keys
            .iter()
            .map(|key| {
                engine
                    .acquire_keyexpr(key)
                    .expect("room for a key expression declaration")
            })
            .collect();
        until(
            sim,
            &engine,
            "the router to be told every declaration",
            || first.seen(|seen| seen.keyexprs.len()) == keys.len(),
        );
        lose(sim, &engine, first);
        engine
            .set_replay_pacing(ReplayPacing::new(1, interval_ms))
            .expect("a build that reaches a pace takes one");
        let router = sim.stand_in(CatchAll::None);
        until(sim, &engine, "the first turn of the replay", || {
            told(&router) >= 1
        });
        let id = crate::tests::held_mapping(&holds[keys.len() - 1]);
        assert!(
            !router.seen(|seen| seen.keyexprs.contains(&u64::from(id))),
            "CONTROL: the declaration the put names is owed still"
        );
        Self {
            router,
            engine,
            holds,
            id,
            key: keys[keys.len() - 1],
        }
    }

    /// Put on the last declaration's id as `options` say, with nothing for the session's own
    /// subscribers: what the put was answered.
    fn put(
        &self,
        options: wz_session_core::publish_options::PublishOptions<'_>,
    ) -> Result<usize, wz_capi_port::FanoutError> {
        self.engine.publish_on_wire_all(
            self.key,
            &WireKey::aliased(self.id, None),
            b"after",
            &options.with_locality(Locality::Remote),
        )
    }

    /// Hold the router to one Push, which names its key whole and so by no id it had not been told,
    /// put the way `way` names.
    fn went_whole(&self, way: &str) {
        assert_eq!(
            self.router.seen(|seen| seen.undeclared_pushes.clone()),
            [] as [wz_session_core::wire_id::ExprId; 0],
            "{way}: the put named a declaration the link was not told yet"
        );
        assert_eq!(
            self.router.seen(|seen| seen.push_keys.clone()),
            [(0, Some(self.key.to_owned()))],
            "{way}: the put names its key whole"
        );
    }

    fn close(self) {
        for hold in self.holds {
            hold.release(&*self.engine);
        }
    }
}

/// A blocking put sent by each of the ways that pass the faces apart from a plain put's, an
/// admission retry, the all-or-none form under a retry and a set of nodes, names its key whole on
/// a new link not told the declaration, as a plain put does
/// (`super::replay_names::a_write_amid_a_paced_replay_names_its_key_so_the_peer_reads_it`): the
/// router receives it once, with the whole key, as zenoh names a put on each face by the
/// declaration that face holds (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `.unwrap_or_else(|| [&self.expr, suffix].concat().into())`). The clock stands still from the put
/// to its arrival, so none waited for a turn of the replay. CONTROL: each way's declaration was
/// owed when its put was made. Turned red by a way whose leg names a declaration a face was not told
/// (`Replays::names_everywhere` not asked as its leg is named, `Session::leg_of`).
#[cfg(all(
    feature = "push",
    any(feature = "admission-retry", feature = "publish-targets")
))]
#[test]
fn a_put_by_each_way_of_its_own_names_its_key_whole_on_a_new_link_not_told_it() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    if !ReplayPacing::REACHABLE {
        return;
    }
    #[cfg(feature = "admission-retry")]
    fn admits_retry(policy: &mut wz_session_core::policy::SessionPolicy) {
        policy
            .select_publisher_admission_retry(wz_session_core::policy::PublisherAdmissionRetry::On)
            .expect("a build carrying admission-retry admits it on");
    }
    #[cfg(feature = "admission-retry")]
    let retry = wz_session_core::admission_retry::AdmissionRetry::new(60, 50_000)
        .expect("a retry the build takes");
    #[cfg(feature = "publish-targets")]
    let set = {
        let mut id = [0_u8; wz_session_core::peer_target::MAX_PEER_ID_BYTES];
        let zid = super::config_zid(ROUTER_ZID).expect("the router's id");
        id[..zid.len()].copy_from_slice(&zid);
        [id]
    };
    let blocking = || PublishOptions::put().with_congestion_control(CongestionControl::Block);
    type Select = fn(&mut wz_session_core::policy::SessionPolicy);
    let mut ways: Vec<(&str, PublishOptions<'_>, Select)> = Vec::new();
    // A build that carries no retry, or no all-or-none form, refuses it by name.
    #[cfg(feature = "admission-retry")]
    if crate::CARRIES_ADMISSION_RETRY {
        ways.push((
            "admission retry",
            blocking().with_admission_retry(retry),
            admits_retry,
        ));
    }
    #[cfg(all(feature = "atomic-tx", feature = "admission-retry"))]
    if crate::CARRIES_ADMISSION_RETRY && crate::CARRIES_ATOMIC_TX {
        ways.push((
            "all or none",
            blocking().with_atomic_tx().with_admission_retry(retry),
            |policy| {
                admits_retry(policy);
                policy
                    .select_multi_route_atomic_tx(wz_session_core::policy::MultiRouteAtomicTx::On)
                    .expect("a build carrying atomic-tx admits it on");
            },
        ));
    }
    #[cfg(feature = "publish-targets")]
    ways.push((
        "set of nodes",
        blocking().with_target_nodes(
            wz_session_core::peer_target::TargetNodes::new(&set).expect("a set of nodes"),
        ),
        |_| {},
    ));
    each_seed(|seed| {
        for (way, options, select) in &ways {
            let sim = Sim::new(seed);
            let owing = Owing::on_a_new_link(&sim, 300, *select);
            let answer = owing.put(options.clone());
            assert_eq!(
                answer.map(drop),
                Ok(()),
                "{way}: the put was sent (seed {seed:#x})"
            );
            sim.rest(&owing.engine);
            owing.went_whole(way);
            owing.close();
        }
    });
}

/// A droppable put made while a new link does not hold the declaration it names yet goes on that
/// link at once, its key named whole, as a blocking put does: the world's waits spend its clock,
/// and the caller is answered with the clock where it was. CONTROL: the declaration was owed when the
/// put was made. Turned red by a droppable put that waits for the declaration, which a paced replay
/// holds for its next turn, or by one dropped for want of it.
#[cfg(feature = "push")]
#[test]
fn a_droppable_put_on_a_new_link_not_told_its_declaration_goes_whole_at_once() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let owing = Owing::on_a_new_link(&sim, 1_000, |_| {});
        sim.spend_idle_waits();
        let asked_at = sim.clock().now_us();
        let answer =
            owing.put(PublishOptions::put().with_congestion_control(CongestionControl::Drop));
        assert_eq!(
            answer.map(drop),
            Ok(()),
            "a drop of a droppable put is no failure (seed {seed:#x})"
        );
        assert_eq!(
            sim.clock().now_us(),
            asked_at,
            "the put waited for a declaration it does not wait for (seed {seed:#x})"
        );
        sim.rest(&owing.engine);
        owing.went_whole("a droppable put");
        owing.close();
    });
}

/// A pace the build cannot reach is refused as a snapshot that selects the policy's `on` is
/// refused there, and the session keeps the pace it had; a build that reaches one takes it, and
/// no pace is taken by every build. The CONTROL is the build's own selection of the policy: the
/// refusal holds exactly where that selection is refused.
#[test]
fn a_pace_the_build_cannot_reach_is_refused_and_changes_nothing() {
    use wz_session_core::policy::{DeclarationSyncPacing, SessionPolicy};
    use wz_session_core::policy_binding::OutsideDomain;
    let mut policy = SessionPolicy::defaults();
    let selectable = policy
        .select_declaration_sync_pacing(DeclarationSyncPacing::On)
        .is_ok();
    let sim = Sim::new(1);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let (before, _) = engine.policy_in_force().expect("the session is open");
    let pace = ReplayPacing::new(2, 50);
    let stated = engine.set_replay_pacing(pace);
    let (after, _) = engine.policy_in_force().expect("the session is open");
    if selectable {
        assert_eq!(stated, Ok(()));
        assert_eq!(after, pace, "the stated pace is the session's");
    } else {
        assert_eq!(
            stated,
            Err(OutsideDomain {
                value: DeclarationSyncPacing::On
            })
        );
        assert_eq!(after, before, "a refused pace changes nothing");
    }
    assert_eq!(
        engine.set_replay_pacing(None),
        Ok(()),
        "every build sends the declarations in one turn"
    );
}

/// The places among the declarations `router` was told of each `DeclareFinal` of the initial
/// interest, in the order they arrived.
fn initial_finals(router: &StandIn) -> Vec<usize> {
    router.seen(|seen| seen.initial_finals.clone())
}

/// A stand-in that announces itself a peer, which a peer session meets as the peer hat's two
/// north-bound peers.
fn peer_in(sim: &Sim) -> StandIn {
    sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None)
}

/// A peer session's config for `sim`'s stand-in that ends a new face's replay with the Final of the
/// initial interest where `ends_with_final` says, over every peer link as zenoh's peer does.
fn peer_config(sim: &Sim, ends_with_final: bool) -> Stated {
    sim.config().with(|config| CoopConfig {
        whatami: WhatAmI::Peer,
        initial_final: if ends_with_final {
            crate::InitialFinal::EVERY_PEER_LINK
        } else {
            crate::InitialFinal::NO_LINK
        },
        ..config
    })
}

/// A peer session that ends its replays with the Final, holding `keys` as subscribers, whose link
/// to a peer is lost and dialled again with the declarations paced as `pacing` says: the new
/// peer and the session, as soon as the new link's first turn is sent. The CONTROL is that the
/// first peer was told every subscriber and one Final.
#[cfg(wz_initial_final)]
fn reconnected_peer(
    sim: &Sim,
    keys: &[&str],
    pacing: Option<ReplayPacing>,
) -> (StandIn, EngineHold<SimEngine>) {
    let first = peer_in(sim);
    let engine = sim.open(redialling(peer_config(sim, true)));
    for key in keys {
        subscribe(&engine, key);
    }
    until(
        sim,
        &engine,
        "the first peer to be told every subscriber and the Final",
        || told(&first) == keys.len() + 1,
    );
    assert_eq!(
        initial_finals(&first).len(),
        1,
        "the first peer was sent one Final"
    );
    lose(sim, &engine, first);
    engine
        .set_replay_pacing(pacing)
        .expect("a test states a pace only where the build reaches one");
    let second = peer_in(sim);
    until(sim, &engine, "the first turn of the replay", || {
        told(&second) >= 1
    });
    (second, engine)
}

/// A link that comes up to a peer the session meets as a peer is told the Final of the initial
/// interest once, after every declaration the replay owed it, and a declaration the session makes
/// later is followed by no second Final. Turned red by a Final sent before the replay
/// (the transfer's end told before its rows), not sent at all, or sent again by a later
/// declaration.
#[cfg(wz_initial_final)]
#[test]
fn a_peer_face_is_sent_the_initial_final_once_after_its_replay() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = reconnected_peer(&sim, &["g/1", "g/2"], None);
        sim.rest(&engine);
        assert_eq!(
            told(&router),
            3,
            "the replay and its Final (seed {seed:#x})"
        );
        assert_eq!(
            initial_finals(&router),
            vec![3],
            "the Final follows both subscribers, once (seed {seed:#x})"
        );
        subscribe(&engine, "g/3");
        pass(&sim, &engine, 100);
        assert_eq!(told(&router), 4, "the later subscriber (seed {seed:#x})");
        assert_eq!(
            initial_finals(&router),
            vec![3],
            "a later declaration is followed by no second Final (seed {seed:#x})"
        );
    });
}

/// A session assembled with its links held back and declared into before they open tells the
/// peer of its first link every declaration in that link's replay, the Final of the initial
/// interest after the last: what `CoopDrive::open_links` opens for a program that declares
/// first. The CONTROL is that no link was up while the session was declared into. Turned red by
/// an `open_links` that opens nothing, or a replay that does not read the declarations made
/// before the link came up.
#[cfg(any(wz_interest_answer, feature = "listen"))]
#[test]
fn a_session_declared_into_before_its_links_open_tells_its_first_peer_all_before_the_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = peer_in(&sim);
        let engine = sim.assembled(peer_config(&sim, true));
        let drive = SimEngine::into_drive(engine.clone());
        subscribe(&engine, "h/1");
        subscribe(&engine, "h/2");
        assert!(
            engine.peer_identities().is_empty(),
            "CONTROL: no link is up while the session is declared into (seed {seed:#x})"
        );
        drive
            .open_links(crate::OpenUntil::LinkUp)
            .expect("the links open");
        until(&sim, &engine, "the replay and its Final", || {
            told(&router) == 3
        });
        pass(&sim, &engine, 100);
        assert_eq!(
            initial_finals(&router),
            vec![3],
            "the Final follows both subscribers, once (seed {seed:#x})"
        );
        assert_eq!(
            told_subscribers(&router).len(),
            2,
            "each subscriber told once (seed {seed:#x})"
        );
    });
}

/// A paced replay sends the Final only in the turn that tells its last declaration: none while
/// turns are owed, and one after the last. Turned red by a Final sent by the first turn of a
/// paced replay.
#[cfg(wz_initial_final)]
#[test]
fn a_paced_replay_sends_the_initial_final_after_its_last_turn() {
    // A build that reaches no pace replays in one lap whatever is stated.
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let pace = ReplayPacing::new(1, 300);
        let (router, engine) = reconnected_peer(&sim, &["h/1", "h/2", "h/3"], pace);
        assert!(
            initial_finals(&router).is_empty(),
            "two turns are still owed (seed {seed:#x})"
        );
        until(&sim, &engine, "the replay to finish", || {
            engine.declarations_synced()
        });
        pass(&sim, &engine, 400);
        assert_eq!(told(&router), 4, "the Final came (seed {seed:#x})");
        assert_eq!(
            initial_finals(&router),
            vec![4],
            "the Final follows the last turn, once (seed {seed:#x})"
        );
    });
}

/// No Final goes to a face the session's rules leave out: not from a client, which pushes to
/// none, nor to a router under zenoh's `initial-push-remote`, nor from a session whose rule tells
/// no link one, nor over a zenoh-pico peer's first transport, which zenoh-pico opens with no push:
/// a client meeting a peer under zenoh-pico's value, a peer meeting a router under zenoh's, a peer
/// whose rule tells no link and a pico peer over the link it dialled with no port listening are
/// each told the subscriber alone. A peer meeting a router under zenoh-pico's value is told the
/// Final, as zenoh-pico pushes to every peer link it adds whatever the remote's role. The CONTROL
/// is the peer meeting a peer under zenoh's rule, told the Final beside it. Turned red by a Final
/// sent without reading the rule (`config.initial_final` in `start_link_replay`), the roles
/// (`meets_remote_as_peer_hat`), the session's `initial-push-remote` or the place.
#[cfg(wz_initial_final)]
#[test]
fn no_initial_final_goes_to_a_face_that_is_not_a_peer_or_when_the_switch_is_off() {
    use crate::InitialFinal;
    use wz_session_core::policy::InitialPushRemote::{self, AnyRole, NorthBoundPeer};
    use wz_session_core::wire_dialect::WireDialect;
    let cases = [
        (
            "a client meeting a peer",
            WhatAmI::Client,
            WhatAmI::Peer,
            InitialFinal::EVERY_PEER_LINK,
            WireDialect::Zenoh,
            AnyRole,
        ),
        (
            "a peer meeting a router under zenoh's value",
            WhatAmI::Peer,
            WhatAmI::Router,
            InitialFinal::EVERY_PEER_LINK,
            WireDialect::Zenoh,
            NorthBoundPeer,
        ),
        (
            "a peer whose rule tells no link",
            WhatAmI::Peer,
            WhatAmI::Peer,
            InitialFinal::NO_LINK,
            WireDialect::Zenoh,
            AnyRole,
        ),
        (
            "a pico peer over its first transport",
            WhatAmI::Peer,
            WhatAmI::Peer,
            InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
            WireDialect::Pico,
            AnyRole,
        ),
        (
            "a peer meeting a router under zenoh-pico's value",
            WhatAmI::Peer,
            WhatAmI::Router,
            InitialFinal::EVERY_PEER_LINK,
            WireDialect::Pico,
            AnyRole,
        ),
        (
            "CONTROL: a peer meeting a peer",
            WhatAmI::Peer,
            WhatAmI::Peer,
            InitialFinal::EVERY_PEER_LINK,
            WireDialect::Zenoh,
            NorthBoundPeer,
        ),
    ];
    each_seed(|seed| {
        for (what, role, remote, rule, dialect, push) in cases {
            let sim = Sim::new(seed);
            let router = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, remote, CatchAll::None);
            let opening = sim
                .config()
                .with(|config| CoopConfig {
                    whatami: role,
                    initial_final: rule,
                    ..config
                })
                .spoken_in(dialect);
            let mut policy = crate::engine::resolve_policy(&opening);
            policy
                .select_initial_push_remote(push)
                .expect("policy-selection keeps every value in the test build's domain");
            let engine = sim.open_under(opening, policy);
            subscribe(&engine, "i/1");
            pass(&sim, &engine, 100);
            let owed = role == WhatAmI::Peer
                && rule == InitialFinal::EVERY_PEER_LINK
                && (remote == WhatAmI::Peer || push == InitialPushRemote::AnyRole);
            assert_eq!(
                initial_finals(&router).len(),
                usize::from(owed),
                "{what}: a Final only where the rule tells the link one and the session pushes to \
                 its remote (seed {seed:#x})"
            );
            assert_eq!(
                told(&router),
                1 + usize::from(owed),
                "{what}: the subscriber, and the Final where it is owed (seed {seed:#x})"
            );
        }
    });
}

/// A build that neither listens nor answers an Interest, a client that only dials, owes no face the
/// Final of the initial interest: a peer meeting a peer with the switch on is told its subscriber
/// and nothing after it. The CONTROL is the subscriber, which shows the replay ran over the link the
/// Final would have ended. Turned red by a Final sent from a build without `listen` and without
/// `interest-answer` (`start_link_replay` or the transfer's end compiled into it).
#[cfg(not(wz_initial_final))]
#[test]
fn a_build_that_answers_no_interest_sends_no_initial_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = peer_in(&sim);
        let engine = sim.open(peer_config(&sim, true));
        subscribe(&engine, "k/1");
        pass(&sim, &engine, 100);
        assert_eq!(
            told_subscribers(&router).len(),
            1,
            "CONTROL: the replay told the subscriber (seed {seed:#x})"
        );
        assert!(
            initial_finals(&router).is_empty(),
            "no Final from a build that answers no Interest (seed {seed:#x})"
        );
        assert_eq!(told(&router), 1, "the subscriber alone (seed {seed:#x})");
    });
}

/// A session that listens tells a face it took off its port, whose peer dialled it as a peer,
/// the Final of the initial interest once, after the declaration its replay owed it, and a
/// declaration it makes later is followed by no second Final: what a zenoh peer that dials a
/// listener waits for before its open returns. A client that dials it is told the declarations
/// and no Final under zenoh's `initial-push-remote`, and the Final as well under zenoh-pico's,
/// as zenoh-pico pushes to each peer link it accepts whatever the remote's role. The CONTROL is
/// the peer. The dialler is a stand-in that dials the listener over a
/// stream of the simulated world, and the listener is handed to the world, so each wait is for
/// the turn that brings what it waits for and each absence is read once the world rests, under
/// each seed. A zenoh-pico peer's face taken off its port is told the Final as zenoh's is, as
/// zenoh-pico pushes to each peer it accepts. Turned red by an accepted face whose replay is not
/// ended with the Final (`start_link_replay` not reached from `bring_up_with` for a link
/// taken off a port, or its peer's role not read off that link, or the face read as the first
/// transport), or ended with it twice.
#[cfg(feature = "listen")]
#[test]
fn a_face_taken_off_a_port_is_sent_the_initial_final_once_after_its_replay() {
    use crate::InitialFinal;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::policy::{InitialPushRemote, SessionPolicy};
    use wz_session_core::wire_dialect::WireDialect;

    use super::sim::{each_seed, Sim, SESSION_HOST};
    use super::{client_config, config_zid};

    /// Where the listener takes its peers.
    const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
    /// The host the stand-in dials from.
    const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

    let cases = [
        (
            "a client that dials the listener",
            WhatAmI::Client,
            InitialFinal::EVERY_PEER_LINK,
            WireDialect::Zenoh,
            InitialPushRemote::NorthBoundPeer,
        ),
        (
            "a client that dials a pico listener",
            WhatAmI::Client,
            InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
            WireDialect::Pico,
            InitialPushRemote::AnyRole,
        ),
        (
            "a peer that dials a pico listener",
            WhatAmI::Peer,
            InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
            WireDialect::Pico,
            InitialPushRemote::AnyRole,
        ),
        (
            "CONTROL: a peer that dials the listener",
            WhatAmI::Peer,
            InitialFinal::EVERY_PEER_LINK,
            WireDialect::Zenoh,
            InitialPushRemote::NorthBoundPeer,
        ),
    ];
    each_seed(|seed| {
        for (what, remote, rule, dialect, push) in cases {
            let sim = Sim::new(seed);
            let mut policy = SessionPolicy::defaults();
            policy
                .select_initial_push_remote(push)
                .expect("policy-selection keeps every value in the test build's domain");
            let listener = sim.hand(
                sim.open_ip_keyed(
                    SESSION_HOST,
                    client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            initial_final: rule,
                            reply_keys: Default::default(),
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xa4),
                            ..asks
                        })
                        .listen(vec![format!("tcp/{LISTENER_AT}")])
                        .spoken_in(dialect),
                    policy,
                    crate::OpenKeyIds::none(),
                )
                .expect("the listener opens"),
            );
            subscribe(&*listener, "j/1");
            let dialler = sim.tcp_stand_in_dialling(DIALLER_HOST, LISTENER_AT, ROUTER_ZID, remote);
            let told = || dialler.seen(|seen| seen.declares);
            let finals = || dialler.seen(|seen| seen.initial_finals.clone());
            sim.turns_until("the taken face to be told the subscriber", || told() >= 1);
            sim.turns_to_rest();
            let owed = remote == WhatAmI::Peer || push == InitialPushRemote::AnyRole;
            let owed_finals = if owed { vec![2] } else { Vec::new() };
            assert_eq!(
                finals(),
                owed_finals,
                "{what}: the Final follows the subscriber where the session pushes to its remote, \
                 and only there"
            );
            subscribe(&*listener, "j/2");
            sim.turns_until("the later subscriber", || told() == 2 + usize::from(owed));
            sim.turns_to_rest();
            assert_eq!(
                finals(),
                owed_finals,
                "{what}: a later declaration is followed by no second Final"
            );
            assert_eq!(
                told(),
                2 + usize::from(owed),
                "{what}: both subscribers, and the Final where it is owed"
            );
        }
    });
}

/// The rule a session's ABI states tells the dial role's link, the first place, the Final only
/// once the open has listened on a port, and tells every other peer link as the rule says: a rule
/// that tells no link tells none even past a listener, zenoh's tells every link before and after,
/// and zenoh-pico's tells all but the first place until a port was listened on, then every link.
/// An open that listened on no port leaves each rule as it was, and the default is the rule that
/// tells none. Turned red by `owes` reading the place under another rule than zenoh-pico's, or
/// by `past_a_listener` moving a rule that tells no link or one past no listener.
#[cfg(all(feature = "listen", wz_initial_final))]
#[test]
fn the_initial_final_rule_spares_the_first_place_only_until_a_port_was_listened_on() {
    use crate::InitialFinal;
    let cases = [
        (InitialFinal::NO_LINK, [false, false], [false, false]),
        (InitialFinal::EVERY_PEER_LINK, [true, true], [true, true]),
        (
            InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
            [false, true],
            [true, true],
        ),
    ];
    for (rule, before, past) in cases {
        assert_eq!(
            [rule.owes(0), rule.owes(1)],
            before,
            "{rule:?}: the first place and the next, no port listened on"
        );
        let mut unsettled = rule;
        unsettled.past_a_listener(false);
        assert_eq!(
            unsettled, rule,
            "{rule:?}: an open that listened on no port"
        );
        let mut settled = rule;
        settled.past_a_listener(true);
        assert_eq!(
            [settled.owes(0), settled.owes(1)],
            past,
            "{rule:?}: the first place and the next, past a port listened on"
        );
    }
    let mut none = InitialFinal::NO_LINK;
    none.past_a_listener(true);
    assert_eq!(
        none,
        InitialFinal::NO_LINK,
        "a rule that tells no link past a port listened on"
    );
    assert_eq!(
        InitialFinal::default(),
        InitialFinal::NO_LINK,
        "a config that states no rule tells no link"
    );
}

/// What a peer stand-in that a peer session dials is told over that link, under the rule `rule`
/// and the wire `dialect`, the session given what `given` writes into its config (a port to
/// listen on, and the node of the world that holds that port where it is to be refused, kept
/// through the session's life) and read by `opened` once open: how many `DeclareFinal`s of the
/// initial interest, and how many declarations in all, once a subscriber declared after the link
/// came up was told and the world rests, under `seed`.
#[cfg(wz_initial_final)]
fn finals_over_a_dialled_link(
    seed: u64,
    rule: crate::InitialFinal,
    dialect: wz_session_core::wire_dialect::WireDialect,
    given: impl FnOnce(&super::sim::Sim, &mut crate::tests::Stated) -> Option<super::sim::StandIn>,
    opened: impl FnOnce(&super::sim::HandedSession),
) -> (usize, usize) {
    use super::sim::{Sim, SESSION_HOST, STAND_IN_AT};
    use super::{client_config, config_zid};

    let sim = Sim::new(seed);
    let remote =
        sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    let mut config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            initial_final: rule,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa6),
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")])
        .spoken_in(dialect);
    let _holder = given(&sim, &mut config);
    let session = sim.open_handed(SESSION_HOST, config);
    opened(&session);
    sim.turns_until("the session to hold the peer's face", || {
        session.faces_up() == 1
    });
    subscribe(&*session, "f/1");
    sim.turns_until("the peer to be told the subscriber", || {
        remote.seen(|seen| seen.subscribers.len()) == 1
    });
    sim.turns_to_rest();
    remote.seen(|seen| (seen.initial_finals.len(), seen.declares))
}

/// A peer that dials a peer and listens on no port tells the link the Final of the initial
/// interest as the rule of its API says: zenoh's peer tells every link, zenoh-pico's every link
/// but its first transport, which is the dial role's link of a session that listens on nothing,
/// and which zenoh-pico opens with no push (`vendor/zenoh-pico/src/transport/manager.c` @
/// `ret = _z_transport_peer_unicast_add(&zt->_transport._unicast, &tp_param, *_z_link_get_socket(zl),`).
/// The CONTROL is zenoh's dialled link, told the subscriber and one Final. The sessions turn in
/// the simulated world, so each absence is read once the world rests, under each seed. Turned red
/// by a zenoh-pico first transport told the Final (`InitialFinal::owes` read without the place).
#[cfg(wz_initial_final)]
#[test]
fn a_pico_peer_tells_its_first_transport_no_initial_final() {
    use crate::InitialFinal;
    use wz_session_core::wire_dialect::WireDialect;

    let cases = [
        (
            "a pico peer over the link it dialled with no port to listen on",
            InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
            WireDialect::Pico,
            false,
        ),
        (
            "CONTROL: a zenoh peer over the link it dialled with no port to listen on",
            InitialFinal::EVERY_PEER_LINK,
            WireDialect::Zenoh,
            true,
        ),
    ];
    super::sim::each_seed(|seed| {
        for (what, rule, dialect, owed) in cases {
            let (finals, declares) =
                finals_over_a_dialled_link(seed, rule, dialect, |_, _| None, |_| {});
            assert_eq!(
                finals,
                usize::from(owed),
                "{what}: a Final where the rule tells the link one, and only there"
            );
            assert_eq!(
                declares,
                1 + usize::from(owed),
                "{what}: the subscriber, and the Final where it is owed"
            );
        }
    });
}

/// The open settles zenoh-pico's first transport by the ports it listened on, as zenoh-pico opens
/// a listener it is given before its connect locators and takes it as its first transport when it
/// opened (`vendor/zenoh-pico/src/net/session.c` @ `// First, try to open the optional listen locator.`):
/// a link a pico peer dials beside a port it listens on is a peer zenoh-pico adds beside its
/// listener, which it pushes to and tells the Final (`vendor/zenoh-pico/src/transport/manager.c` @
/// `(void)_z_interest_push_declarations_to_peer(`); a port it was given and could not listen on
/// leaves the dial its first transport, told none, as zenoh-pico's open goes on to its connect
/// locators past a listener it could not open (`vendor/zenoh-pico/src/net/session.c` @
/// `if (listen_exit_on_failure) {`). The CONTROLs are the port listened on, read back from the
/// session, the refused one held by another node of the world and read back as none, and the
/// dialled link beside a port it listens on, told the subscriber and one Final. Turned red by a
/// port listened on that does not settle the rule (`past_a_listener` in `LinkPlan::rest_or_require`),
/// or by a port given and refused read as one listened on.
#[cfg(all(feature = "listen", wz_initial_final))]
#[test]
fn a_pico_peer_settles_its_first_transport_by_the_ports_its_open_listened_on() {
    use crate::{InitialFinal, OpenPersistence, OpenRetry};
    use std::net::SocketAddr;
    use wz_session_core::wire_dialect::WireDialect;

    use super::sim::SESSION_HOST;

    /// The port the session is given.
    const PORT_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

    let cases = [
        (
            "CONTROL: a pico peer over the link it dialled beside a port it listens on",
            false,
            true,
        ),
        (
            "a pico peer over the link it dialled beside a port it could not listen on",
            true,
            false,
        ),
    ];
    super::sim::each_seed(|seed| {
        for (what, refused, owed) in cases {
            let (finals, declares) = finals_over_a_dialled_link(
                seed,
                InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
                WireDialect::Pico,
                |sim, config| {
                    config.set_listen(vec![format!("tcp/{PORT_AT}")]);
                    config.persistence = OpenPersistence {
                        listen: OpenRetry::Once,
                        listen_required: false,
                        ..OpenPersistence::default()
                    };
                    refused.then(|| sim.tcp_stand_in(PORT_AT, 0xc9, CatchAll::None))
                },
                |session| {
                    assert_eq!(
                        crate::tests::listened(session).len(),
                        usize::from(!refused),
                        "CONTROL: {what}: the ports the open listened on"
                    );
                },
            );
            assert_eq!(
                finals,
                usize::from(owed),
                "{what}: a Final where the rule tells the link one, and only there"
            );
            assert_eq!(
                declares,
                1 + usize::from(owed),
                "{what}: the subscriber, and the Final where it is owed"
            );
        }
    });
}

/// A declaration made after the look that brought a new link up and before the replay's first
/// lap, the window an operation of another thread falls into once the read lets go of the
/// session's lock, is told to the new peer once, by the replay: the announce leaves alone a link
/// still owed its lap, which reads the declaration off the tables. The CONTROL is that the
/// declaration was made in that window. Turned red, in a build that reaches no pace, by an
/// announce that tells such a link at once rather than owing it (`Replays::announce`): the peer
/// hears it twice.
#[test]
fn a_declaration_made_before_the_first_lap_is_told_once() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let engine = sim.open(redialling(sim.config()));
        subscribe(&engine, "e/1");
        until(
            &sim,
            &engine,
            "the router to be told the subscriber",
            || told(&first) == 1,
        );
        lose(&sim, &engine, first);
        let made = Arc::new(AtomicBool::new(false));
        let session = EngineHold::downgrade(&engine);
        engine.takes.after_bring_up.set(Box::new({
            let made = made.clone();
            move || {
                if let Some(engine) = session.upgrade() {
                    subscribe(&engine, "e/2");
                    made.store(true, Ordering::SeqCst);
                }
            }
        }));
        let second = sim.stand_in(CatchAll::None);
        until(&sim, &engine, "the replay's lap", || told(&second) >= 2);
        pass(&sim, &engine, 300);
        assert!(
            made.load(Ordering::SeqCst),
            "CONTROL: the subscriber was made between the link coming up and the lap (seed \
             {seed:#x})"
        );
        assert_eq!(
            told(&second),
            2,
            "e/1 and e/2, each told once (seed {seed:#x})"
        );
        let mut ids = told_subscribers(&second);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(
            ids.len(),
            2,
            "two subscribers, neither told twice (seed {seed:#x})"
        );
    });
}

/// A put made as a link returns, between its coming up and its replay's first turn, as another
/// thread's or a callback's is, reaches the new peer after every token the session holds: a
/// subscriber that learns of a publisher by its token takes what came before the token as a live
/// value of a publisher it holds no history of, and asks for none. The other declarations, which a
/// pace may hold for seconds, hold the put back no longer than the token does. Where the link has no
/// room as it comes up, neither the token nor the put overtakes the other once it has some. The
/// CONTROLs are that the put was made in that window, and that a session with no token sends it
/// ahead of every declaration. Turned red by a link shown to the session's sends before the tokens
/// were told on it (`Session::sends_first_at`).
#[cfg(all(
    feature = "push",
    feature = "liveliness",
    wz_send_waits,
    not(wz_one_link),
    not(wz_told_at_once)
))]
#[test]
fn a_put_made_as_a_link_returns_goes_behind_the_tokens_the_session_holds() {
    use core::sync::atomic::Ordering;
    use std::sync::{atomic::AtomicBool, Arc};

    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    const LIVE: &str = "car/speed";
    let paces = [None, ReplayPacing::new(1, 300)];
    let paces = &paces[..1 + usize::from(ReplayPacing::REACHABLE)];
    let puts = [CongestionControl::Block, CongestionControl::Drop];
    let mut cases = Vec::new();
    for pacing in paces {
        for congestion in puts {
            for (token, room) in [(true, true), (true, false), (false, true)] {
                cases.push((*pacing, congestion, token, room));
            }
        }
    }
    each_seed(|seed| {
        for &(pacing, congestion, token, room) in &cases {
            let case = format!(
                "{congestion:?}, paced {}, token {token}, room {room}, seed {seed:#x}",
                pacing.is_some()
            );
            let sim = Sim::new(seed);
            let first = sim.stand_in(CatchAll::Held);
            let engine = sim.open(redialling(sim.config()));
            for key in ["e/1", "e/2", "e/3"] {
                subscribe(&engine, key);
            }
            if token {
                engine
                    .declare_entity_on_wire(
                        "car/speed/alive",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the session declares the token");
            }
            let held = 3 + usize::from(token);
            until(&sim, &engine, "the router to be told them all", || {
                first.seen(|seen| seen.entity_changes.len()) == held
            });
            lose(&sim, &engine, first);
            engine
                .set_replay_pacing(pacing)
                .expect("a build that reaches a pace takes one");
            let put = Arc::new(AtomicBool::new(false));
            let session = EngineHold::downgrade(&engine);
            engine.takes.after_bring_up.set(Box::new({
                let put = put.clone();
                move || {
                    if let Some(engine) = session.upgrade() {
                        if !room {
                            super::sim::room_gone(STAND_IN_AT);
                        }
                        let _ = engine.publish_on_wire_all(
                            LIVE,
                            &WireKey::literal(),
                            b"live",
                            &PublishOptions::put()
                                .with_locality(Locality::Remote)
                                .with_congestion_control(congestion),
                        );
                        put.store(true, Ordering::SeqCst);
                    }
                }
            }));
            let second = sim.stand_in(CatchAll::Held);
            until(&sim, &engine, "the put", || put.load(Ordering::SeqCst));
            sim.give_room(STAND_IN_AT);
            until(&sim, &engine, "the replay to end", || {
                second.seen(|seen| seen.entity_changes.len()) == held
            });
            sim.rest(&engine);
            let (told, heard) =
                second.seen(|seen| (seen.entity_changes.clone(), seen.samples.clone()));
            assert!(
                heard.len() <= 1 && (!room || heard == [(LIVE.to_owned(), b"live".to_vec())]),
                "{case}: the put arrived once where the link had room, {heard:?}"
            );
            let before = |kind: &str| {
                let told = told.iter().filter(|(told, _)| *told == kind);
                told.map(|(_, puts)| *puts).collect::<Vec<_>>()
            };
            let (subscribers, tokens) = (before("subscriber"), before("token"));
            assert_eq!(tokens, vec![0; usize::from(token)], "{case}: {told:?}");
            if !token {
                assert_eq!(subscribers, [1; 3], "CONTROL: {case}");
            } else if room && pacing.is_some() {
                assert_eq!(subscribers.last(), Some(&1), "{case}: {told:?}");
            }
        }
    });
}

/// A declaration and a retraction made while the session's link is lost fail nothing, and the next
/// link's lap tells what stands: the declaration once, and not the retraction, whose peer was never
/// told what it retracts. The CONTROL is the first router, told the first subscriber while its link
/// was up, through a hold that says a link is lent. Turned red by a change with nothing to send
/// that answers a refusal (the declaration then fails whole: `Replays::tell_owed`), or by a hold
/// that says no link is lent while one is (`FaceTx::lends_no_link`).
#[test]
fn changes_made_while_no_link_is_lent_fail_nothing_and_the_next_lap_tells_what_stands() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let engine = sim.open(redialling(sim.config()));
        let retracted = subscribe(&engine, "g/1");
        until(
            &sim,
            &engine,
            "the router to be told the subscriber",
            || told(&first) == 1,
        );
        let first_told = told_subscribers(&first);
        assert_eq!(
            engine.hold_lends_no_link(),
            Some(false),
            "CONTROL: a link is lent (seed {seed:#x})"
        );
        lose(&sim, &engine, first);
        subscribe(&engine, "g/2");
        engine.undeclare_entity(retracted);
        let second = sim.stand_in(CatchAll::None);
        until(&sim, &engine, "the lap of the new link", || {
            told(&second) >= 1
        });
        pass(&sim, &engine, 300);
        assert_eq!(told(&second), 1, "g/2 alone, once (seed {seed:#x})");
        let second_told = told_subscribers(&second);
        assert_eq!(
            second_told.len(),
            1,
            "one subscriber stands (seed {seed:#x})"
        );
        assert!(
            !first_told.contains(&second_told[0]),
            "the retracted subscriber is not told to the new peer (seed {seed:#x})"
        );
    });
}

/// A query a callback keeps on one link, whose link is lost and dialled again, is answered on no
/// link: its request id lives in the lost link's session, so its late reply is refused to its
/// program and its Final dropped, both counted, where a put follows its face onto the new link.
/// Turned red by an answer that follows the face to its new link, a drop that is not counted, or a
/// reply that went nowhere told as sent.
#[cfg(all(feature = "std", feature = "queryable"))]
#[test]
fn a_query_kept_across_a_redial_is_answered_on_no_link() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{QueryRow, QueryableSink};
    use wz_session_core::query_sink::ReplyError;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let engine = sim.open(redialling(sim.config()));
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        let session = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/stale/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    QueryableSink::shared(move |_query, row, _queryable| {
                        let engine = session.upgrade().expect("the session answering its query");
                        *slot.lock().unwrap() =
                            engine.keep_query(row).expect("room to keep the query");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        until(&sim, &engine, "the router to see the queryable", || {
            told(&first) >= 1
        });
        first.send(Command::Query(31, "demo/stale/a"));
        until(&sim, &engine, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        lose(&sim, &engine, first);
        let second = sim.stand_in(CatchAll::None);
        until(&sim, &engine, "the new link", || {
            !engine.peer_identities().is_empty()
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        let answered = engine.reply_query(
            held,
            "demo/stale/a",
            &(&wz_session_core::query_sink::AnswerParts::keyed("demo/stale/a", b"late")).into(),
            wz_session_core::query_sink::ReplyFrom::default(),
        );
        assert_eq!(
            answered,
            Err(ReplyError::NoRoom),
            "the late reply is told as one that went nowhere (seed {seed:#x})"
        );
        engine.release_query(held);
        pass(&sim, &engine, 200);
        assert!(
            second.seen(|s| s.answers.is_empty()),
            "the new link's peer never asked the query (seed {seed:#x})"
        );
        assert!(
            engine.queries_stale() >= 1,
            "the dropped answer is counted (seed {seed:#x})"
        );
    });
}

/// A turn of a paced replay is its face's alone: the peer is told a declaration, with no reach of the
/// face counted, no service of the session's bookkeeping and no look at the link's life. So is a
/// declaration told once the replay is done. CONTROLS: the peer is told each, each turn is counted
/// as one of the replay's, and the replay waits on a later turn after the first. Turned red by a
/// write of a turn that counts it as a move of the links (`Replays::tell_owed`), a ledger due by
/// the replay's next turn (`Timing::settle_ledger`), or a paced turn a look takes
/// (`Session::take_replay_turn`).
#[cfg(all(feature = "std", not(wz_told_at_once)))]
#[test]
fn a_paced_turn_is_its_faces_alone() {
    // A build that reaches no pace replays in one lap, and no turn waits on a time.
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let pace = ReplayPacing::new(1, 400);
        let (router, engine, _) = reconnected(&sim, &["t/1", "t/2", "t/3"], pace);
        // What the link's coming up left the bookkeeping is served before the turns are read.
        sim.rest(&engine);
        // From here a read's wait for the next turn spends the clock, as a host's does.
        sim.spend_idle_waits();
        let first = engine
            .next_replay_turn_ms()
            .expect("CONTROL: the replay waits on its next turn");
        let turns = || engine.takes.replay_holds.load(Ordering::SeqCst);
        let read = || (engine.link_moves(), engine.services(), engine.link_polls());
        let (told, made, before) = (told_subscribers(&router).len(), turns(), read());
        sim.reads_until(&engine, "CONTROL: the next turn", || {
            told_subscribers(&router).len() > told
        });
        assert_eq!(
            turns(),
            made + 1,
            "CONTROL: a turn of the replay (seed {seed:#x})"
        );
        assert!(
            engine
                .next_replay_turn_ms()
                .is_some_and(|next| next > first),
            "CONTROL: the turn after it is later (seed {seed:#x})"
        );
        assert_eq!(
            read(),
            before,
            "a turn moved, served or looked at more (seed {seed:#x})"
        );
        sim.reads_until(&engine, "the replay to finish", || {
            engine.declarations_synced()
        });
        assert_eq!(
            engine.next_replay_turn_ms(),
            None,
            "no turn is waited on (seed {seed:#x})"
        );
        assert_eq!(
            read(),
            before,
            "the last turn moved, served or looked (seed {seed:#x})"
        );
        sim.rest(&engine);
        let told = told_subscribers(&router).len();
        let moves = engine.link_moves();
        subscribe(&engine, "t/after");
        sim.reads_until(&engine, "CONTROL: the declaration to be told", || {
            told_subscribers(&router).len() > told
        });
        assert_eq!(
            engine.link_moves(),
            moves,
            "a change told as it is made (seed {seed:#x})"
        );
    });
}

/// The end of a transfer its link refused, owed by a face whose replay is done, is written by the
/// face's read and counted as no reach of the face. CONTROL: the peer is told it. Turned red by a
/// write that leaves it owed, or counts it (`Replays::tell_owed`).
#[cfg(all(feature = "std", not(wz_told_at_once), wz_initial_final))]
#[test]
fn an_end_owed_by_a_face_whose_replay_is_done_is_told_and_counts_no_reach() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = reconnected_peer(&sim, &["e/1", "e/2"], None);
        sim.rest(&engine);
        assert_eq!(
            told(&router),
            3,
            "CONTROL: the replay and its Final (seed {seed:#x})"
        );
        assert!(engine.declarations_synced(), "seed {seed:#x}");
        let moves = engine.link_moves();
        engine.owe_ends_again();
        sim.reads_until(&engine, "CONTROL: the end to be told", || {
            initial_finals(&router) == vec![3, 4]
        });
        assert_eq!(
            engine.link_moves(),
            moves,
            "the end counted a reach (seed {seed:#x})"
        );
    });
}

/// Each of a session's faces read for changes owed in one walk, and place by place, with every face
/// first marked owed or not, then a subscriber declared and told to `router`: the walk agrees with
/// the read of each place at each step, finds the router's face once every face is marked, and
/// finds no face owed once the write is done. The places the tables mark after the marked read and
/// after the write, and how many places the face table has.
#[cfg(all(feature = "std", not(wz_told_at_once)))]
fn owed_walk_round<L: CoopLinks + 'static>(
    sim: &Sim,
    engine: &Session<L, super::sim::SetClock>,
    router: &StandIn,
) -> (Vec<usize>, Vec<usize>, usize) {
    let (walked, each) = engine.owing_read_both_ways(false);
    assert_eq!(
        walked, each,
        "unmarked, the walk finds what each place finds"
    );
    let (walked, each) = engine.owing_read_both_ways(true);
    assert_eq!(walked, each, "marked, the walk finds what each place finds");
    assert_eq!(
        walked.len(),
        1,
        "CONTROL: the mark finds the router's face owed"
    );
    let (marked, places) = engine.marked_owed();
    subscribe(engine, "owed/walk");
    sim.rest(engine);
    assert_eq!(
        told_subscribers(router).len(),
        1,
        "the router is told the subscriber"
    );
    let (walked, each) = engine.owing_read_both_ways(false);
    assert_eq!(
        walked, each,
        "written, the walk finds what each place finds"
    );
    assert!(
        walked.is_empty(),
        "the write left no face owing: {walked:?}"
    );
    (marked, engine.marked_owed().0, places)
}

/// The faces owed changes of the declarations found in one walk of the faces are the faces each
/// read of one place finds owed, with nothing marked and with every face marked owed, and a
/// declaration made after the mark is told through that walk, which leaves no face owing and no
/// place marked. CONTROL: the mark finds the router's face owed. Turned red by a read of one
/// place that leaves out what the tables mark it owed (`owes_face` in `Replays::owes_changes`),
/// or by a write of the faces that reaches none of the faces the walk found
/// (`Replays::tell_owed_faces`).
#[cfg(all(feature = "std", not(wz_told_at_once)))]
#[test]
fn the_faces_owed_are_the_same_read_in_one_walk_or_place_by_place() {
    let sim = Sim::new(1);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let (_, written, _) = owed_walk_round(&sim, &engine, &router);
    assert_eq!(
        written,
        Vec::<usize>::new(),
        "the write took the face's mark"
    );
}

/// A listening session's table has places no face holds; once every face is marked owed, the walk
/// takes the mark of each of them and keeps the router's face's, which the write takes. CONTROL:
/// the table has a place no face holds. Turned red by a walk that leaves the mark of a place with
/// no face (`owes_nothing` in `Replays::owing_faces`).
#[cfg(all(feature = "std", feature = "listen", not(wz_told_at_once)))]
#[test]
fn a_walk_of_the_faces_owed_takes_the_marks_of_places_with_no_face() {
    use super::sim::SESSION_HOST;
    let sim = Sim::new(1);
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip(
        super::client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")])
            .listen(vec![format!("tcp/{SESSION_HOST}:7447")]),
    );
    let (marked, written, places) = owed_walk_round(&sim, &engine, &router);
    assert!(
        places > 1,
        "CONTROL: the table has a place no face holds ({places} places)"
    );
    assert_eq!(
        marked.len(),
        1,
        "the walk kept the router's face's mark alone: {marked:?}"
    );
    assert_eq!(
        written,
        Vec::<usize>::new(),
        "the write took the face's mark"
    );
}

/// The Interest the envelope of each subscriber declaration `router` was told names (`None` for
/// none), in the order they arrived.
#[cfg(wz_initial_final)]
fn subscriber_envelopes(router: &StandIn) -> Vec<Option<u64>> {
    router.seen(|seen| seen.subscriber_envelopes.clone())
}

/// The id and suffix each subscriber declaration `router` was told names its key by.
fn subscriber_names(router: &StandIn) -> Vec<(u16, Option<String>)> {
    router.seen(|seen| seen.subscriber_names.clone())
}

/// A subscriber declared as zenoh-pico declares one (`entity-key-declaration` `zenoh-pico`,
/// `wz_session_core::session_tables::own_key::EntityKeyDeclaration::rule`): its own declaration
/// covers its key's non-wild prefix, and it is announced on the key the program handed, as
/// zenoh-pico announces it (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(keyexpr, _Z_RC_IN_VAL(zn));`). Told
/// again to a peer whose link came up, it is named by its own declaration, as zenoh-pico's push
/// names a subscription (`vendor/zenoh-pico/src/session/interest.c` @
/// `_z_declared_keyexpr_alias_to_wire(&_Z_RC_IN_VAL(sub)->_key, zn)`): the declaration's id, and
/// the rest of the key past it, none where the declaration covers it whole. The CONTROL is the
/// first link, told each as it was made, by the key whole. Turned red by a replay that names an
/// entity as its declaration announced it (`EntityKey::told_by` reading the row's prefix when
/// told again).
#[test]
fn a_replay_names_a_subscriber_by_its_own_declaration() {
    use wz_session_core::session_tables::{own_key::RowAsk, ListenerAsk};
    let keys = ["m/1", "m/*/x"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let engine = sim.open(redialling(sim.config()));
        for key in keys {
            let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
            engine
                .declare_row(
                    key,
                    super::own_key(wz_capi_port::OwnPrefix::NonWild, None),
                    wz_session_core::link_restriction::EntityLinks::ANY,
                    RowAsk::Listener(&mut Some(ListenerAsk::subscriber(Locality::Any, sink))),
                )
                .expect("a session with ids left declares");
        }
        until(
            &sim,
            &engine,
            "the first router to hear every subscriber",
            || told_subscribers(&first).len() == keys.len(),
        );
        assert_eq!(
            subscriber_names(&first),
            [(0, Some("m/1".to_owned())), (0, Some("m/*/x".to_owned()))],
            "CONTROL: announced on the key the program handed, whole (seed {seed:#x})"
        );
        let own = |text: &str| {
            engine
                .keyexpr_declarations()
                .into_iter()
                .find(|(_, declared)| declared == text)
                .map(|(id, _)| id)
                .expect("the subscriber's own declaration")
        };
        let (whole, prefix) = (own("m/1"), own("m"));
        lose(&sim, &engine, first);
        let second = sim.stand_in(CatchAll::None);
        until(&sim, &engine, "the replay of every subscriber", || {
            told_subscribers(&second).len() == keys.len()
        });
        assert_eq!(
            subscriber_names(&second),
            [(whole, None), (prefix, Some("/*/x".to_owned()))],
            "told again by each one's own declaration (seed {seed:#x})"
        );
    });
}

/// A session of role `role` under `initial-push-interest-id` `value` and `initial-push-remote`
/// `push`, whose rule ends every peer link's push with the Final, holding `keys` as subscribers,
/// whose link to a stand-in of role `remote` is lost and dialled again: the new stand-in and the
/// session, once the new link's replay has told it every subscriber.
#[cfg(wz_initial_final)]
fn replayed_under(
    sim: &Sim,
    role: WhatAmI,
    remote: WhatAmI,
    value: wz_session_core::policy::InitialPushInterestId,
    push: wz_session_core::policy::InitialPushRemote,
    keys: &[&str],
) -> (StandIn, EngineHold<SimEngine>) {
    let first = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, remote, CatchAll::None);
    let opening = redialling(sim.config()).with(|config| CoopConfig {
        whatami: role,
        initial_final: crate::InitialFinal::EVERY_PEER_LINK,
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&opening);
    policy
        .select_initial_push_interest_id(value)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
        .select_initial_push_remote(push)
        .expect("policy-selection keeps every value in the test build's domain");
    let engine = sim.open_under(opening, policy);
    for key in keys {
        subscribe(&engine, key);
    }
    until(
        sim,
        &engine,
        "the first stand-in to hear every subscriber",
        || told_subscribers(&first).len() == keys.len(),
    );
    lose(sim, &engine, first);
    let second = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, remote, CatchAll::None);
    until(sim, &engine, "the replay of every subscriber", || {
        told_subscribers(&second).len() == keys.len()
    });
    (second, engine)
}

/// The push a new link's replay makes names the initial interest's id in the envelope of each
/// declaration only to a remote the session pushes to, and only under `initial-push-interest-id`
/// `zero`, zenoh-pico's own value; under `none`, zenoh's, it names none. Under zenoh's
/// `initial-push-remote` a peer pushes to the peer it meets as the peer hat's alone, so a peer
/// meeting a router names none under either id value, as a router refuses a token with an interest
/// id from a node south of it; under zenoh-pico's it pushes to the router too, with the id
/// zenoh-pico writes. A client pushes to none, and a subscriber declared after the push names none
/// anywhere. The CONTROL is the Final, which ends each push and only a push. Turned red by a replay
/// whose declarations are sent as they are made (`Replay::push_id` naming none while the link owes
/// the Final), an envelope rule that marks another face or value
/// (`wz_session_core::extbound::declaration_interest`), or a push that reads the remote's role
/// otherwise than `InitialPushRemote::pushes_to`.
#[cfg(wz_initial_final)]
#[test]
fn the_push_to_a_peer_names_the_initial_interest_only_under_zero() {
    use wz_session_core::extbound::INITIAL_INTEREST_ID;
    use wz_session_core::policy::{InitialPushInterestId, InitialPushRemote};
    let meetings = [
        ("a peer meeting a peer", WhatAmI::Peer, WhatAmI::Peer),
        ("a peer meeting a router", WhatAmI::Peer, WhatAmI::Router),
        (
            "a client meeting a router",
            WhatAmI::Client,
            WhatAmI::Router,
        ),
    ];
    let pushes = [
        InitialPushRemote::NorthBoundPeer,
        InitialPushRemote::AnyRole,
    ];
    let values = [InitialPushInterestId::None, InitialPushInterestId::Zero];
    let cases: Vec<_> = meetings
        .into_iter()
        .flat_map(|meeting| pushes.map(|push| (meeting, push)))
        .flat_map(|(meeting, push)| values.map(|value| (meeting, push, value)))
        .collect();
    each_seed(|seed| {
        for &((what, role, remote), push, value) in &cases {
            let sim = Sim::new(seed);
            let (router, engine) = replayed_under(&sim, role, remote, value, push, &["m/1", "m/2"]);
            let pushed = role == WhatAmI::Peer
                && (remote == WhatAmI::Peer || push == InitialPushRemote::AnyRole);
            pass(&sim, &engine, 100);
            let marked =
                (pushed && value == InitialPushInterestId::Zero).then_some(INITIAL_INTEREST_ID);
            let case = format!("{what} under {push:?} and {value:?} (seed {seed:#x})");
            assert_eq!(
                subscriber_envelopes(&router),
                vec![marked; 2],
                "{case}: the push"
            );
            assert_eq!(
                initial_finals(&router).len(),
                usize::from(pushed),
                "CONTROL: {case}: the Final ends a push alone"
            );
            subscribe(&engine, "m/3");
            sim.rest(&engine);
            assert_eq!(
                subscriber_envelopes(&router).get(2).copied(),
                Some(None),
                "{case}: a subscriber declared after the push names no interest"
            );
        }
    });
}
