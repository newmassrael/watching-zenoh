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
//! is a subscriber of the listener, which every remote is told.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FilterId, FilterPlane, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::locality::Locality;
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

/// A peer session listening at [`LISTENER_AT`], holding a subscriber on [`CONTROL_KEY`].
fn a_peer_listener(sim: &Sim) -> HandedSession {
    let listener = sim.open_handed(
        SESSION_HOST,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{LISTENER_AT}")],
            initial_final: crate::InitialFinal::EVERY_PEER_LINK,
            ..client_config()
        },
    );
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

/// Runs `declare` on a peer listener before a remote of `role` dials it and, in a world of its
/// own, after, then `retract` with what `declare` returned, and hands `judge` what the remote
/// was sent once the world rests, with what the case was.
fn each_order<T>(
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
            let listener = a_peer_listener(&sim);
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
/// build. Turned red by a session that tells a filter's Interest to every face it holds
/// (`send_interest` in the engine), the client's among them.
#[test]
fn a_peers_write_filter_asks_a_client_south_of_it_nothing() {
    each_order(
        WhatAmI::Client,
        write_filters,
        |listener, filters| {
            for filter in filters {
                listener.undeclare_write_filter(filter);
            }
        },
        |what, client| {
            let sent = client.seen(|s| s.interest_shapes.clone());
            assert!(sent.is_empty(), "{what}: the client was sent {sent:?}");
        },
    );
}

/// A peer's liveliness subscribers ask a client south of it nothing, and end nothing there, by
/// the client hat's rule [`a_peers_write_filter_asks_a_client_south_of_it_nothing`] names.
/// Turned red by a session that asks every new link for its liveliness subscribers'
/// tokens whatever its remote's place (`WireDialect::asks_each_new_link`), or tells a
/// subscriber's Interest to every face it holds.
#[cfg(feature = "liveliness")]
#[test]
fn a_peers_liveliness_subscriber_asks_a_client_south_of_it_nothing() {
    each_order(
        WhatAmI::Client,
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
            assert!(sent.is_empty(), "{what}: the client was sent {sent:?}");
        },
    );
}

/// A peer's liveliness get asks a client south of it nothing, by the client hat's rule
/// [`a_peers_write_filter_asks_a_client_south_of_it_nothing`] names: a peer asks the tokens
/// alive now of the remotes south-bound of it, never of one north-bound
/// (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `.filter(|f| f.remote_bound.is_south())`). Turned red by a get that asks each face the
/// session holds.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_peers_liveliness_get_asks_a_client_south_of_it_nothing() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = a_peer_listener(&sim);
        let client = dials(&sim, &listener, WhatAmI::Client);
        sim.turns_to_rest();
        // What the get answers is not this test's: only what it sends the client.
        let _issued = listener.get(
            wz_capi_port::GetAsk {
                keyexpr: ASKED_KEY,
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Tokens {
                    timeout_ms: 0,
                    told: DeadlineTold::Reply,
                },
            },
            None,
            ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
        );
        sim.turns_to_rest();
        let sent = client.seen(|s| s.interest_shapes.clone());
        assert!(sent.is_empty(), "the client was sent {sent:?}");
    });
}

/// A peer's write filters ask an eastwest peer for no current subscribers or queryables. A peer
/// answers a current Interest for them only from a face south-bound of it
/// (`zenoh/src/net/routing/hat/peer/interests.rs` @ `fn send_current_subscribers(`, and
/// `fn send_current_queryables(` beside it, each asserting
/// `debug_assert!(ctx.src_face.region.bound().is_south());`), and an eastwest peer is
/// north-bound: a build with debug assertions aborts. Turned red by a session that tells a
/// filter's Interest, current and future, to a peer's face.
#[test]
fn a_peers_write_filter_asks_an_eastwest_peer_no_current_declarations() {
    let entities = InterestKinds::SUBSCRIBERS.bits() | InterestKinds::QUERYABLES.bits();
    each_order(
        WhatAmI::Peer,
        write_filters,
        |listener, filters| {
            for filter in filters {
                listener.undeclare_write_filter(filter);
            }
        },
        |what, peer| {
            let current: Vec<_> = peer.seen(|s| {
                s.interest_shapes
                    .iter()
                    .flatten()
                    .filter(|shape| shape.current && shape.options & entities != 0)
                    .copied()
                    .collect()
            });
            assert!(
                current.is_empty(),
                "{what}: the peer was sent current Interests for entities {current:?}"
            );
        },
    );
}

/// A peer ends no Interest on an eastwest peer: a north-bound peer hat holds no remote Interest
/// to end (`zenoh/src/net/routing/hat/peer/interests.rs` @ `fn unregister_interest(`, asserting
/// `debug_assert!(!self.region().bound().is_north());`), so a build with debug assertions
/// aborts at the Final. The liveliness subscriber's own Interest, for the tokens to come, the
/// peer hat takes from a north-bound peer; its end it does not. Turned red by a session that
/// tells a retracted subscriber's or filter's Interest Final to a peer's face.
#[cfg(feature = "liveliness")]
#[test]
fn a_peer_ends_no_interest_on_an_eastwest_peer() {
    each_order(
        WhatAmI::Peer,
        |listener| {
            (
                liveliness_subscriber(listener, false),
                write_filter(listener, FilterPlane::Subscribers),
            )
        },
        |listener, (row, filter)| {
            listener.undeclare_entity(row);
            listener.undeclare_write_filter(filter);
        },
        |what, peer| {
            let finals = peer.seen(|s| {
                s.interest_shapes
                    .iter()
                    .filter(|shape| shape.is_none())
                    .count()
            });
            assert_eq!(finals, 0, "{what}: the Interest Finals the peer was sent");
        },
    );
}
