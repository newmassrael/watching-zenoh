// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer session sends the remote of each of its links, held against the rules upstream's
//! routing applies to what it receives (docs/design/wire-legality.md). A remote is placed by the
//! two roles alone (`zenoh/src/net/runtime/region.rs`
//! @ `fn compute_auto_region(mode: WhatAmI, remote_mode: WhatAmI) -> ZResult<(Region, Bound)> {`):
//! a client that dials a peer lies south of it, and a peer that dials a peer is the peer's
//! eastwest neighbour, both peers north-bound. Each test's remote is a stand-in that dials a peer
//! listener over a stream of the simulated world (`Sim::tcp_stand_in_dialling`), under each seed
//! of its list, once with the listener's entity declared before the remote dials (the replay of a
//! link that comes up) and once after (the change told to a face that is up). The CONTROL of each
//! is a subscriber of the listener, which every remote is told. A client is asked nothing under
//! any values of the listener's policies; what an eastwest peer is asked is the listener's
//! `peer-asks-peers-entities` and `peer-ends-asks-on-peers`, each test of one naming each value.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FilterId, FilterPlane, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{PeerAsksPeersEntities, PeerEndsAsksOnPeers};
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// Where the listener takes its remotes.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the remote dials from.
const REMOTE_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The key of the listener's subscriber, which every remote is told.
const CONTROL_KEY: &str = "demo/legality/control";

/// The key the listener's write filters and liveliness subscribers ask about.
const ASKED_KEY: &str = "demo/legality/asked";

/// The values of the listener's two policies of what it asks an eastwest peer.
type Asks = (PeerAsksPeersEntities, PeerEndsAsksOnPeers);

/// zenoh's values: an eastwest peer is asked for no entities and told no end.
const ZENOHS: Asks = (PeerAsksPeersEntities::Never, PeerEndsAsksOnPeers::Never);

/// zenoh-pico's values: an eastwest peer is asked for entities and told each end.
const PICOS: Asks = (
    PeerAsksPeersEntities::WhenARouter,
    PeerEndsAsksOnPeers::Always,
);

/// A peer session listening at [`LISTENER_AT`] under the values `asks` of its policies, holding a
/// subscriber on [`CONTROL_KEY`].
fn a_peer_listener(sim: &Sim, (entities, ends): Asks) -> HandedSession {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            initial_final: crate::InitialFinal::EVERY_PEER_LINK,
            ..config
        })
        .listen(vec![format!("tcp/{LISTENER_AT}")]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_peer_asks_peers_entities(entities)
        .expect("a host build allows every value");
    policy
        .select_peer_ends_asks_on_peers(ends)
        .expect("a host build allows every value");
    holding_the_control(
        sim.hand(
            sim.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
                .expect("the session opens"),
        ),
    )
}

/// A session of a router's role with no routing node, listening at [`LISTENER_AT`] and holding a
/// subscriber on [`CONTROL_KEY`]: what a document of mode `router` opens in a build without the
/// router (`open_plan`), which tells its faces what it declares as a peer does.
#[cfg(feature = "liveliness")]
fn a_router_listener(sim: &Sim) -> HandedSession {
    holding_the_control(
        sim.open_handed(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Router,
                    zid: config_zid(0xa1),
                    ..config
                })
                .listen(vec![format!("tcp/{LISTENER_AT}")]),
        ),
    )
}

