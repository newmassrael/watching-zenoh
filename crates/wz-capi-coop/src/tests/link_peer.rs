// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Each sample, query and reply a face's link carried names the node at the link's far end
//! (`link-peer`), as the link's handshake named it; a message of the session's own names none.

use std::sync::{Arc, Mutex};

use wz_capi_port::{
    QueryHolder, QueryableSink, ReplyCallback, SessionEngine, SubscriberSink, WireKey,
};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{QueryView, ReplyOut};
use wz_session_core::reply_sink::ReplyView;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleView;

use super::listen::{world_client, world_listening};
use super::sim::{each_seed, Sim};

// The read that hands each record out as it reads it knows its face, so this build names it.
const _: () = assert!(crate::LINK_PEER_CARRIED);

/// The node a test session of `config_zid(byte)` is.
fn node(byte: u8) -> Option<SessionZid> {
    Some(SessionZid::from([byte; 4]))
}

/// What a callback of the test saw of each message's link peer, in the order it saw them.
type Seen = Arc<Mutex<Vec<Option<SessionZid>>>>;

/// A subscriber of `session` on `demo/t/**` that keeps the link peer of each sample.
fn subscribing(session: &dyn SessionEngine) -> Seen {
    let seen = Seen::default();
    let into = seen.clone();
    session
        .declare_entity_on_wire(
            "demo/t/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &dyn SampleView| {
                    into.lock().unwrap().push(sample.link_peer());
                }),
            },
        )
        .expect("the session declares the subscriber");
    seen
}

/// A queryable of `session` on `demo/t/**` that keeps the link peer of each query and answers it.
fn answering(session: &dyn SessionEngine) -> Seen {
    let seen = Seen::default();
    let into = seen.clone();
    session
        .declare_entity_on_wire(
            "demo/t/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Queryable {
                complete: false,
                history: false,
                allowed_origin: Locality::Any,
                sink: QueryableSink::shared(
                    move |query: &dyn QueryView, out: &mut dyn ReplyOut, _: &dyn QueryHolder| {
                        into.lock().unwrap().push(query.link_peer());
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            "demo/t/answer",
                            b"answer",
                        ))
                        .expect("a reply on a key under the query's");
                    },
                ),
            },
        )
        .expect("the engine has queryables in this build");
    seen
}

/// A get of `opts` on `demo/t/*` asked of `session`, run until it ends: the link peer of each
/// reply it was handed.
fn asking(sim: &Sim, session: &dyn SessionEngine, opts: &QueryOptions) -> Vec<Option<SessionZid>> {
    struct End(Arc<Mutex<bool>>);
    impl Drop for End {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = true;
        }
    }
    let seen = Seen::default();
    let ended = Arc::new(Mutex::new(false));
    let end = End(ended.clone());
    let into = seen.clone();
    session
        .get(
            wz_capi_port::GetAsk {
                keyexpr: "demo/t/*",
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(opts),
            },
            None,
            ReplyCallback::shared(move |view: &dyn ReplyView| {
                let _held = &end;
                into.lock().unwrap().push(view.link_peer());
            }),
        )
        .expect("the engine asks a get");
    sim.turns_until("the get to end", || *ended.lock().unwrap());
    let seen = seen.lock().unwrap().clone();
    seen
}

/// A sample a client put, a query it asked and the reply it was answered with each name the node
/// at the far end of their link: the client at the listener, the listener at the client. Run
/// under each seed of `SEEDS`. Turned red by a delivery that does not state its face's peer
/// (`hand_lent_push_held`, `hand_query`, `hand_reply` without `link_peer_of`), by a reply named
/// only after the admission that holds it for the get's consolidation (the get asks under its
/// default, which holds the latest reply of each key until its end), or by one that states this
/// session's own zid.
#[test]
fn a_message_names_the_node_at_the_far_end_of_its_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = world_listening(&sim, |_| {});
        let client = world_client(&sim, &at, 3, 0xc1);
        sim.turns_until("the node to hold the face", || listener.faces_up() == 1);
        let heard = subscribing(&*listener);
        let asked = answering(&*listener);
        sim.turns_to_rest();
        client
            .publish_on_wire_all(
                "demo/t/put",
                &WireKey::literal(),
                b"p",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        sim.turns_until("the sample to arrive", || !heard.lock().unwrap().is_empty());
        assert_eq!(
            *heard.lock().unwrap(),
            vec![node(0xc1)],
            "the client's sample"
        );
        let mut remote = QueryOptions::get();
        remote.allowed_destination = Locality::Remote;
        assert_eq!(
            asking(&sim, &*client, &remote),
            vec![node(0xa1)],
            "the listener's reply names the listener"
        );
        assert_eq!(
            *asked.lock().unwrap(),
            vec![node(0xc1)],
            "the client's query"
        );
    });
}

/// A query the session asks of its own queryable came over no link and names no node, beside the
/// peer's that names its client. The CONTROL is the peer's query. Turned red by a local leg that
/// states a face's peer.
#[cfg(feature = "local-queryable")]
#[test]
fn a_query_of_the_sessions_own_names_no_link_peer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = super::listen::world_listening_delivering(&sim, |_| {});
        let client = world_client(&sim, &at, 3, 0xc1);
        sim.turns_until("the node to hold the face", || listener.faces_up() == 1);
        let asked = answering(&*listener);
        sim.turns_to_rest();
        let mut remote = QueryOptions::get();
        remote.allowed_destination = Locality::Remote;
        let _ = asking(&sim, &*client, &remote);
        assert_eq!(
            *asked.lock().unwrap(),
            vec![node(0xc1)],
            "CONTROL: the client's"
        );
        let mut local = QueryOptions::get();
        local.allowed_destination = Locality::SessionLocal;
        assert_eq!(
            asking(&sim, &*listener, &local),
            vec![None],
            "its own reply"
        );
        assert_eq!(
            *asked.lock().unwrap(),
            vec![node(0xc1), None],
            "its own query names no link"
        );
    });
}
