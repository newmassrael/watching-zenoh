// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one program thread does reaches the wire in the order it did it, while another thread
//! sends beside it: a key expression the thread declares is told to the link before a put the
//! thread makes next names it by its id. No order is kept between two threads' calls, as in
//! zenoh-pico, whose calls each take the session's lock to copy what they send, let it go and
//! then send (`vendor/zenoh-pico/src/session/interest.c` @
//! `_z_resource_slist_t *res_list = _z_resource_slist_clone(zn->_local_resources);`), so two
//! threads' sends meet only at the transmit lock.
//!
//! The session dials the router stand-in in the simulated world, whose network loses nothing a
//! test does not have it lose. Over a host's datagram socket the same puts are each answered as
//! sent and some never arrive, where the reader is off its core for as long as its socket's buffer
//! fills: the system drops them, and says so to neither end.

/// The two threads' schedules, run by the model checker in the simulated world.
mod searches {
    use wz_capi_port::{KeyHold, PeerLists, SessionApi, SessionDrive, WireKey};
    use wz_host_sync::model::scope;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::wire_id::ExprId;

    use super::super::sim::every_schedule;
    use super::super::{held_mapping, CatchAll};

    /// The key expressions the ordered thread declares, each followed by a put on its id.
    const KEYS: [&str; 2] = ["order/key/0", "order/key/1"];
    /// The puts the other thread makes on a key of its own meanwhile: one, which a schedule places
    /// before, between and after each send of the ordered thread.
    const BESIDE: usize = 1;

    /// A blocking put that reaches the session's peers alone.
    fn blocking() -> PublishOptions<'static> {
        PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block)
    }

    /// A thread that declares each of [`KEYS`] and puts on its id next, beside a thread that puts
    /// on a key of its own, reaches the router in its own order in every schedule: each put arrives
    /// after the declaration it names, and the puts in the order they were made. What the threads
    /// sent is on the wire as they return, with no read of the session in between. CONTROL: every
    /// put of both threads arrived. Turned red by a declaration whose write a later send of its
    /// thread can overtake (one left to another thread or to the read to write).
    #[test]
    fn one_threads_declaration_reaches_the_wire_before_its_next_put_beside_another_thread() {
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            assert!(
                !engine.peer_identities().is_empty(),
                "CONTROL: the session is up with the router"
            );
            let put = |key: &str, wire: &WireKey, payload: &[u8]| {
                engine
                    .publish_on_wire_all(key, wire, payload, &blocking())
                    .expect("a blocking put the link carries");
            };
            let held: Vec<(KeyHold, ExprId)> = scope(|threads| {
                let ordered = threads.spawn(|| {
                    KEYS.map(|key| {
                        let hold = engine
                            .acquire_keyexpr(key)
                            .expect("room for a key expression declaration");
                        let id = held_mapping(&hold);
                        put(key, &WireKey::aliased(id, None), b"after");
                        (hold, id)
                    })
                });
                let beside = threads.spawn(|| {
                    for n in 0..BESIDE {
                        put("order/beside", &WireKey::literal(), &n.to_le_bytes());
                    }
                });
                beside.join();
                ordered.join().into()
            });
            sim.turns_to_rest();
            let ids: Vec<ExprId> = held.iter().map(|(_, id)| *id).collect();
            assert_eq!(
                router.seen(|seen| seen.pushes),
                KEYS.len() + BESIDE,
                "CONTROL: every put of both threads arrived"
            );
            assert_eq!(
                router.seen(|seen| seen.undeclared_pushes.clone()),
                Vec::<ExprId>::new(),
                "a put reached the router before the declaration its thread made first"
            );
            let named: Vec<ExprId> = router.seen(|seen| {
                let ids_of = seen.push_keys.iter().map(|(id, _)| *id);
                ids_of.filter(|id| ids.contains(id)).collect()
            });
            assert_eq!(
                named, ids,
                "the puts on declared ids reached the router out of their thread's order"
            );
            for (hold, _) in held {
                hold.release(&*engine);
            }
            SessionDrive::close(&*engine);
        });
    }
}
