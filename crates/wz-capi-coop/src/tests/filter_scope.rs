// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A filtered write and a querier's get under each value of `write-filter-scope`: `session`, one
//! verdict for the session and every face and group sent the write; `link`, a face sent it only
//! where its peer declared a match, a group the filters ask only where a member did, and a group
//! they do not ask always; `off`, no Interest asked and nothing held back.
//!
//! Each test runs in the simulated world (`tests::sim`). The faces' tests open a session to one
//! router stand-in, which dials a second beside it; each router counts every Push, Interest and
//! query it is sent, whatever it declared. The groups' tests run members of an in-memory group,
//! stepped by the test's turns.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FilterPlane, FilteredPut, SessionDrive, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{SessionPolicy, WriteFilterScope};
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, IpEngine as Engine, Sim, StandIn};
use super::DoorPut;
use super::{CatchAll, Command};
use crate::EngineHold;

/// The key every write of these tests is on.
const KEY: &str = "demo/scope/put";

/// The second router is another node: a session holds one face for each zid.
const SECOND_ROUTER_ZID: u8 = 0xc4;

/// Where the second router accepts.
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// The policies of the build's defaults with `write-filter-scope` at `scope`. The test build keeps
/// every value of a policy in its domain (`policy-selection` among the crate's dev-dependencies),
/// so a value it leaves out is a broken test build and fails here rather than passing unrun.
fn under(scope: WriteFilterScope) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_write_filter_scope(scope)
        .expect("the test build keeps every value of write-filter-scope in its domain");
    policy
}

/// The two routers of `sim`, each a node of its own, and a session under `policy` opened to the
/// first, which then dials the second as a face of its own, both links' handshakes complete.
fn on_two_faces(sim: &Sim, policy: SessionPolicy) -> (StandIn, StandIn, EngineHold<Engine>) {
    let first = sim.stand_in(CatchAll::None);
    let second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip_under(sim.config(), policy);
    engine
        .attach_face(&format!("udp/{SECOND_AT}"))
        .expect("the second router is dialled");
    sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
    (first, second, engine)
}

/// A publisher's write filter on [`KEY`] that asks its peers.
fn publisher_filter(engine: &Engine) -> wz_capi_port::FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            KEY,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(KEY),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id
}