/// `listener`, once it holds a subscriber on [`CONTROL_KEY`].
fn holding_the_control(listener: HandedSession) -> HandedSession {
    listener
        .declare_entity_on_wire(
            CONTROL_KEY,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the listener declares its subscriber");
    listener
}

/// A remote announcing itself as `role` dials `listener`, which then holds its face, and is told
/// the listener's subscriber: the CONTROL that the link carries what the listener declares.
fn dials(sim: &Sim, listener: &HandedSession, role: WhatAmI) -> StandIn {
    let remote = sim.tcp_stand_in_dialling(REMOTE_HOST, LISTENER_AT, 0xc1, role);
    sim.turns_until("the listener to hold the remote's face", || {
        listener.faces_up() == 1
    });
    sim.turns_until(
        "CONTROL: the remote to be told the listener's subscriber",
        || remote.seen(|s| !s.subscribers.is_empty()),
    );
    remote
}

/// A write filter of `listener` on [`ASKED_KEY`] for the entities of `plane`: the Interest the
/// session asks for them, current and future.
fn write_filter(listener: &HandedSession, plane: FilterPlane) -> FilterId {
    listener
        .declare_write_filter(
            plane,
            ASKED_KEY,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(ASKED_KEY),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("the listener declares its write filter")
        .id
}

/// The write filters of `listener` on [`ASKED_KEY`]: one for the subscribers and, in a build that
/// holds queryables, one for them.
fn write_filters(listener: &HandedSession) -> Vec<FilterId> {
    let queryables =
        cfg!(any(feature = "query", feature = "queryable")).then_some(FilterPlane::Queryables {
            complete_required: false,
        });
    [Some(FilterPlane::Subscribers), queryables]
        .into_iter()
        .flatten()
        .map(|plane| write_filter(listener, plane))
        .collect()
}

/// A liveliness subscriber of `listener` on [`ASKED_KEY`], with `history` as given.
#[cfg(feature = "liveliness")]
fn liveliness_subscriber(listener: &HandedSession, history: bool) -> wz_capi_port::EntityRow {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    listener
        .declare_entity_on_wire(
            ASKED_KEY,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::liveliness_subscriber(
                history,
                LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
            ),
        )
        .expect("the listener declares its liveliness subscriber")
        .id
}

/// Runs `declare` on a peer listener under `asks` before a remote of `role` dials it and, in a
/// world of its own, after, then `retract` with what `declare` returned, and hands `judge` what
/// the remote was sent once the world rests, with what the case was.
fn each_order<T>(
    role: WhatAmI,
    asks: Asks,
    declare: impl Fn(&HandedSession) -> T,
    retract: impl Fn(&HandedSession, T),
    judge: impl Fn(&str, &StandIn),
) {
    each_order_of(
        |sim| a_peer_listener(sim, asks),
        role,
        declare,
        retract,
        judge,
    );
}

/// [`each_order`] on the listener `listening` opens in each world.
fn each_order_of<T>(
    listening: impl Fn(&Sim) -> HandedSession,
    role: WhatAmI,
    declare: impl Fn(&HandedSession) -> T,
    retract: impl Fn(&HandedSession, T),
    judge: impl Fn(&str, &StandIn),
) {
    each_seed(|seed| {
        for (what, before) in [
            ("declared before the remote dials", true),
            ("declared once the remote is up", false),
        ] {
            let sim = Sim::new(seed);
            let listener = listening(&sim);
            let held = before.then(|| declare(&listener));
            let remote = dials(&sim, &listener, role);
            let held = held.unwrap_or_else(|| declare(&listener));
            sim.turns_to_rest();
            retract(&listener, held);
            sim.turns_to_rest();
            judge(what, &remote);
        }
    });
}

/// A peer's write filters ask a client south of it nothing, and end nothing there. The client hat
/// is north-bound and handles no Interest (`zenoh/src/net/routing/hat/client/interests.rs` @
/// `unreachable!("south-bound client hat")`), and the dispatcher hands it one from a peer, which
/// it does not refuse as it refuses a router's
/// (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `"Ignoring interest from non-peer north-bound face (illegal)"`): the client aborts in every
/// build. So under any values of the listener's policies. Turned red by a session that tells a
/// filter's Interest to every face it holds (`send_interest` in the engine), the client's among
/// them, or by `carries_interest` reading no direction (`!stands_north_of(own, peer)`).
#[test]
fn a_peers_write_filter_asks_a_client_south_of_it_nothing() {
    for asks in [ZENOHS, PICOS] {
        each_order(
            WhatAmI::Client,
            asks,
            write_filters,
            |listener, filters| {
                for filter in filters {
                    listener.undeclare_write_filter(filter);
                }
            },
            |what, client| {
                let sent = client.seen(|s| s.interest_shapes.clone());
                assert!(
                    sent.is_empty(),
                    "{what}, {asks:?}: the client was sent {sent:?}"
                );
            },
        );
    }
}

/// A peer's liveliness subscribers ask a client south of it nothing, and end nothing there, by
/// the client hat's rule [`a_peers_write_filter_asks_a_client_south_of_it_nothing`] names.
/// Turned red by a session that asks every new link for its liveliness subscribers'
/// tokens whatever its remote's place (`WireDialect::asks_each_new_link`), or tells a
/// subscriber's Interest to every face it holds. So under any values of the listener's policies.
#[cfg(feature = "liveliness")]
#[test]
fn a_peers_liveliness_subscriber_asks_a_client_south_of_it_nothing() {
    for asks in [ZENOHS, PICOS] {
        each_order(
            WhatAmI::Client,
            asks,
            |listener| {
                [
                    liveliness_subscriber(listener, false),
                    liveliness_subscriber(listener, true),
                ]
            },
            |listener, rows| {
                for row in rows {
                    listener.undeclare_entity(row);
                }
            },
            |what, client| {
                let sent = client.seen(|s| s.interest_shapes.clone());
                assert!(
                    sent.is_empty(),
                    "{what}, {asks:?}: the client was sent {sent:?}"
                );
            },
        );
    }
}

/// A peer's liveliness get asks a client south of it nothing, by the client hat's rule
/// [`a_peers_write_filter_asks_a_client_south_of_it_nothing`] names: a peer asks the tokens
/// alive now of the remotes south-bound of it, never of one north-bound
/// (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `.filter(|f| f.remote_bound.is_south())`). So under any values of the listener's policies.
/// Turned red by a get that asks each face the session holds.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_peers_liveliness_get_asks_a_client_south_of_it_nothing() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};

    each_seed(|seed| {
        for asks in [ZENOHS, PICOS] {
            let sim = Sim::new(seed);
            let listener = a_peer_listener(&sim, asks);
            let client = dials(&sim, &listener, WhatAmI::Client);
            sim.turns_to_rest();
            // What the get answers is not this test's: only what it sends the client.
            let _issued = listener.issue_get(
                &wz_capi_port::GetOrder::plain(
                    ASKED_KEY,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Tokens {
                        timeout_ms: 0,
                        told: DeadlineTold::Reply,
                    },
                ),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            sim.turns_to_rest();
            let sent = client.seen(|s| s.interest_shapes.clone());
            assert!(sent.is_empty(), "{asks:?}: the client was sent {sent:?}");
        }
    });
}

/// The Interests of a listener's write filters an eastwest peer was sent: those asking for
/// subscribers or queryables.
fn entity_interests(peer: &StandIn) -> Vec<super::InterestShape> {
    let entities = InterestKinds::SUBSCRIBERS.bits() | InterestKinds::QUERYABLES.bits();
    peer.seen(|s| {
        s.interest_shapes
            .iter()
            .flatten()
            .filter(|shape| shape.options & entities != 0)
            .copied()
            .collect()
    })
}

/// Undeclares each of `filters` of `listener`.
fn retract_filters(listener: &HandedSession, filters: Vec<FilterId>) {
    for filter in filters {
        listener.undeclare_write_filter(filter);
    }
}

/// Under `peer-asks-peers-entities` = `never`, zenoh's value, a peer's write filters ask an
/// eastwest peer for no subscribers or queryables. zenoh's peer answers a current Interest for
/// them only from a face south-bound of it (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `fn send_current_subscribers(`, and `fn send_current_queryables(` beside it, each asserting
/// `debug_assert!(ctx.src_face.region.bound().is_south());`), and an eastwest peer is
/// north-bound: a build with debug assertions aborts. The listener ends what it asks a peer
/// (`always`), so the value of this policy alone keeps the filter's Interest off the link.
/// Turned red by `PeerAsksPeersEntities::Never if current` read as legal in `wire_legality`.
#[test]
fn under_never_a_peers_write_filter_asks_an_eastwest_peer_for_no_entities() {
    each_order(
        WhatAmI::Peer,
        (PeerAsksPeersEntities::Never, PeerEndsAsksOnPeers::Always),
        write_filters,
        retract_filters,
        |what, peer| {
            let sent = entity_interests(peer);
            assert!(
                sent.is_empty(),
                "{what}: the peer was sent Interests for entities {sent:?}"
            );
        },
    );
}

/// Under `peer-asks-peers-entities` = `when-a-router`, zenoh-pico's value, the link to an eastwest
/// peer carries the Interest of a write filter that asks, current and future, as zenoh-pico's
/// peer sends one to every peer it holds (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &n_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`).
/// The filter here is declared as asking; that zenoh-pico's asks only while a router is linked is
/// its declaration's rule (`wz_capi_port::InterestRule::WhileRouterPeer`), not the link's. Turned
/// red by `PeerAsksPeersEntities::WhenARouter` read as `never`.
#[test]
fn under_when_a_router_an_eastwest_peers_link_carries_a_write_filters_interest() {
    each_order(
        WhatAmI::Peer,
        PICOS,
        write_filters,
        retract_filters,
        |what, peer| {
            let sent = entity_interests(peer);
            assert!(
                sent.iter().any(|shape| shape.current && shape.future),
                "{what}: the peer was sent Interests for entities {sent:?}"
            );
        },
    );
}

/// A listener's liveliness subscriber and write filter on [`ASKED_KEY`].
#[cfg(feature = "liveliness")]
fn ask_and_filter(listener: &HandedSession) -> (wz_capi_port::EntityRow, FilterId) {
    (
        liveliness_subscriber(listener, false),
        write_filter(listener, FilterPlane::Subscribers),
    )
}

/// Undeclares what [`ask_and_filter`] declared.
#[cfg(feature = "liveliness")]
fn retract_ask_and_filter(
    listener: &HandedSession,
    (row, filter): (wz_capi_port::EntityRow, FilterId),
) {
    listener.undeclare_entity(row);
    listener.undeclare_write_filter(filter);
}

/// Under `peer-ends-asks-on-peers` = `never`, zenoh's value, a peer ends no Interest on an
/// eastwest peer, and so asks it for nothing declared later: a north-bound peer hat holds no
/// remote Interest to end (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `fn unregister_interest(`, asserting `debug_assert!(!self.region().bound().is_north());`), so
/// a build with debug assertions aborts at the Final, and an Interest that nothing could end
/// would stand there for good. The listener asks a peer for entities (`when-a-router`), so the
/// value of this policy alone keeps the Interests off the link. Turned red by
/// `carries_interest` judging an Interest for what is declared later without its Final, or by
/// the Final arm reading `PeerEndsAsksOnPeers::Never` as `always`.
#[cfg(feature = "liveliness")]
#[test]
fn under_never_a_peer_ends_and_asks_an_eastwest_peer_nothing_to_come() {
    each_order(
        WhatAmI::Peer,
        (
            PeerAsksPeersEntities::WhenARouter,
            PeerEndsAsksOnPeers::Never,
        ),
        ask_and_filter,
        retract_ask_and_filter,
        |what, peer| {
            let sent = peer.seen(|s| s.interest_shapes.clone());
            assert!(
                sent.iter()
                    .all(|shape| shape.is_some_and(|shape| !shape.future)),
                "{what}: the peer was sent {sent:?}"
            );
        },
    );
}

/// Under `peer-ends-asks-on-peers` = `always`, zenoh-pico's value, a peer asks an eastwest peer
/// for the tokens and entities to come and ends each Interest on it as it retracts what asked,
/// as zenoh-pico's liveliness subscriber ends its Interest on every peer
/// (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `if (_z_send_undeclare(_Z_RC_IN_VAL(&sub->_zn), &n_msg) != _Z_RES_OK) {`). Turned red by
/// `PeerEndsAsksOnPeers::Always` read as `never`.
#[cfg(feature = "liveliness")]
#[test]
fn under_always_a_peer_ends_on_an_eastwest_peer_what_it_asked() {
    each_order(
        WhatAmI::Peer,
        PICOS,
        ask_and_filter,
        retract_ask_and_filter,
        |what, peer| {
            let sent = peer.seen(|s| s.interest_shapes.clone());
            let asked = sent.iter().flatten().filter(|shape| shape.future).count();
            let ended = sent.iter().filter(|shape| shape.is_none()).count();
            assert!(asked > 0, "{what}: the peer was asked by {sent:?}");
            assert!(ended > 0, "{what}: the peer was told no end in {sent:?}");
        },
    );
}

/// A peer's liveliness get asks an eastwest peer for the tokens alive now under either value of
/// each policy: an Interest for tokens alone, current only, which every peer takes and which no
/// Final ends. Turned red by `carries_interest` refusing a peer beside the sender an Interest
/// that asks nothing to come.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_peers_liveliness_get_asks_an_eastwest_peer_under_every_value() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};

    each_seed(|seed| {
        for asks in [ZENOHS, PICOS] {
            let sim = Sim::new(seed);
            let listener = a_peer_listener(&sim, asks);
            let peer = dials(&sim, &listener, WhatAmI::Peer);
            sim.turns_to_rest();
            let _issued = listener.issue_get(
                &wz_capi_port::GetOrder::plain(
                    ASKED_KEY,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Tokens {
                        timeout_ms: 0,
                        told: DeadlineTold::Reply,
                    },
                ),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            sim.turns_to_rest();
            let sent = peer.seen(|s| s.interest_shapes.clone());
            assert!(
                sent.iter()
                    .flatten()
                    .any(|shape| shape.current && !shape.future),
                "{asks:?}: the peer was sent {sent:?}"
            );
        }
    });
}

/// A router's session asks a router beside it for nothing to come and ends nothing on it, whatever
/// it declares: upstream's dispatcher ignores every Interest from a router
/// (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `"Ignoring interest from router (unsupported)"`), so none would be answered, and its router hat
/// holds no remote Interest to end, asserting it is south of what sent the Final
/// (`zenoh/src/net/routing/hat/router/interests.rs` @ `fn unregister_interest(`, then
/// `debug_assert!(self.region().bound().is_south());`): a build with debug assertions aborts at it.
/// Turned red by `carries_interest` carrying a router's Interest for what is declared later, or
/// its Final, to a router.
#[cfg(feature = "liveliness")]
#[test]
fn a_router_asks_a_router_nothing_to_come_nor_ends_on_it() {
    each_order_of(
        a_router_listener,
        WhatAmI::Router,
        ask_and_filter,
        retract_ask_and_filter,
        |what, router| {
            let sent = router.seen(|s| s.interest_shapes.clone());
            assert!(
                sent.iter()
                    .all(|shape| shape.is_some_and(|shape| !shape.future)),
                "{what}: the router was sent {sent:?}"
            );
        },
    );
}

/// A router's session asks a router beside it for no tokens alive now: upstream's dispatcher
/// ignores every Interest from a router (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `"Ignoring interest from router (unsupported)"`), so a get sent there would wait out its
/// deadline for an answer that never comes. With that router alone linked the get is over at
/// once, with no leg and its callback let go, as upstream's router ends a current Interest from
/// its own tables (`zenoh/src/net/routing/hat/router/interests.rs` @
/// `RouteInterestResult::ResolvedCurrentInterest`), which its dispatcher answers with the Final
/// at once (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `if let RouteInterestResult::ResolvedCurrentInterest = route_interest_res {`). Turned red by
/// `carries_interest` carrying to a peer what its receiver drops.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_routers_liveliness_get_asks_a_router_nothing_and_ends_at_once() {
    use std::sync::Arc;
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = a_router_listener(&sim);
        let router = dials(&sim, &listener, WhatAmI::Router);
        sim.turns_to_rest();
        let alive = Arc::new(());
        let held = alive.clone();
        let issued = listener.issue_get(
            &wz_capi_port::GetOrder::plain(
                ASKED_KEY,
                &WireKey::literal(),
                wz_capi_port::GetOf::Tokens {
                    timeout_ms: 0,
                    told: DeadlineTold::Reply,
                },
            ),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &held;
            }),
        );
        assert_eq!(issued, Ok(0), "no leg: the router is not asked");
        sim.turns_until("the get to be over", || Arc::strong_count(&alive) == 1);
        sim.turns_to_rest();
        let sent = router.seen(|s| s.interest_shapes.clone());
        assert!(sent.is_empty(), "the router was sent {sent:?}");
    });
}
