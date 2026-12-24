// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put a thread of the test's own makes while the replay cache's answer is under way on the
//! program's thread: the other thread is what the test is about, so it runs apart from the parent
//! file's tests, which run on one thread. The sessions are the simulated world's, as there.

use std::sync::{Arc, Mutex};

use wz_capi_pico::replay_publisher::{
    zext_replay_publisher_get_phase, zext_replay_publisher_loan, zext_replay_publisher_put,
    ZEXT_REPLAY_DEFERRED, ZEXT_REPLAY_SEND_EVENT, ZEXT_REPLAY_SERVING_IDLE,
};
use wz_capi_pico::Z_OK;

use super::{config_under, frame, messages_in, replays, told, Listener, Peer, Told};
use crate::streams::Streams;
use crate::world::World;

/// Under `replay-serve-holds-sends = on` what another thread puts while the cache answers is held,
/// and is on the link after the answer's final: a peer that has the final has the whole answer,
/// and what comes after it is live. The put is made inside the send of the answer's first reply,
/// so the answer is under way whatever the threads do. The CONTROL is what the put was told, that
/// it is held. Turned red by a cache that sends what it held as its queryable's callback returns,
/// which is before the query's final.
#[test]
fn what_is_put_while_an_answer_runs_is_on_the_link_after_its_final() {
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::policy::ReplayServeHoldsSends;
    use wz_session_core::policy_binding::PolicyValue;

    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above; the cache outlives the thread that puts on it, which the send
    // joins.
    unsafe {
        let held = config_under(&[(c"replay-serve-holds-sends", c"on")]);
        if !ReplayServeHoldsSends::DOMAIN.contains(ReplayServeHoldsSends::On) {
            assert!(
                held.is_none(),
                "a value the build's domain leaves out is refused"
            );
            return;
        }
        let mut cfg = held.expect("the build's domain holds the value");
        let listener = Listener::listen(&world, &streams);
        streams.record_next();
        let session = streams.open_dialling(&world, &mut cfg);
        world.until("the dialler's link to come up", || {
            world.faces_up(&session) > 0
        });
        let peer = Peer::on(session);
        for counter in 1..=3 {
            peer.record(counter, counter * 10);
        }
        let dispatched = Arc::new(Mutex::new(Vec::new()));
        let cache = core::ptr::from_ref(&peer.cache) as usize;
        let noted = Arc::clone(&dispatched);
        streams.before_each_send(move |bytes| {
            let replies = |message: &NetworkMessage| matches!(message, NetworkMessage::Response(_));
            if !noted.lock().unwrap().is_empty() || !messages_in(bytes).iter().any(replies) {
                return;
            }
            let noted = Arc::clone(&noted);
            std::thread::spawn(move || {
                for counter in 4..=5u64 {
                    let bytes = frame(counter);
                    let mut dispatch = u8::MAX;
                    assert_eq!(
                        zext_replay_publisher_put(
                            zext_replay_publisher_loan(cache as *const _),
                            0,
                            counter * 10,
                            bytes.as_ptr(),
                            bytes.len(),
                            ZEXT_REPLAY_SEND_EVENT,
                            &mut dispatch,
                        ),
                        Z_OK
                    );
                    noted.lock().unwrap().push(dispatch);
                }
            })
            .join()
            .expect("the thread puts");
        });
        peer.serve();
        let got = listener.wait(&world, "the answer and what was held", |got| got.len() >= 5);
        assert_eq!(
            *dispatched.lock().unwrap(),
            [ZEXT_REPLAY_DEFERRED, ZEXT_REPLAY_DEFERRED],
            "CONTROL: the answer was under way"
        );
        let counters: Vec<u64> = got.iter().map(|g| g.counter).collect();
        assert_eq!(counters, [1, 2, 3, 4, 5]);
        assert_eq!(replays(&got), [1, 2, 3]);
        assert_eq!(
            zext_replay_publisher_get_phase(zext_replay_publisher_loan(&peer.cache)),
            ZEXT_REPLAY_SERVING_IDLE,
            "what was held is sent"
        );
        let mut wrote: Vec<Told> = told(&streams).concat();
        wrote.retain(|told| matches!(told, Told::Reply | Told::Final | Told::Put));
        wrote.dedup();
        assert_eq!(
            wrote,
            [Told::Reply, Told::Final, Told::Put],
            "the replies, their final, and then what was held"
        );
        listener.finish(&world);
        peer.finish(&world);
    }
}
