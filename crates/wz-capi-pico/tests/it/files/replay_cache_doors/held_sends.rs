// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put a thread of the test's own makes while the replay cache's answer is under way on the
//! program's thread: the other thread is what the test is about, so it runs apart from the parent
//! file's tests, which run on one thread. The sessions are the simulated world's, as there.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use wz_capi_pico::replay_publisher::{
    zext_replay_publisher_get_phase, zext_replay_publisher_loan, zext_replay_publisher_put,
    ZEXT_REPLAY_DEFERRED, ZEXT_REPLAY_SEND_EVENT, ZEXT_REPLAY_SERVING_IDLE,
};
use wz_capi_pico::Z_OK;

use super::{config_under, frame, messages_in, replays, told, Listener, Peer, Told};
use crate::streams::Streams;
use crate::world::World;

/// Under `replay-serve-holds-sends = on` what another thread puts while the cache answers is held
/// for the link of the answer, and is on it after the answer's final: a peer that has the final has the
/// whole answer, and what comes after it is live. The send of the answer's first reply goes on only
/// once the put is told what it did, so the answer is under way whatever the threads do; the put may
/// wait for that send, as each does of a session whose links share a send lock. The CONTROL is what the
/// put was told, that it is held. Turned red by a cache that sends what it held as its queryable's callback returns,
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
        let cache = core::ptr::from_ref(&peer.cache) as usize;
        let dispatched = Arc::new(AtomicU8::new(u8::MAX));
        let putting: Arc<Mutex<Option<JoinHandle<()>>>> = Arc::default();
        let (told_of, thread) = (Arc::clone(&dispatched), Arc::clone(&putting));
        streams.before_each_send(move |bytes| {
            let replies = |message: &NetworkMessage| matches!(message, NetworkMessage::Response(_));
            let mut thread = thread.lock().unwrap();
            if thread.is_some() || !messages_in(bytes).iter().any(replies) {
                return;
            }
            let dispatch = Arc::clone(&told_of);
            *thread = Some(std::thread::spawn(move || {
                let bytes = frame(4);
                let put = zext_replay_publisher_put(
                    zext_replay_publisher_loan(cache as *const _),
                    0,
                    40,
                    bytes.as_ptr(),
                    bytes.len(),
                    ZEXT_REPLAY_SEND_EVENT,
                    dispatch.as_ptr(),
                );
                assert_eq!(put, Z_OK);
            }));
            while told_of.load(Ordering::Acquire) == u8::MAX {
                std::thread::yield_now();
            }
        });
        peer.serve();
        let got = listener.wait(&world, "the answer and what was held", |got| got.len() >= 4);
        let thread = putting.lock().unwrap().take();
        thread.expect("a reply was sent").join().expect("it puts");
        assert_eq!(
            dispatched.load(Ordering::Acquire),
            ZEXT_REPLAY_DEFERRED,
            "CONTROL: the answer was under way"
        );
        let counters: Vec<u64> = got.iter().map(|g| g.counter).collect();
        assert_eq!(counters, [1, 2, 3, 4]);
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
