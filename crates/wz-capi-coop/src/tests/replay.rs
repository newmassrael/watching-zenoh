//! The declarations of a link told in turns (`declaration-sync-pacing`): a paced replay
//! sends a burst a turn and waits the interval between turns, a declaration made while it goes on
//! is told once, in its turn, a retraction is sent only if the peer was told of the entry, a
//! replay is not resumed on another link, and an unpaced one is a single turn. Both forms tell a
//! new peer the same declarations in the same order, in a build of either domain of the policy.
//! A replay to a peer the session meets as the peer hat's two north-bound peers ends, when the
//! config says so, with the `DeclareFinal` of the initial interest, once and after the last turn,
//! in a build that answers Interests (`interest-answer`); a build that answers none sends it to
//! no face.

use crate::EngineHold;
use std::time::{Duration, Instant};

use wz_capi_port::{EntityRow, PeerLists, SessionApi, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{config, open_with, router_port, until, CatchAll, Command, Engine, Router, ROUTER_ZID};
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
fn told(router: &Router) -> usize {
    router.seen(|seen| seen.declares)
}

/// The ids of the subscribers `router` was declared, in the order the declarations arrived.
fn told_subscribers(router: &Router) -> Vec<u64> {
    router.seen(|seen| seen.subscribers.clone())
}

/// A session that holds `keys` as subscribers, whose link is lost and dialled again with the
/// declarations paced as `pacing` says: the new router, the session, and the subscribers' ids, as
/// soon as the new link is established and its first turn is sent.
fn reconnected(
    keys: &[&str],
    pacing: Option<ReplayPacing>,
) -> (Router, EngineHold<Engine>, Vec<EntityRow>) {
    let (router, engine, ids, _) = reconnected_after(keys, pacing);
    (router, engine, ids)
}

/// [`reconnected`], and the ids of the subscribers the first router was declared as the session
/// made them, in the order it made them.
fn reconnected_after(
    keys: &[&str],
    pacing: Option<ReplayPacing>,
) -> (Router, EngineHold<Engine>, Vec<EntityRow>, Vec<u64>) {
    let first = Router::start(CatchAll::None);
    let port = first.port;
    let engine = open_with(config(&first).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    let ids: Vec<EntityRow> = keys.iter().map(|key| subscribe(&engine, key)).collect();
    until(&engine, "the router to be told every subscriber", || {
        told(&first) == keys.len()
    });
    let live = told_subscribers(&first);
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    engine
        .set_replay_pacing(pacing)
        .expect("a test states a pace only where the build reaches one");
    let second = Router::start_on(port, CatchAll::None);
    until(&engine, "the first turn of the replay", || {
        told(&second) >= 1
    });
    (second, engine, ids, live)
}

/// Step `engine` for `span`, so what the router is going to be told by then has been sent.
fn step_for(engine: &Engine, span: Duration) {
    let until = Instant::now() + span;
    while Instant::now() < until {
        let _ = SessionDrive::read(engine, false);
    }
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
    let pace = ReplayPacing::new(2, interval_ms);
    let (router, engine, _) = reconnected(&["a/1", "a/2", "a/3", "a/4", "a/5"], pace);
    let first_seen = Instant::now();
    assert!(
        told(&router) <= 2,
        "the first turn is a burst of two, not the five the session holds"
    );
    assert!(
        !engine.declarations_synced(),
        "three declarations are still owed"
    );
    // Well inside the first interval nothing more has gone out.
    step_for(&engine, Duration::from_millis(interval_ms / 2));
    assert_eq!(told(&router), 2, "the second turn is an interval away");
    until(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    // Three turns are two intervals long; the first turn was sent before the router was seen to
    // hold it, so the span measured from there is shorter by that detection, which is a
    // fraction of an interval. One interval would be two turns and none would be an unpaced one.
    assert!(
        first_seen.elapsed() >= Duration::from_millis(interval_ms + interval_ms / 2),
        "three turns take two intervals, took {:?}",
        first_seen.elapsed()
    );
    until(&engine, "every declaration to arrive", || {
        told(&router) == 5
    });
    step_for(&engine, Duration::from_millis(interval_ms));
    assert_eq!(told(&router), 5, "each was told once");
}

/// A declaration made while the replay goes on is told once, in its turn: it is stored behind the
/// cursor and the replay reaches it, so it is not sent at once and not sent twice.
#[test]
fn a_declaration_made_during_the_replay_is_told_once_in_its_turn() {
    // A build that reaches no pace replays in one lap whatever is stated.
    if !ReplayPacing::REACHABLE {
        return;
    }
    let pace = ReplayPacing::new(1, 300);
    let (router, engine, _) = reconnected(&["b/1", "b/2", "b/3"], pace);
    assert_eq!(told(&router), 1, "one declaration a turn");
    subscribe(&engine, "b/4");
    step_for(&engine, Duration::from_millis(100));
    assert_eq!(
        told(&router),
        1,
        "the new subscriber waits for its turn behind the ones not yet told"
    );
    until(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    until(&engine, "every declaration to arrive", || {
        told(&router) == 4
    });
    step_for(&engine, Duration::from_millis(600));
    assert_eq!(told(&router), 4, "three held and one made, each told once");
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
    let pace = ReplayPacing::new(1, 300);
    let (router, engine, ids) = reconnected(&["c/1", "c/2", "c/3", "c/4"], pace);
    assert_eq!(told(&router), 1, "only c/1 was told");
    // The one the peer was told of: its retraction goes out at once.
    engine.undeclare_entity(ids[0]);
    until(&engine, "the retraction of the told subscriber", || {
        told(&router) == 2
    });
    // The one the replay has not reached: nothing is sent, now or later.
    engine.undeclare_entity(ids[3]);
    until(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    step_for(&engine, Duration::from_millis(600));
    assert_eq!(
        told(&router),
        4,
        "c/1 and its retraction, then c/2 and c/3; c/4 was never told, so is not retracted"
    );
}

/// A replay is not resumed on another link: one cut short by a lost link begins again from the
/// first entry on the next, whose peer holds nothing.
#[test]
fn a_replay_cut_short_by_a_lost_link_begins_again_on_the_next() {
    // A build that reaches no pace replays in one lap whatever is stated.
    if !ReplayPacing::REACHABLE {
        return;
    }
    let pace = ReplayPacing::new(1, 500);
    let (router, engine, _) = reconnected(&["d/1", "d/2", "d/3"], pace);
    let port = router.port;
    assert_eq!(told(&router), 1);
    router.send(Command::Close);
    drop(router);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    assert!(
        engine.declarations_synced(),
        "a session with no link established owes nothing yet"
    );
    let next = Router::start_on(port, CatchAll::None);
    until(&engine, "the first turn on the new link", || {
        told(&next) >= 1
    });
    until(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    until(&engine, "every declaration to reach the new peer", || {
        told(&next) == 3
    });
    step_for(&engine, Duration::from_millis(600));
    assert_eq!(told(&next), 3, "the new peer was told all three, once");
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
    let router = Router::start(CatchAll::None);
    let engine = Engine::open_stated_under(
        super::host_links(super::LOOPBACK, super::host::TcpDial::DEFAULT).waited_by_owner(),
        super::host::Clock,
        super::host::Entropy,
        config(&router),
        handed,
    )
    .expect("the session opens");
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let (pacing, held) = engine.policy_in_force().expect("the session is open");
    assert_eq!(held, handed);
    assert_eq!(pacing, ReplayPacing::of_snapshot(&handed, &limits));
    assert_ne!(pacing, ReplayPacing::of_snapshot(&build, &limits));
    SessionDrive::close(&*engine);

    // Control: the open that resolves its own snapshot holds the build's and its pace.
    let second = Router::start(CatchAll::None);
    let own = open_with(config(&second));
    let (pacing, held) = own.policy_in_force().expect("the session is open");
    assert_eq!(held, build);
    assert_eq!(pacing, ReplayPacing::of_snapshot(&build, &limits));
    SessionDrive::close(&*own);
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
    let router = Router::start(CatchAll::None);
    let engine = Engine::open_stated_under(
        super::host_links(super::LOOPBACK, super::host::TcpDial::DEFAULT).waited_by_owner(),
        super::host::Clock,
        super::host::Entropy,
        config(&router).under(limits),
        paced,
    )
    .expect("the session opens");
    let (pacing, _) = engine.policy_in_force().expect("the session is open");
    assert_eq!(pacing.map(|pace| pace.burst()), Some(3));
    SessionDrive::close(&*engine);
}

/// Without a pace the replay is one turn: everything the session holds goes out when the link
/// comes up, and the session is synced at once.
#[test]
fn an_unpaced_replay_is_one_turn() {
    let (router, engine, _) = reconnected(&["e/1", "e/2", "e/3", "e/4"], None);
    until(&engine, "every declaration to arrive", || {
        told(&router) == 4
    });
    assert!(engine.declarations_synced());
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
    for pacing in forms {
        let (router, engine, ids, live) = reconnected_after(&keys, pacing);
        assert_eq!(
            live.len(),
            keys.len(),
            "{pacing:?}: the first peer was told each"
        );
        until(&engine, "the replay to finish", || {
            engine.declarations_synced() && told(&router) == keys.len()
        });
        assert_eq!(
            told_subscribers(&router),
            live,
            "{pacing:?}: the new peer is told what the first was, in its order"
        );
        let held: Vec<u64> = ids
            .iter()
            .map(|&id| u64::from(engine.entity_id_of(id).expect("the subscriber stands")))
            .collect();
        assert_eq!(live, held, "{pacing:?}: the order the session made them in");
        SessionDrive::close(&*engine);
    }
}

/// The replay to a new peer tells a key expression declaration before a subscriber that names it,
/// though the session made another subscriber before that declaration: what a kind depends on is
/// told first (`engine/replay.rs`'s order), as zenoh-pico's push to a new peer sends its resources
/// before its subscribers. Turned red by a replay that tells the entities before the key
/// expressions, which names the subscriber by an id its new peer does not hold yet.
#[test]
fn the_replay_tells_a_key_expression_before_the_subscriber_that_names_it() {
    let first = Router::start(CatchAll::None);
    let port = first.port;
    let engine = open_with(config(&first).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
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
        &engine,
        "the router to be told the three declarations",
        || told(&first) == 3,
    );
    assert_eq!(
        first.seen(|seen| seen.declared_kinds.clone()),
        ["subscriber", "keyexpr", "subscriber"],
        "CONTROL: the live link is told each as the session makes it"
    );
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    let second = Router::start_on(port, CatchAll::None);
    until(&engine, "the replay to finish", || {
        engine.declarations_synced() && told(&second) == 3
    });
    assert_eq!(
        second.seen(|seen| seen.declared_kinds.clone()),
        ["keyexpr", "subscriber", "subscriber"],
        "the key expression is told before every subscriber"
    );
    engine.undeclare_entity(named);
    engine.undeclare_entity(literal);
    hold.release(&*engine);
    SessionDrive::close(&*engine);
}

/// A session that holds three key expression declarations, whose link is lost and dialled again
/// with its replay paced at one declaration a turn and `interval_ms` between turns, opened under
/// the build's own resolution of its policies as `select` changes it: the new router, the
/// session, the holds, and the id and key of the last declaration, which the replay has not told
/// the new link yet, as soon as its first turn arrived.
#[cfg(feature = "push")]
struct Owing {
    router: Router,
    engine: EngineHold<Engine>,
    holds: Vec<wz_capi_port::KeyHold>,
    id: wz_session_core::wire_id::ExprId,
    key: &'static str,
}

#[cfg(feature = "push")]
impl Owing {
    fn on_a_new_link(
        interval_ms: u64,
        select: fn(&mut wz_session_core::policy::SessionPolicy),
    ) -> Self {
        let first = Router::start(CatchAll::None);
        let port = first.port;
        let config = config(&first).with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        });
        let mut policy = crate::engine::resolve_policy(&config);
        select(&mut policy);
        let engine = super::open_with_under(config, policy);
        let keys = ["owed/a", "owed/b", "owed/c"];
        let holds: Vec<_> = keys
            .iter()
            .map(|key| {
                engine
                    .acquire_keyexpr(key)
                    .expect("room for a key expression declaration")
            })
            .collect();
        until(&engine, "the router to be told every declaration", || {
            first.seen(|seen| seen.keyexprs.len()) == keys.len()
        });
        first.send(Command::Close);
        drop(first);
        until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        engine
            .set_replay_pacing(ReplayPacing::new(1, interval_ms))
            .expect("a build that reaches a pace takes one");
        let router = Router::start_on(port, CatchAll::None);
        until(&engine, "the first turn of the replay", || {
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

    /// The Pushes that named an id the router had not been told when they arrived.
    fn undeclared(&self) -> Vec<wz_session_core::wire_id::ExprId> {
        self.router.seen(|seen| seen.undeclared_pushes.clone())
    }

    fn close(self) {
        for hold in self.holds {
            hold.release(&*self.engine);
        }
        SessionDrive::close(&*self.engine);
    }
}

/// A blocking put that names a key expression declaration a new link was not told yet names its
/// key whole and waits for no turn of the replay: a paced replay tells one declaration a turn, and
/// the put on the last one's id, made while the replay owes it, reaches the router with the whole
/// key, so the router never reads a Push by an id it does not hold, as zenoh names a put on each
/// face by the declaration that face holds (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `.unwrap_or_else(|| [&self.expr, suffix].concat().into())`). A put named by the id there would
/// show a wait for the declaration. CONTROL: the router had not been told the declaration when the
/// put was made. Turned red by a put named by a declaration a face was not told
/// (`Replays::names_everywhere` not asked by a form's put), or by one that waits for it.
#[cfg(feature = "push")]
#[test]
fn a_put_on_a_new_link_not_told_its_declaration_names_its_key_whole() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    // A build that reaches no pace tells every declaration in its first turn.
    if !ReplayPacing::REACHABLE {
        return;
    }
    let owing = Owing::on_a_new_link(300, |_| {});
    owing
        .put(PublishOptions::put().with_congestion_control(CongestionControl::Block))
        .expect("a put the link carries");
    until(&owing.engine, "the router to receive the put", || {
        owing.router.seen(|seen| seen.pushes) == 1
    });
    assert_eq!(
        owing.undeclared(),
        [] as [wz_session_core::wire_id::ExprId; 0],
        "the put named a declaration the link was not told yet"
    );
    assert_eq!(
        owing.router.seen(|seen| seen.push_keys.clone()),
        [(0, Some(owing.key.to_owned()))],
        "the put names its key whole while the link was not told the declaration"
    );
    owing.close();
}

/// A blocking put sent by each of the ways that pass the faces apart from a plain put's, an
/// admission retry, the all-or-none form under a retry and a set of nodes, names its key whole on
/// a new link not told the declaration, as a plain put does
/// (`a_put_on_a_new_link_not_told_its_declaration_names_its_key_whole`): the router receives
/// it once, with the whole key. CONTROL: each way's declaration was owed when its put was made.
/// Turned red by a way whose leg names a declaration a face was not told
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
        let zid = super::config_zid(super::ROUTER_ZID).expect("the router's id");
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
    for (way, options, select) in ways {
        let owing = Owing::on_a_new_link(300, select);
        let answer = owing.put(options);
        assert_eq!(answer.map(drop), Ok(()), "{way}: the put was sent");
        until(&owing.engine, "the router to receive the put", || {
            owing.router.seen(|seen| seen.pushes) == 1
        });
        assert_eq!(
            owing.undeclared(),
            [] as [wz_session_core::wire_id::ExprId; 0],
            "{way}: the put named a declaration the link was not told yet"
        );
        assert_eq!(
            owing.router.seen(|seen| seen.push_keys.clone()),
            [(0, Some(owing.key.to_owned()))],
            "{way}: the put names its key whole"
        );
        owing.close();
    }
}

/// A droppable put made while a new link does not hold the declaration it names yet goes on that
/// link at once, its key named whole, as a blocking put does
/// (`a_put_on_a_new_link_not_told_its_declaration_names_its_key_whole`): the caller is answered
/// well inside the interval before the replay's next turn, and the router receives the put. CONTROL:
/// the declaration was owed when the put was made. Turned red by a droppable put that waits for the
/// declaration, which a replay paced over seconds would hold for each of its turns, or by one
/// dropped for want of it.
#[cfg(feature = "push")]
#[test]
fn a_droppable_put_on_a_new_link_not_told_its_declaration_goes_whole_at_once() {
    use std::time::{Duration, Instant};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    if !ReplayPacing::REACHABLE {
        return;
    }
    let interval_ms = 1_000;
    let owing = Owing::on_a_new_link(interval_ms, |_| {});
    let started = Instant::now();
    let answer = owing.put(PublishOptions::put().with_congestion_control(CongestionControl::Drop));
    let took = started.elapsed();
    assert_eq!(
        answer.map(drop),
        Ok(()),
        "a drop of a droppable put is no failure"
    );
    assert!(
        took < Duration::from_millis(interval_ms / 2),
        "the put waited {took:?} for a declaration it does not wait for"
    );
    step_for(&owing.engine, Duration::from_millis(100));
    assert_eq!(
        owing.router.seen(|seen| seen.push_keys.clone()),
        [(0, Some(owing.key.to_owned()))],
        "what the link was sent"
    );
    assert_eq!(
        owing.undeclared(),
        [] as [wz_session_core::wire_id::ExprId; 0],
        "no Push named an id the link does not hold"
    );
    owing.close();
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
    let router = Router::start(CatchAll::None);
    let engine = open_with(config(&router));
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
    SessionDrive::close(&*engine);
}

/// The places among the declarations `router` was told of each `DeclareFinal` of the initial
/// interest, in the order they arrived.
fn initial_finals(router: &Router) -> Vec<usize> {
    router.seen(|seen| seen.initial_finals.clone())
}

/// A stand-in on `port` that announces itself a peer, which a peer session meets as the peer hat's
/// two north-bound peers.
fn peer_on(port: u16) -> Router {
    Router::start_announcing(port, ROUTER_ZID, WhatAmI::Peer, CatchAll::None)
}

/// A peer session's config for `router` that ends a new face's replay with the Final of the
/// initial interest where `ends_with_final` says, over every peer link as zenoh's peer does.
fn peer_config(router: &Router, ends_with_final: bool) -> crate::tests::Stated {
    config(router).with(|config| CoopConfig {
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
fn reconnected_peer(keys: &[&str], pacing: Option<ReplayPacing>) -> (Router, EngineHold<Engine>) {
    let first = peer_on(router_port());
    let port = first.port;
    let engine = open_with(peer_config(&first, true).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    for key in keys {
        subscribe(&engine, key);
    }
    until(
        &engine,
        "the first peer to be told every subscriber and the Final",
        || told(&first) == keys.len() + 1,
    );
    assert_eq!(
        initial_finals(&first).len(),
        1,
        "the first peer was sent one Final"
    );
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    engine
        .set_replay_pacing(pacing)
        .expect("a test states a pace only where the build reaches one");
    let second = peer_on(port);
    until(&engine, "the first turn of the replay", || {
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
    let (router, engine) = reconnected_peer(&["g/1", "g/2"], None);
    until(&engine, "the replay and its Final", || told(&router) == 3);
    step_for(&engine, Duration::from_millis(100));
    assert_eq!(
        initial_finals(&router),
        vec![3],
        "the Final follows both subscribers, once"
    );
    subscribe(&engine, "g/3");
    until(&engine, "the later subscriber", || told(&router) == 4);
    step_for(&engine, Duration::from_millis(100));
    assert_eq!(
        initial_finals(&router),
        vec![3],
        "a later declaration is followed by no second Final"
    );
    SessionDrive::close(&*engine);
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
    use crate::open_source::OpenSource;
    use wz_runtime_posix::host;
    use wz_session_core::policy::SessionPolicy;

    let router = peer_on(router_port());
    let config = peer_config(&router, true);
    let engine = config
        .open_with(|input| {
            Engine::assemble(
                super::host_links(super::LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                host::Clock,
                host::Entropy,
                input,
                SessionPolicy::defaults(),
                crate::OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
        })
        .expect("the session is assembled");
    let drive = Engine::into_drive(engine.clone());
    subscribe(&engine, "h/1");
    subscribe(&engine, "h/2");
    assert!(
        engine.peer_identities().is_empty(),
        "CONTROL: no link is up while the session is declared into"
    );
    drive
        .open_links(crate::OpenUntil::LinkUp)
        .expect("the links open");
    until(&engine, "the replay and its Final", || told(&router) == 3);
    step_for(&engine, Duration::from_millis(100));
    assert_eq!(
        initial_finals(&router),
        vec![3],
        "the Final follows both subscribers, once"
    );
    assert_eq!(
        told_subscribers(&router).len(),
        2,
        "each subscriber told once"
    );
    SessionDrive::close(&*engine);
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
    let (router, engine) = reconnected_peer(&["h/1", "h/2", "h/3"], ReplayPacing::new(1, 300));
    assert!(
        initial_finals(&router).is_empty(),
        "two turns are still owed"
    );
    until(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    until(&engine, "the Final", || told(&router) == 4);
    step_for(&engine, Duration::from_millis(400));
    assert_eq!(
        initial_finals(&router),
        vec![4],
        "the Final follows the last turn, once"
    );
    SessionDrive::close(&*engine);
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
    for (what, role, remote, rule, dialect, push) in cases {
        let router = Router::start_announcing(router_port(), ROUTER_ZID, remote, CatchAll::None);
        let opening = config(&router)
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
        let engine = super::open_with_under(opening, policy);
        subscribe(&engine, "i/1");
        until(&engine, "the subscriber", || told(&router) >= 1);
        step_for(&engine, Duration::from_millis(100));
        let owed = role == WhatAmI::Peer
            && rule == InitialFinal::EVERY_PEER_LINK
            && (remote == WhatAmI::Peer || push == InitialPushRemote::AnyRole);
        assert_eq!(
            initial_finals(&router).len(),
            usize::from(owed),
            "{what}: a Final only where the rule tells the link one and the session pushes to \
             its remote"
        );
        assert_eq!(
            told(&router),
            1 + usize::from(owed),
            "{what}: the subscriber, and the Final where it is owed"
        );
        SessionDrive::close(&*engine);
    }
}

/// A build that neither listens nor answers an Interest, a client that only dials, owes no face the
/// Final of the initial interest: a peer meeting a peer with the switch on is told its subscriber
/// and nothing after it. The CONTROL is the subscriber, which shows the replay ran over the link the
/// Final would have ended. Turned red by a Final sent from a build without `listen` and without
/// `interest-answer` (`start_link_replay` or the transfer's end compiled into it).
#[cfg(not(wz_initial_final))]
#[test]
fn a_build_that_answers_no_interest_sends_no_initial_final() {
    let router = peer_on(router_port());
    let engine = open_with(peer_config(&router, true));
    subscribe(&engine, "k/1");
    until(&engine, "the subscriber", || told(&router) >= 1);
    step_for(&engine, Duration::from_millis(100));
    assert_eq!(
        told_subscribers(&router).len(),
        1,
        "CONTROL: the replay told the subscriber"
    );
    assert!(
        initial_finals(&router).is_empty(),
        "no Final from a build that answers no Interest"
    );
    assert_eq!(told(&router), 1, "the subscriber alone");
    SessionDrive::close(&*engine);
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
                            zid: config_zid(0xa4),
                            initial_final: rule,
                            reply_keys: Default::default(),
                            ..config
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
#[cfg(feature = "listen")]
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
            zid: config_zid(0xa6),
            initial_final: rule,
            ..config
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
#[cfg(feature = "listen")]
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

    let first = Router::start(CatchAll::None);
    let port = first.port;
    let engine = open_with(config(&first).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    subscribe(&engine, "e/1");
    until(&engine, "the router to be told the subscriber", || {
        told(&first) == 1
    });
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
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
    let second = Router::start_on(port, CatchAll::None);
    until(&engine, "the replay's lap", || told(&second) >= 2);
    step_for(&engine, Duration::from_millis(300));
    assert!(
        made.load(Ordering::SeqCst),
        "CONTROL: the subscriber was made between the link coming up and the lap"
    );
    assert_eq!(told(&second), 2, "e/1 and e/2, each told once");
    let mut ids = told_subscribers(&second);
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 2, "two subscribers, neither told twice");
}

/// A declaration and a retraction made while the session's link is lost fail nothing, and the next
/// link's lap tells what stands: the declaration once, and not the retraction, whose peer was never
/// told what it retracts. The CONTROL is the first router, told the first subscriber while its link
/// was up, through a hold that says a link is lent. Turned red by a change with nothing to send
/// that answers a refusal (the declaration then fails whole: `Replays::tell_owed`), or by a hold
/// that says no link is lent while one is (`FaceTx::lends_no_link`).
#[test]
fn changes_made_while_no_link_is_lent_fail_nothing_and_the_next_lap_tells_what_stands() {
    let first = Router::start(CatchAll::None);
    let port = first.port;
    let engine = open_with(config(&first).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    let retracted = subscribe(&engine, "g/1");
    until(&engine, "the router to be told the subscriber", || {
        told(&first) == 1
    });
    let first_told = told_subscribers(&first);
    assert_eq!(
        engine.hold_lends_no_link(),
        Some(false),
        "CONTROL: a link is lent"
    );
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    subscribe(&engine, "g/2");
    engine.undeclare_entity(retracted);
    let second = Router::start_on(port, CatchAll::None);
    until(&engine, "the lap of the new link", || told(&second) >= 1);
    step_for(&engine, Duration::from_millis(300));
    assert_eq!(told(&second), 1, "g/2 alone, once");
    let second_told = told_subscribers(&second);
    assert_eq!(second_told.len(), 1, "one subscriber stands");
    assert!(
        !first_told.contains(&second_told[0]),
        "the retracted subscriber is not told to the new peer"
    );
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

    let first = Router::start(CatchAll::None);
    let port = first.port;
    let engine = open_with(config(&first).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
    let slot = kept.clone();
    let session = crate::EngineHold::downgrade(&engine);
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
                    *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    until(&engine, "the router to see the queryable", || {
        told(&first) >= 1
    });
    first.send(Command::Query(31, "demo/stale/a"));
    until(&engine, "the callback to keep the query", || {
        kept.lock().unwrap().is_some()
    });
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    let second = Router::start_on(port, CatchAll::None);
    until(&engine, "the new link", || {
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
        "the late reply is told as one that went nowhere"
    );
    engine.release_query(held);
    step_for(&engine, Duration::from_millis(200));
    assert!(
        second.seen(|s| s.answers.is_empty()),
        "the new link's peer never asked the query"
    );
    assert!(engine.queries_stale() >= 1, "the dropped answer is counted");
}

/// The next turn of a paced replay, read by the session's dues, is the turn a read of every face
/// finds while the replay waits between its turns, and none once it is done, when the count of
/// replays under way reads none. CONTROL: the read of every face finds the turn the replay waits
/// on. Turned red by a replay begun with no count of it (`Replay::start`), or by a count a
/// finished replay leaves standing (`Replay::finish`).
#[cfg(all(feature = "std", not(wz_told_at_once)))]
#[test]
fn a_paced_replays_next_turn_is_read_while_a_replay_is_under_way() {
    // A build that reaches no pace replays in one lap, and no turn waits on a time.
    if !ReplayPacing::REACHABLE {
        return;
    }
    let pace = ReplayPacing::new(1, 400);
    let (_router, engine, _) = reconnected(&["t/1", "t/2", "t/3"], pace);
    let (marked, every) = engine.replay_turn_read_both_ways();
    assert!(
        every.is_some(),
        "CONTROL: the replay waits on its next turn"
    );
    assert_eq!(
        marked, every,
        "the marked faces hold the turn every face holds"
    );
    until(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    assert_eq!(
        engine.replay_turn_read_both_ways(),
        (None, None),
        "a finished replay waits on no turn"
    );
    assert!(engine.no_replay_under_way(), "the count read none");
}

/// Step `engine` until the event `what` names came.
#[cfg(all(feature = "std", not(wz_told_at_once)))]
fn until_stepped(engine: &Engine, what: &str, mut done: impl FnMut() -> bool) {
    wz_host_test_support::stall::until(what, || {
        done() || {
            let _ = SessionDrive::read(engine, false);
            false
        }
    });
}

/// A turn of a paced replay is counted as a reach of its face, which the bookkeeping settles its due
/// by, and a declaration told once the replay is done is not. CONTROL: the peer is told each.
/// Turned red by a write of what a face is owed that counts each change it tells
/// (`Replays::tell_owing`). A turn the reader takes is counted by its look as well, so it stays
/// counted where the write alone counts none.
#[cfg(all(feature = "std", not(wz_told_at_once)))]
#[test]
fn a_replays_turn_is_counted_as_a_reach_of_its_face_and_a_change_told_after_it_is_not() {
    // A build that reaches no pace replays in one lap, and no turn waits on a time.
    if !ReplayPacing::REACHABLE {
        return;
    }
    let pace = ReplayPacing::new(1, 400);
    let (router, engine, _) = reconnected(&["t/1", "t/2", "t/3"], pace);
    let (told, moves) = (told_subscribers(&router).len(), engine.link_moves());
    until_stepped(&engine, "CONTROL: the next turn", || {
        told_subscribers(&router).len() > told
    });
    assert_ne!(engine.link_moves(), moves, "a turn");
    until_stepped(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    let (told, moves) = (told_subscribers(&router).len(), engine.link_moves());
    subscribe(&engine, "t/after");
    until_stepped(&engine, "CONTROL: the declaration to be told", || {
        told_subscribers(&router).len() > told
    });
    assert_eq!(engine.link_moves(), moves, "a change told as it is made");
}

/// The end of a transfer its link refused, owed by a face whose replay is done, is counted as a reach
/// of the face where it is written, though no turn is under way. CONTROL: the peer is told it. Turned
/// red by a write that counts a turn alone (`Replays::tell_owing`).
#[cfg(all(feature = "std", not(wz_told_at_once), wz_initial_final))]
#[test]
fn an_end_owed_by_a_face_whose_replay_is_done_is_counted_as_a_reach_of_it() {
    let (router, engine) = reconnected_peer(&["e/1", "e/2"], None);
    until_stepped(&engine, "the replay and its Final", || told(&router) == 3);
    until_stepped(&engine, "the replay to finish", || {
        engine.declarations_synced()
    });
    let moves = engine.link_moves();
    engine.owe_ends_again();
    assert_eq!(engine.link_moves(), moves, "CONTROL: owing it counts none");
    until_stepped(&engine, "CONTROL: the end to be told", || {
        initial_finals(&router) == vec![3, 4]
    });
    assert_ne!(engine.link_moves(), moves, "the end");
}

/// Each of a session's faces read for changes owed in one walk, and place by place, with every face
/// first marked owed or not, then a subscriber declared and told to `router`: the walk agrees with
/// the read of each place at each step, finds the router's face once every face is marked, and
/// finds no face owed once the write is done. The places the tables mark after the marked read and
/// after the write, and how many places the face table has.
#[cfg(all(feature = "std", not(wz_told_at_once)))]
fn owed_walk_round(engine: &Engine, router: &Router) -> (Vec<usize>, Vec<usize>, usize) {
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
    until(engine, "the router to be told the subscriber", || {
        told_subscribers(router).len() == 1
    });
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
    let router = Router::start(CatchAll::None);
    let engine = open_with(config(&router));
    let (_, written, _) = owed_walk_round(&engine, &router);
    assert_eq!(
        written,
        Vec::<usize>::new(),
        "the write took the face's mark"
    );
}

/// A listening session's table has places no face holds; once every face is marked owed, the walk
/// takes the mark of each of them and keeps the router's face's, which the write takes. CONTROL:
/// the table has a place no face holds. Turned red by a walk that leaves the mark of a place with
/// no face (`owes_nothing` in `Replays::owing_changes`).
#[cfg(all(feature = "std", feature = "listen", not(wz_told_at_once)))]
#[test]
fn a_walk_of_the_faces_owed_takes_the_marks_of_places_with_no_face() {
    let router = Router::start(CatchAll::None);
    let engine = open_with(
        config(&router)
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    );
    let (marked, written, places) = owed_walk_round(&engine, &router);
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
fn subscriber_envelopes(router: &Router) -> Vec<Option<u64>> {
    router.seen(|seen| seen.subscriber_envelopes.clone())
}

/// The id and suffix each subscriber declaration `router` was told names its key by.
fn subscriber_names(router: &Router) -> Vec<(u16, Option<String>)> {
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
    let first = Router::start(CatchAll::None);
    let port = first.port;
    let engine = open_with(config(&first).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    let keys = ["m/1", "m/*/x"];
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
    until(&engine, "the first router to hear every subscriber", || {
        told_subscribers(&first).len() == keys.len()
    });
    assert_eq!(
        subscriber_names(&first),
        [(0, Some("m/1".to_owned())), (0, Some("m/*/x".to_owned()))],
        "CONTROL: announced on the key the program handed, whole"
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
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    let second = Router::start_on(port, CatchAll::None);
    until(&engine, "the replay of every subscriber", || {
        told_subscribers(&second).len() == keys.len()
    });
    assert_eq!(
        subscriber_names(&second),
        [(whole, None), (prefix, Some("/*/x".to_owned()))],
        "told again by each one's own declaration"
    );
    SessionDrive::close(&*engine);
}

/// A session of role `role` under `initial-push-interest-id` `value` and `initial-push-remote`
/// `push`, whose rule ends every peer link's push with the Final, holding `keys` as subscribers,
/// whose link to a stand-in of role `remote` is lost and dialled again: the new stand-in and the
/// session, once the new link's replay has told it every subscriber.
#[cfg(wz_initial_final)]
fn replayed_under(
    role: WhatAmI,
    remote: WhatAmI,
    value: wz_session_core::policy::InitialPushInterestId,
    push: wz_session_core::policy::InitialPushRemote,
    keys: &[&str],
) -> (Router, EngineHold<Engine>) {
    let first = Router::start_announcing(router_port(), ROUTER_ZID, remote, CatchAll::None);
    let port = first.port;
    let opening = config(&first).with(|config| CoopConfig {
        whatami: role,
        initial_final: crate::InitialFinal::EVERY_PEER_LINK,
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&opening);
    policy
        .select_initial_push_interest_id(value)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
        .select_initial_push_remote(push)
        .expect("policy-selection keeps every value in the test build's domain");
    let engine = super::open_with_under(opening, policy);
    for key in keys {
        subscribe(&engine, key);
    }
    until(
        &engine,
        "the first stand-in to hear every subscriber",
        || told_subscribers(&first).len() == keys.len(),
    );
    first.send(Command::Close);
    drop(first);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    let second = Router::start_announcing(port, ROUTER_ZID, remote, CatchAll::None);
    until(&engine, "the replay of every subscriber", || {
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
    for (what, role, remote) in [
        ("a peer meeting a peer", WhatAmI::Peer, WhatAmI::Peer),
        ("a peer meeting a router", WhatAmI::Peer, WhatAmI::Router),
        (
            "a client meeting a router",
            WhatAmI::Client,
            WhatAmI::Router,
        ),
    ] {
        for push in [
            InitialPushRemote::NorthBoundPeer,
            InitialPushRemote::AnyRole,
        ] {
            for value in [InitialPushInterestId::None, InitialPushInterestId::Zero] {
                let (router, engine) = replayed_under(role, remote, value, push, &["m/1", "m/2"]);
                let pushed = role == WhatAmI::Peer
                    && (remote == WhatAmI::Peer || push == InitialPushRemote::AnyRole);
                if pushed {
                    until(&engine, "the Final", || initial_finals(&router).len() == 1);
                }
                step_for(&engine, Duration::from_millis(100));
                let marked =
                    (pushed && value == InitialPushInterestId::Zero).then_some(INITIAL_INTEREST_ID);
                assert_eq!(
                    subscriber_envelopes(&router),
                    vec![marked; 2],
                    "{what} under {push:?} and {value:?}: the push"
                );
                assert_eq!(
                    initial_finals(&router).len(),
                    usize::from(pushed),
                    "CONTROL: {what} under {push:?} and {value:?}: the Final ends a push alone"
                );
                subscribe(&engine, "m/3");
                until(&engine, "the later subscriber", || {
                    told_subscribers(&router).len() == 3
                });
                assert_eq!(
                    subscriber_envelopes(&router).get(2).copied(),
                    Some(None),
                    "{what} under {push:?} and {value:?}: a subscriber declared after the push \
                     names no interest"
                );
                SessionDrive::close(&*engine);
            }
        }
    }
}