/// A put on a key no filter names, to every face: sent after a filtered write, it reaches a
/// router after that write would have.
fn barrier(engine: &Engine) {
    engine
        .publish_on_wire_all(
            "demo/scope/barrier",
            &WireKey::literal(),
            b"barrier",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the links carry");
}

/// Under `scope`, a session on two faces whose first router subscribed to [`KEY`] and whose
/// second declared nothing: `write` sends the filtered writes, of which the first router is to
/// receive `to_first`, and what each router was sent of them is answered, (first, second), read
/// once the first received the barrier after them and nothing is left to read.
fn filtered_write_reaches(
    sim: &Sim,
    scope: WriteFilterScope,
    to_first: usize,
    write: impl FnOnce(&Engine, wz_capi_port::FilterId) -> FilteredPut,
) -> (usize, usize) {
    let policy = under(scope);
    let (first, second, engine) = on_two_faces(sim, policy);
    let filter = publisher_filter(&engine);
    first.send(Command::DeclareSubscriber(1, KEY));
    sim.reads_until(
        &engine,
        "the first router's subscriber to open the filter",
        || !engine.write_filter_active(filter),
    );
    assert!(
        matches!(write(&engine, filter), FilteredPut::Sent(Ok(_))),
        "{scope:?}: the filter lets the write through"
    );
    barrier(&engine);
    sim.reads_until(&engine, "the first router to receive the barrier", || {
        first.seen(|s| s.pushes) > to_first
    });
    sim.rest(&engine);
    let reached = (first.seen(|s| s.pushes) - 1, second.seen(|s| s.pushes) - 1);
    SessionDrive::close(&*engine);
    reached
}

/// Under `link` a put through its filter is sent to the one of two faces whose peer subscribed
/// to its key and not to the other, whose peer declared nothing; under `session`, the CONTROL, the
/// filter's one answer for the session sends it to both. Turned red by a fan-out that reads no
/// filter's match (`Reach::face`, `PutKey::matching`).
#[test]
fn under_link_a_put_reaches_only_the_face_whose_peer_subscribed() {
    each_seed(|seed| {
        for (scope, expected) in [
            (WriteFilterScope::Link, (1, 0)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let sim = Sim::new(seed);
            let reached = filtered_write_reaches(&sim, scope, expected.0, |engine, filter| {
                engine.publish_filtered(
                    filter,
                    b"x",
                    wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
                )
            });
            assert_eq!(reached, expected, "{scope:?}: (first, second) puts");
        }
    });
}

/// The pattern `$*` in a filter's key, which lies within one chunk of it, and a key it takes in.
const WITHIN_A_CHUNK: &str = "demo/scope/$*b";
const TAKEN_IN: &str = "demo/scope/xb";

/// Under `link` a put through a filter whose key holds a `$*` is sent to the one of two faces
/// whose peer subscribed to a key that pattern takes in; under `session`, the CONTROL, to both.
/// Turned red by a match of a face that compares the keys' texts, or takes `$*` for a chunk's
/// own text (`FilterMatch::under`).
#[test]
fn under_link_a_put_on_a_pattern_within_a_chunk_reaches_the_face_it_takes_in() {
    each_seed(|seed| {
        for (scope, expected) in [
            (WriteFilterScope::Link, (1, 0)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let sim = Sim::new(seed);
            let (first, second, engine) = on_two_faces(&sim, under(scope));
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    WITHIN_A_CHUNK,
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some(WITHIN_A_CHUNK),
                        aggregate: false,
                    }),
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            first.send(Command::DeclareSubscriber(1, TAKEN_IN));
            sim.reads_until(
                &engine,
                "the first router's subscriber to open the filter",
                || !engine.write_filter_active(filter),
            );
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: {put:?}"
            );
            barrier(&engine);
            sim.reads_until(&engine, "both routers to receive the barrier", || {
                first.seen(|s| s.pushes) > expected.0 && second.seen(|s| s.pushes) > expected.1
            });
            sim.rest(&engine);
            assert_eq!(
                (first.seen(|s| s.pushes) - 1, second.seen(|s| s.pushes) - 1),
                expected,
                "{scope:?}: (first, second) puts"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// The plain lane of a write through its filter leaves out the same face under `link` as the
/// general publish does, and under `session`, the CONTROL, sends to both. Turned red by a plain
/// put sent from a plan, which reaches every face (`Session::decide_put` planning under
/// `link`).
#[test]
fn under_link_a_plain_put_reaches_only_the_face_whose_peer_subscribed() {
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    each_seed(|seed| {
        for (scope, expected) in [
            (WriteFilterScope::Link, (1, 0)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let sim = Sim::new(seed);
            // Two plain puts: the first may plan the filter's way, the second is sent from the plan.
            let reached = filtered_write_reaches(&sim, scope, expected.0 * 2, |engine, filter| {
                let first = engine.put_plain_filtered(filter, b"x", &params);
                assert!(matches!(first, FilteredPut::Sent(Ok(_))), "{scope:?}");
                engine.put_plain_filtered(filter, b"x", &params)
            });
            assert_eq!(
                reached,
                (expected.0 * 2, expected.1 * 2),
                "{scope:?}: (first, second) puts"
            );
        }
    });
}

/// A filter its entity lifted holds no write back and sends each to every face, under `link` as
/// under `session`: with neither router subscribed, bare writes and one with options reach both,
/// while the filter still answers that nothing matches. CONTROL: before it is lifted it holds the
/// write back. Turned red by a verdict that holds a lifted filter's writes
/// (`Declarations::publish_verdicts`), or by one sent only to the faces that declared a match
/// (`Session::row_match`).
#[test]
fn a_lifted_filter_sends_every_write_to_every_face() {
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    each_seed(|seed| {
        for scope in [WriteFilterScope::Link, WriteFilterScope::Session] {
            let sim = Sim::new(seed);
            let (first, second, engine) = on_two_faces(&sim, under(scope));
            let filter = publisher_filter(&engine);
            engine.keep_write_filter_plain(
                filter,
                Some((
                    wz_session_core::publish_options::QosLevels::of_plain(&params),
                    WireKey::literal().declared(),
                )),
            );
            let bare = wz_capi_port::FilteredWrite::Bare(
                crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
                    &params,
                )),
                wz_session_core::publish_options::WriteOwn::NONE,
            );
            assert_eq!(
                engine.put_as_door(filter, b"x", bare),
                FilteredPut::Suppressed,
                "CONTROL: {scope:?}: a filter not lifted holds it back"
            );
            assert!(engine.lift_write_filter(filter), "{scope:?}: lifted");
            for _ in 0..3 {
                assert_eq!(
                    engine.put_as_door(filter, b"x", bare),
                    FilteredPut::Sent(Ok(0)),
                    "{scope:?}"
                );
            }
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: {put:?}"
            );
            assert!(
                engine.write_filter_active(filter),
                "{scope:?}: its answer is as it was"
            );
            barrier(&engine);
            sim.reads_until(&engine, "both routers to receive every put", || {
                first.seen(|s| s.pushes) == 5 && second.seen(|s| s.pushes) == 5
            });
            SessionDrive::close(&*engine);
        }
    });
}

/// A filter the session does not hold is not lifted. Turned red by `Session::lift_write_filter`
/// answering for a row that went.
#[test]
fn a_filter_that_went_is_not_lifted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let filter = publisher_filter(&engine);
        engine.undeclare_write_filter(filter);
        assert!(!engine.lift_write_filter(filter));
        SessionDrive::close(&*engine);
    });
}

