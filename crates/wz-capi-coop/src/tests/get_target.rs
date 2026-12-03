// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get addressed to one node (`QueryOptions::target_peer`), asked by the engine's `get-to-peer`:
//! one leg, on the face whose peer is that node, none of the session's own queryables, and nobody
//! where no face reaches the node.

use std::sync::{Arc, Mutex};

use wz_capi_port::{QueryHolder, QueryableSink, ReplyCallback, SessionEngine, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{QueryView, ReplyOut};
use wz_session_core::reply_sink::ReplyView;

use super::listen::{world_client, world_listening};
use super::sim::{each_seed, Sim};

/// Declare on `session` a queryable on `demo/t/**` that answers on `key`.
fn answering(session: &dyn SessionEngine, key: &'static str) {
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
                    move |_query: &dyn QueryView,
                          out: &mut dyn ReplyOut,
                          _holder: &dyn QueryHolder| {
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            key, b"answer",
                        ))
                        .expect("a reply on a key under the query's");
                    },
                ),
            },
        )
        .expect("the engine has queryables in this build");
}

/// A get of `opts` on `demo/t/*` asked of `session`, run until it ends: how many legs it issued
/// and the keys of the replies it was handed, sorted.
fn ask(sim: &Sim, session: &dyn SessionEngine, opts: &QueryOptions) -> (usize, Vec<String>) {
    struct End(Arc<Mutex<bool>>);
    impl Drop for End {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = true;
        }
    }
    let replies = Arc::new(Mutex::new(Vec::<String>::new()));
    let ended = Arc::new(Mutex::new(false));
    let end = End(ended.clone());
    let into = replies.clone();
    let issued = session
        .get(
            wz_capi_port::GetAsk {
                keyexpr: "demo/t/*",
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(opts),
            },
            None,
            ReplyCallback::shared(move |view: &dyn ReplyView| {
                let _held = &end;
                into.lock().unwrap().push(view.keyexpr().to_owned());
            }),
        )
        .expect("the engine asks an addressed get");
    sim.turns_until("the get to end", || *ended.lock().unwrap());
    let mut answers = replies.lock().unwrap().clone();
    answers.sort();
    (issued, answers)
}

/// A get addressed to the node of one of two faces asks that face alone and is answered by that
/// node alone; one addressed to a node no face reaches asks nobody and ends with no reply, never
/// widened. The CONTROL is the same get addressed to no node: a leg for each face and both
/// answers. Run under each seed of `SEEDS`. Turned red by a walk of the faces that reads no
/// target (`Core::next_face_on` without `Reach::reaches_peer`), or a reach of a get that keeps
/// none (`Reach::of_query`).
#[test]
fn an_addressed_get_asks_the_face_of_its_node_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = world_listening(&sim, |_| {});
        let first = world_client(&sim, &at, 3, 0xc1);
        let second = world_client(&sim, &at, 4, 0xc2);
        sim.turns_until("the node to hold both faces", || listener.faces_up() == 2);
        answering(&*first, "demo/t/first");
        answering(&*second, "demo/t/second");
        sim.turns_to_rest();
        let remote = || {
            let mut opts = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            opts
        };
        assert_eq!(
            ask(&sim, &*listener, &remote()),
            (
                2,
                vec!["demo/t/first".to_owned(), "demo/t/second".to_owned()]
            ),
            "CONTROL: a leg for each face"
        );
        assert_eq!(
            ask(&sim, &*listener, &remote().with_target_peer([0xc2; 4])),
            (1, vec!["demo/t/second".to_owned()]),
            "one leg, to the face of the node addressed"
        );
        assert_eq!(
            ask(&sim, &*listener, &remote().with_target_peer([0xc9; 4])),
            (0, Vec::new()),
            "a node no face reaches is asked nothing"
        );
    });
}

/// A get addressed to one node asks none of the session's own queryables, whatever its
/// destination admits. The CONTROL is the same get addressed to no node, which the session's own
/// queryable answers beside the peer. Turned red by an addressed get that asks the session's own
/// queryables (`Reach::addresses_a_node` not read where the own leg is taken).
#[cfg(feature = "local-queryable")]
#[test]
fn an_addressed_get_asks_none_of_the_sessions_own_queryables() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = super::listen::world_listening_delivering(&sim, |_| {});
        let peer = world_client(&sim, &at, 3, 0xc1);
        sim.turns_until("the node to hold the face", || listener.faces_up() == 1);
        answering(&*peer, "demo/t/peer");
        answering(&*listener, "demo/t/own");
        sim.turns_to_rest();
        let (_, answers) = ask(&sim, &*listener, &QueryOptions::get());
        assert_eq!(
            answers,
            vec!["demo/t/own".to_owned(), "demo/t/peer".to_owned()],
            "CONTROL: the session's own queryable and the peer's"
        );
        let (_, answers) = ask(
            &sim,
            &*listener,
            &QueryOptions::get().with_target_peer([0xc1; 4]),
        );
        assert_eq!(answers, vec!["demo/t/peer".to_owned()]);
    });
}