/// Under `off` a write filter asks its face's peer nothing and holds no put back: a peer that
/// declares nothing is sent the put, and the filter's own answer, which a matching status reports,
/// still says nothing matches. Under `session`, the CONTROL, the face is asked an Interest and
/// the put is held back. Turned red by an `off` that still asks (`Session::declare_row`) or
/// still holds back (`Session::holds_back_in`, `Session::decide_put`).
#[test]
fn under_off_nothing_is_asked_and_a_peer_that_declares_nothing_gets_the_put() {
    each_seed(|seed| {
        for (scope, sent, interests) in [
            (WriteFilterScope::Off, 1, 0),
            (WriteFilterScope::Session, 0, 1),
        ] {
            let sim = Sim::new(seed);
            let policy = under(scope);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip_under(sim.config(), policy);
            let filter = publisher_filter(&engine);
            assert!(
                engine.write_filter_active(filter),
                "{scope:?}: no peer declared anything, whatever the scope"
            );
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert_eq!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                sent == 1,
                "{scope:?}: the put is sent only where nothing holds it back"
            );
            barrier(&engine);
            sim.reads_until(&engine, "the router to receive the barrier", || {
                router.seen(|s| s.pushes) > sent
            });
            sim.rest(&engine);
            assert_eq!(
                (router.seen(|s| s.pushes) - 1, router.seen(|s| s.interests)),
                (sent, interests),
                "{scope:?}: (puts, interests) on the face"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// Under `write-filter-scope = off`, with the values of a deployment whose other nodes declare
/// nothing (`super::shared_dictionary_policy`), a write filter asks its face's peer no Interest
/// and a peer that declares nothing is sent the put. The session holds the dictionary the
/// `shared` key wire needs; the filter's key is not in it, so the put goes by its whole key. The
/// CONTROL is the same values with `write-filter-scope` stated back to `session`, which asks the
/// Interest and holds the put back. Turned red by a write filter that asks under `off`.
#[cfg(feature = "shared-key-ids")]
#[test]
fn with_the_filter_off_nothing_is_asked_and_a_peer_that_declares_nothing_gets_the_put() {
    use wz_session_core::shared_key_ids::KeyIds;
    let fixed = super::shared_dictionary_policy();
    assert_eq!(fixed.write_filter_scope(), WriteFilterScope::Off);
    let mut control = fixed;
    control
        .select_write_filter_scope(WriteFilterScope::Session)
        .expect("policy-selection keeps every value in the test build's domain");
    each_seed(|seed| {
        for (policy, sent, interests) in [(fixed, 1, 0), (control, 0, 1)] {
            let sim = Sim::new(seed);
            let scope = policy.write_filter_scope();
            let router = sim.stand_in(CatchAll::None);
            let dictionary =
                std::sync::Arc::new(KeyIds::new([(40, "demo/fixed")]).expect("a valid dictionary"));
            let engine = sim
                .open_ip_keyed(
                    super::sim::SESSION_HOST,
                    sim.config(),
                    policy,
                    crate::OpenKeyIds::shared(dictionary),
                )
                .expect("the session opens");
            let filter = publisher_filter(&engine);
            assert!(
                engine.write_filter_active(filter),
                "{scope:?}: no peer declared anything"
            );
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert_eq!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                sent == 1,
                "{scope:?}: the put is sent only where nothing holds it back"
            );
            barrier(&engine);
            sim.reads_until(&engine, "the router to receive the barrier", || {
                router.seen(|s| s.pushes) > sent
            });
            sim.rest(&engine);
            assert_eq!(
                (router.seen(|s| s.pushes) - 1, router.seen(|s| s.interests)),
                (sent, interests),
                "{scope:?}: (puts, interests) on the face"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// A querier's get under `link` is asked of the one of two faces whose peer declared a queryable
/// on its key, or on one the `$*` of its key takes in; under `session`, the CONTROL, of both.
/// Turned red by a walk of the get's faces that reads no filter (`Session::issue_order`,
/// `FaceWires::up_wires_on`). The stand-in declares a queryable in the builds whose tests match a
/// peer's queryables (`key-matching-listener`).
#[cfg(all(feature = "query", feature = "key-matching-listener"))]
#[test]
fn under_link_a_queriers_get_is_asked_only_of_the_face_whose_peer_answers() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::ReplyRef;

    let cases = [(KEY, KEY), (WITHIN_A_CHUNK, TAKEN_IN)].map(|keys| {
        [(WriteFilterScope::Link, 1), (WriteFilterScope::Session, 2)]
            .map(|(scope, legs)| (keys, scope, legs))
    });
    each_seed(|seed| {
        for ((key, declared), scope, legs) in cases.into_iter().flatten() {
            let sim = Sim::new(seed);
            let policy = under(scope);
            let (first, _second, engine) = on_two_faces(&sim, policy);
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Queryables {
                        complete_required: false,
                    },
                    key,
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            first.send(Command::DeclareQueryable(2, declared, false));
            sim.reads_until(
                &engine,
                "the first router's queryable to open the filter",
                || !engine.write_filter_active(filter),
            );
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder {
                    filter: Some(filter),
                    ..wz_capi_port::GetOrder::plain(
                        key,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(super::get::remote_get().ask()),
                    )
                },
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            assert_eq!(issued, Ok(legs), "{scope:?}: the legs of a get on {key}");
            sim.reads_until(&engine, "the first router to be asked", || {
                first.seen(|s| s.queries) == 1
            });
            SessionDrive::close(&*engine);
        }
    });
}

/// The groups: members of one in-memory group, stepped by the turns of [`Turns`].
#[cfg(all(feature = "group", feature = "app-transport"))]
mod groups {
    use std::sync::Arc;

    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{FilterPlane, FilteredPut, SessionDrive, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::WriteFilterScope;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    use super::super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
    use super::super::sim::each_seed;
    use super::{under, KEY};
    use crate::EngineHold;

    /// A member of the group under `scope`, told as `declarations` says, stepped by `turns`.
    fn member(
        turns: &Turns,
        network: &Arc<Network>,
        id: u8,
        scope: WriteFilterScope,
        declarations: GroupDeclarations,
    ) -> EngineHold<WorldMember> {
        let mut config = member_config(id, GROUP);
        config.groups[0].declarations = declarations;
        turns
            .open_under(network, id, config, under(scope))
            .expect("it joins")
    }

    /// Whether a datagram `member` sent carries `bytes`.
    fn carried(network: &Network, member: u8, bytes: &[u8]) -> bool {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .any(|(from, datagram)| {
                *from == member && datagram.windows(bytes.len()).any(|at| at == bytes)
            })
    }

    /// A publisher's write filter on [`KEY`].
    fn filter_of(engine: &WorldMember) -> wz_capi_port::FilterId {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    }

    /// Under `link` a group the filters do not ask, whose members declare nothing to the session,
    /// is sent a filtered put no member declared a match for, as under `session`, the CONTROL:
    /// the filter's answer, which says nothing matches, holds nothing back there. Turned red by a
    /// match that leaves out a group no filter asks (`FilterMatch::group`).
    #[test]
    fn under_link_a_group_the_filters_do_not_ask_gets_every_put() {
        each_seed(|seed| {
            for scope in [WriteFilterScope::Link, WriteFilterScope::Session] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let publisher = member(&turns, &network, 1, scope, GroupDeclarations::Entities);
                let filter = filter_of(&publisher);
                assert!(
                    publisher.write_filter_active(filter),
                    "{scope:?}: no member declared anything"
                );
                let put = publisher.publish_filtered(
                    filter,
                    b"scope-unasked-put",
                    wz_capi_port::FilteredWrite::Options(
                        &PublishOptions::put().with_locality(Locality::Remote),
                    ),
                );
                assert!(matches!(put, FilteredPut::Sent(_)), "{scope:?}: {put:?}");
                turns.until("the put to leave on the group", || {
                    carried(&network, 1, b"scope-unasked-put")
                });
                SessionDrive::close(&*publisher);
            }
        });
    }

    /// Under `link` a group the filters ask (`Mapped`) is sent a filtered put once a member of
    /// it declared a match, and held back before: the CONTROL is the put before the member's
    /// subscriber, which the filter holds back. Turned red by a match that leaves out every group
    /// the filters ask, or reads a group's members off another face (`FilterMatch::group`).
    #[test]
    fn under_link_a_group_whose_member_declared_gets_the_put() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let publisher = member(
                &turns,
                &network,
                1,
                WriteFilterScope::Link,
                GroupDeclarations::Mapped,
            );
            let subscriber = member(
                &turns,
                &network,
                2,
                WriteFilterScope::Link,
                GroupDeclarations::Mapped,
            );
            let filter = filter_of(&publisher);
            let opts = PublishOptions::put().with_locality(Locality::Remote);
            assert_eq!(
                publisher.publish_filtered(
                    filter,
                    b"scope-held-put",
                    wz_capi_port::FilteredWrite::Options(&opts)
                ),
                FilteredPut::Suppressed,
                "CONTROL: no member declared a match yet"
            );
            subscriber
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        wz_capi_port::SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("a session with ids left declares");
            turns.until("the member's subscriber to open the filter", || {
                !publisher.write_filter_active(filter)
            });
            let put = publisher.publish_filtered(
                filter,
                b"scope-mapped-put",
                wz_capi_port::FilteredWrite::Options(&opts),
            );
            assert!(matches!(put, FilteredPut::Sent(_)), "{put:?}");
            turns.until("the put to leave on the group", || {
                carried(&network, 1, b"scope-mapped-put")
            });
            assert!(!carried(&network, 1, b"scope-held-put"));
            SessionDrive::close(&*subscriber);
            SessionDrive::close(&*publisher);
        });
    }
}
