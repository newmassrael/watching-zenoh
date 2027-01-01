// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A droppable put that finds a link's send place, or the send lock its links share, held by
//! another thread's send waits for its turn there and goes out, and is dropped where that send
//! finds the link full: what it does not wait for is the link's room.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{FanoutError, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::HeldPublishDrop;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
#[cfg(any(wz_face_places, wz_in_place, wz_one_lock))]
use wz_session_core::session_init_params::HeldDrop;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;

use super::listen::{counting, world_client, world_listener_under};
use super::sim::{HandedSession, IpEngine, Sim, SESSION_HOST};

/// The key the listener puts to its clients on.
const DOWN: &str = "demo/turn/down";

/// `session`'s put on [`DOWN`] to its links under `congestion`.
fn put(session: &IpEngine, congestion: CongestionControl) -> Result<usize, FanoutError> {
    put_of(session, b"v", congestion)
}

/// [`put`] of `payload`.
fn put_of(
    session: &IpEngine,
    payload: &[u8],
    congestion: CongestionControl,
) -> Result<usize, FanoutError> {
    session.publish_on_wire_all(
        DOWN,
        &WireKey::literal(),
        payload,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    )
}

/// Hold what a send to `listener`'s first client holds on this thread while `held` runs: the send
/// place of its face, the send lock its faces share, or the session's one lock.
fn holding(listener: &IpEngine, held: impl FnOnce()) {
    #[cfg(wz_face_places)]
    listener
        .holding_the_send_place_of(0, held)
        .expect("the client's face holds its link at the first place");
    #[cfg(wz_send_lock)]
    listener.holding_the_send_lock_awaited(|_| held());
    #[cfg(wz_one_lock)]
    listener.holding_as_a_send_on(0, held);
}

/// How many puts of `session` found a send place, the send lock or the session's one lock held.
fn found_held(session: &IpEngine) -> usize {
    session.takes.puts_found_held.load(Ordering::SeqCst)
}

/// How many messages the links of `session` say they lost.
#[cfg(all(feature = "link-facts", wz_face_places))]
fn lost(session: &IpEngine) -> u64 {
    wz_capi_port::SessionApi::session_link_counts(session).messages_lost_this_life
}

/// A listener under `held-publish-drop = drop` that waits `wait_us` before it drops, with the
/// clients linked to it and what each heard on [`DOWN`].
struct Linked {
    #[cfg(any(wz_lays_puts, wz_in_place, wz_one_lock))]
    endpoint: String,
    listener: HandedSession,
    clients: Vec<HandedSession>,
    heard: Vec<Arc<AtomicUsize>>,
}

impl Linked {
    fn up(sim: &Sim, clients: u8, drop: HeldPublishDrop, wait_us: Option<u64>) -> Self {
        Self::up_under(sim, clients, drop, |queue| {
            if let Some(wait_us) = wait_us {
                queue.wait_before_drop_us = wait_us;
            }
        })
    }

    /// [`Self::up`], the listener's queue as `queue` leaves it.
    fn up_under(
        sim: &Sim,
        clients: u8,
        drop: HeldPublishDrop,
        queue: impl FnOnce(&mut TxQueueConf),
    ) -> Self {
        Self::up_with(sim, clients, drop, |config| queue(&mut config.tx_queue))
    }

    /// [`Self::up`], the listener's configuration as `configure` leaves it.
    fn up_with(
        sim: &Sim,
        clients: u8,
        drop: HeldPublishDrop,
        configure: impl FnOnce(&mut super::Stated),
    ) -> Self {
        let (engine, endpoint) = world_listener_under(
            sim,
            SESSION_HOST,
            |config| {
                config.max_faces = clients.into();
                // The queue whose put waits behind another thread's wait for room.
                #[cfg(any(wz_in_place, wz_one_lock))]
                {
                    config.tx_queue.held_drop = HeldDrop::WaitThenTell;
                }
                configure(config);
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_held_publish_drop(drop)
                    .expect("the test build's domain holds every value");
                // Read by a put that states a retry alone.
                #[cfg(feature = "admission-retry")]
                policy
                    .select_publisher_admission_retry(
                        wz_session_core::policy::PublisherAdmissionRetry::On,
                    )
                    .expect("the test build's domain holds every value");
                // Nothing to a put to the links alone, which every put of [`put_of`] is.
                #[cfg(feature = "local-subscriber")]
                policy
                    .select_local_subscriber(true.into())
                    .expect("the test build's domain holds every value");
                policy
            },
        );
        let listener = sim.hand(engine);
        // One after another, so a client's link lies at the place of its number.
        let clients: Vec<HandedSession> = (0..clients)
            .map(|n| {
                let client = world_client(sim, &endpoint, 3 + n, 0xc1 + n);
                sim.turns_until("the client's face", || {
                    listener.faces_up() == usize::from(n) + 1
                });
                client
            })
            .collect();
        let heard = clients
            .iter()
            .map(|client| counting(client, "demo/turn/down/**"))
            .collect();
        sim.turns_to_rest();
        Self {
            #[cfg(any(wz_lays_puts, wz_in_place, wz_one_lock))]
            endpoint,
            listener,
            clients,
            heard,
        }
    }

    /// What each client heard, once the world rests.
    fn heard(&self, sim: &Sim) -> Vec<usize> {
        sim.turns_to_rest();
        self.heard
            .iter()
            .map(|heard| heard.load(Ordering::SeqCst))
            .collect()
    }
}

/// The orders of the two threads, searched by the model checker (`wz_host_sync::model`).
mod searches {
    #[cfg(any(wz_face_places, wz_in_place, wz_one_lock))]
    use super::super::sim::in_one_order;
    use super::super::sim::{drawn_schedules, every_schedule};
    use super::*;
    use wz_host_sync::model::scope;
    #[cfg(wz_face_places)]
    use wz_host_sync::model::{stand_back_after, stood_back};
    use wz_host_sync::Parker;

    /// A counter one search adds to over its schedules.
    fn counted() -> (Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        (count.clone(), count)
    }

    /// A droppable put beside another thread's put, one that may not be dropped or a droppable one,
    /// is sent, and so is the other, in every order of the two. CONTROL: a schedule in which a put
    /// found the link's place held. Turned red by a put dropped at a held place
    /// (`Session::place_in_turn` in `Session::tried_place_of`), or at a held send lock
    /// (`Session::send_to_publish`).
    #[test]
    fn a_droppable_put_beside_another_put_is_sent() {
        for beside in [CongestionControl::Block, CongestionControl::Drop] {
            let (held, seen) = counted();
            every_schedule(move |sim| {
                let world = Linked::up(sim, 1, HeldPublishDrop::EveryFace, None);
                let listener: &IpEngine = &world.listener;
                scope(|threads| {
                    let other = threads.spawn(|| put(listener, beside));
                    let own = put(listener, CongestionControl::Drop);
                    assert!(own.is_ok(), "the droppable put beside it: {own:?}");
                    let other = other.join();
                    assert!(other.is_ok(), "the put beside it: {other:?}");
                });
                seen.fetch_add(found_held(listener), Ordering::SeqCst);
                assert_eq!(world.heard(sim), [2], "both are heard");
            });
            assert!(
                held.load(Ordering::SeqCst) > 0,
                "CONTROL: a schedule in which a put found the place held"
            );
        }
    }

    /// With three links, a droppable put beside another reaches each of them once, under each
    /// value of `held-publish-drop`. CONTROL: a schedule in which it found a place held. Turned
    /// red by a link passed over, or every link, for a place another send holds.
    #[test]
    fn a_droppable_put_to_three_links_beside_another_put_reaches_each() {
        for drop in [HeldPublishDrop::HeldFaces, HeldPublishDrop::EveryFace] {
            let (held, seen) = counted();
            drawn_schedules(move |sim| {
                let world = Linked::up(sim, 3, drop, None);
                let listener: &IpEngine = &world.listener;
                scope(|threads| {
                    let other = threads.spawn(|| put(listener, CongestionControl::Block));
                    let own = put(listener, CongestionControl::Drop);
                    assert!(own.is_ok(), "the droppable put beside it: {own:?}");
                    let other = other.join();
                    assert!(other.is_ok(), "the put beside it: {other:?}");
                });
                seen.fetch_add(found_held(listener), Ordering::SeqCst);
                assert_eq!(world.heard(sim), [2, 2, 2], "each link carries both");
            });
            assert!(
                held.load(Ordering::SeqCst) > 0,
                "CONTROL: a schedule in which the put found a place held"
            );
        }
    }

    /// A droppable put made in a subscriber's callback while another thread sends on the link is
    /// sent: only the thread that holds the place is answered at once. CONTROL: a schedule in
    /// which it found the place held. Turned red by a callback's put that does not wait its turn.
    #[test]
    fn a_droppable_put_in_a_callback_beside_another_put_is_sent() {
        let (held, seen) = counted();
        every_schedule(move |sim| {
            let world = Linked::up(sim, 1, HeldPublishDrop::EveryFace, None);
            let session = crate::EngineHold::downgrade(world.listener.holder());
            let (calls, called) = counted();
            let (refused, told) = counted();
            world
                .listener
                .declare_entity_on_wire(
                    "demo/turn/up",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            let engine = session.upgrade().expect("the test holds the session");
                            if put(&engine, CongestionControl::Drop).is_err() {
                                told.fetch_add(1, Ordering::SeqCst);
                            }
                            called.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the listener declares the subscriber");
            sim.turns_to_rest();
            world.clients[0]
                .publish_on_wire_all(
                    "demo/turn/up",
                    &WireKey::literal(),
                    b"v",
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("the client's put is sent");
            let listener: &IpEngine = &world.listener;
            scope(|threads| {
                let other = threads.spawn(|| put(listener, CongestionControl::Block));
                sim.turns_until("the callback", || calls.load(Ordering::SeqCst) == 1);
                let other = other.join();
                assert!(other.is_ok(), "the put beside the callback: {other:?}");
            });
            seen.fetch_add(found_held(listener), Ordering::SeqCst);
            assert_eq!(refused.load(Ordering::SeqCst), 0, "the callback's put");
            assert_eq!(world.heard(sim), [2], "both are heard");
        });
        assert!(
            held.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the callback's put found the place held"
        );
    }

    /// A droppable put whose turn comes after its holder found the link full is dropped behind that
    /// send's wait for room, where its queue drops at once there (`HeldDrop::DropAtOnce`), and answers
    /// while the wait goes on: on the full link alone under `held-faces`, and on every link under
    /// `every-face`. Its holder waits until the put answered, so a put that waited for that room would
    /// spend its whole wait, which here no run of the search is long enough for.
    /// CONTROL: a schedule in which the put found the place held, and one in which it was dropped.
    /// Turned red by a turn taken without a look at the link's line (`LinkRooms::behind` in
    /// `Session::leg_place_of`). Where the faces share a send lock the put's passes read each line
    /// under it, as those of a put that found it free do.
    #[cfg(wz_face_places)]
    #[test]
    fn a_droppable_put_whose_holder_comes_to_wait_for_room_is_dropped() {
        for drop in [HeldPublishDrop::HeldFaces, HeldPublishDrop::EveryFace] {
            let (held, seen) = counted();
            let (missed, lost) = counted();
            drawn_schedules(move |sim| {
                let world = Linked::up_under(sim, 3, drop, |queue| {
                    queue.held_drop = HeldDrop::DropAtOnce;
                });
                let listener: &IpEngine = &world.listener;
                let answered = Parker::new();
                let own = scope(|threads| {
                    let holder = threads.spawn(|| {
                        listener
                            .holding_then_waiting_on(0, || answered.park())
                            .expect("a client's face holds its link at the first place");
                    });
                    let own = put(listener, CongestionControl::Drop);
                    answered.unpark();
                    holder.join();
                    own
                });
                let heard = world.heard(sim);
                if heard == [1, 1, 1] {
                    assert!(own.is_ok(), "sent before the link was full: {own:?}");
                } else {
                    let left = match drop {
                        HeldPublishDrop::HeldFaces => [0, 1, 1],
                        HeldPublishDrop::EveryFace => [0, 0, 0],
                    };
                    assert_eq!(heard, left, "dropped behind the wait, {own:?}");
                    if drop == HeldPublishDrop::EveryFace {
                        assert_eq!(own, Err(FanoutError::HeldConduit), "and told");
                    }
                    lost.fetch_add(1, Ordering::SeqCst);
                }
                seen.fetch_add(found_held(listener), Ordering::SeqCst);
            });
            assert!(
                held.load(Ordering::SeqCst) > 0,
                "CONTROL: a schedule in which the put found the place held"
            );
            assert!(
                missed.load(Ordering::SeqCst) > 0,
                "CONTROL: a schedule in which the put was dropped"
            );
        }
    }

    /// A droppable put another send comes to stand ahead of, wherever the put stood as that send came,
    /// never stands in line behind it, where its queue drops at once there: it is sent to the link,
    /// or dropped on it. The put's thread stands back after each number of the points it passes, and the
    /// send takes the link's place, stands in its line and lets go meanwhile. CONTROL: an order in which
    /// the put was dropped, and one in which it was sent. Turned red by a put that judges the line before
    /// it holds the link's place and not again: one that found the line empty and then the place free is
    /// passed over (`Session::passes_over_owing`) and waits its whole wait.
    #[cfg(wz_face_places)]
    #[test]
    fn a_droppable_put_never_stands_in_line_where_its_queue_drops_at_once() {
        /// What the put waits at most, so that one that waits ends its run.
        const WAIT_US: u64 = 5_000;
        let mut waited = Vec::new();
        for drop in [HeldPublishDrop::HeldFaces, HeldPublishDrop::EveryFace] {
            let (mut sent, mut dropped) = (0, 0);
            for points in 0.. {
                let (stood, heard, held, behind) = in_one_order(move |sim| {
                    let world = Linked::up_under(sim, 1, drop, |queue| {
                        queue.held_drop = HeldDrop::DropAtOnce;
                        queue.wait_before_drop_us = WAIT_US;
                    });
                    let listener: &IpEngine = &world.listener;
                    let answered = Parker::new();
                    let stood = scope(|threads| {
                        let ahead = threads.spawn(|| {
                            listener
                                .holding_then_waiting_on(0, || answered.park())
                                .expect("the client's face holds its link at the first place");
                        });
                        stand_back_after(points, 0);
                        let _ = put(listener, CongestionControl::Drop);
                        let stood = stood_back();
                        answered.unpark();
                        ahead.join();
                        stood
                    });
                    let behind = listener.takes.passed_behind.load(Ordering::SeqCst);
                    (stood, world.heard(sim)[0], found_held(listener), behind)
                });
                if !stood {
                    break;
                }
                sent += heard;
                dropped += 1 - heard;
                if behind != 0 {
                    waited.push((drop, points, held));
                }
            }
            assert!(
                sent > 0 && dropped > 0,
                "CONTROL: {sent} sent, {dropped} dropped"
            );
        }
        assert!(
            waited.is_empty(),
            "stood in line where it stood back after (points, places found held): {waited:?}"
        );
    }

    /// A droppable put beside a send that finds one of two links full and waits there for its room is
    /// heard by both where it waits behind that send, in every order of the two threads; where
    /// it is dropped there at once, the peer that did not hear it is one the link counts, and the
    /// put is answered as sent, the other having it. CONTROL: an order in which it was dropped.
    /// Turned red by a put dropped behind a wait whatever its queue states, or by a drop there that
    /// no link counts.
    #[cfg(all(feature = "link-facts", wz_face_places))]
    #[test]
    fn a_droppable_put_beside_a_wait_for_room_is_heard_or_counted() {
        const ROOM_AFTER_NS: u64 = 10_000_000;
        for held_drop in [HeldDrop::WaitThenTell, HeldDrop::DropAtOnce] {
            let (missed, counts) = counted();
            drawn_schedules(move |sim| {
                let world = Linked::up_under(sim, 2, HeldPublishDrop::HeldFaces, |queue| {
                    queue.held_drop = held_drop;
                });
                let listener: &IpEngine = &world.listener;
                let own = scope(|threads| {
                    let other = threads.spawn(|| {
                        listener
                            .holding_then_waiting_on(0, || {
                                Parker::new().park_timeout_ns(ROOM_AFTER_NS)
                            })
                            .expect("a client's face holds its link at the first place");
                    });
                    let own = put(listener, CongestionControl::Drop);
                    other.join();
                    own
                });
                assert!(
                    own.is_ok(),
                    "{held_drop:?}: the other link took it: {own:?}"
                );
                let lost = lost(listener);
                if held_drop.waits() {
                    assert_eq!(lost, 0, "{held_drop:?}");
                }
                let first = 1 - usize::try_from(lost).expect("one put is lost once");
                assert_eq!(world.heard(sim), [first, 1], "{held_drop:?}");
                counts.fetch_add(1 - first, Ordering::SeqCst);
            });
            assert_eq!(
                missed.load(Ordering::SeqCst) > 0,
                !held_drop.waits(),
                "CONTROL: {held_drop:?}: an order in which the put was dropped"
            );
        }
    }

    /// A droppable put whose link's place a thread holds that runs no more until the put answered is
    /// taken, and heard once that thread lets go: whoever holds a place keeps no other thread's put
    /// out by not running. So is one behind a put that may not be dropped, in the order they were made
    /// on each link. CONTROL: a schedule in which the put found the place held. Turned red by a put
    /// that a held place drops at the end of its wait (`Session::place_in_turn`).
    #[cfg(all(feature = "link-facts", wz_lays_puts))]
    #[test]
    fn a_droppable_put_whose_holder_runs_no_more_is_heard_once_it_lets_go() {
        for drop in [HeldPublishDrop::HeldFaces, HeldPublishDrop::EveryFace] {
            let (held, seen) = counted();
            drawn_schedules(move |sim| {
                let world = Linked::up(sim, 2, drop, Some(1_000));
                let listener: &IpEngine = &world.listener;
                let (taken, answered) = (Parker::new(), Parker::new());
                scope(|threads| {
                    let holder = threads.spawn(|| {
                        holding(listener, || {
                            taken.unpark();
                            answered.park();
                        });
                    });
                    taken.park();
                    let own = put(listener, CongestionControl::Drop);
                    answered.unpark();
                    holder.join();
                    assert!(
                        own.is_ok(),
                        "{drop:?}: behind a thread that stands: {own:?}"
                    );
                });
                seen.fetch_add(found_held(listener), Ordering::SeqCst);
                assert_eq!(world.heard(sim), [1, 1], "{drop:?}: heard once on each");
                assert_eq!(lost(listener), 0, "{drop:?}");
            });
            assert!(
                held.load(Ordering::SeqCst) > 0,
                "CONTROL: a schedule in which the put found the place held"
            );
        }
    }

    /// A droppable put that finds its link's place taken as the session closes, the place kept past the
    /// put's wait, is heard where it was answered as sent, and told the close otherwise, none answered as
    /// sent counted lost, wherever either of the two threads stands still for a second, and the put's for longer than the
    /// close waits for its links. CONTROL: some order gives each. Turned red by a put laid once the close looked at what lies laid for the last time
    /// (`Session::end_kept_puts`).
    #[cfg(all(feature = "link-facts", wz_lays_puts))]
    #[test]
    fn a_put_kept_out_of_its_links_place_beside_a_close_is_heard_or_told_the_close() {
        const WAIT_US: u64 = 1_000;
        const STILL_NS: u64 = 1_000_000_000;
        // Past all a close waits for its links.
        const PAST_A_CLOSE_NS: u64 = 2_000 * wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;
        let stands = [
            (false, STILL_NS),
            (false, PAST_A_CLOSE_NS),
            (true, STILL_NS),
        ];
        // Off the program's own transport each session sends as one the library drives.
        let drives: &[bool] = match cfg!(feature = "app-transport") {
            true => &[false, true],
            false => &[true],
        };
        for (by_the_library, (close_stands, still_ns)) in drives
            .iter()
            .flat_map(|by| stands.map(|stands| (*by, stands)))
        {
            let mut came_to = [0; 2];
            // The close comes as the put begins to wait for the place, or once its wait is over.
            let (mut after_ns, mut points) = (1, 0);
            loop {
                let (stood, sent) = in_one_order(move |sim| {
                    let world = Linked::up(sim, 1, HeldPublishDrop::HeldFaces, Some(WAIT_US));
                    let listener: &IpEngine = &world.listener;
                    #[cfg(feature = "app-transport")]
                    if by_the_library {
                        listener.driven_by_the_library();
                    }
                    let (own, stood) = scope(|threads| {
                        let mut made = None;
                        holding(listener, || {
                            let own = threads.spawn(|| {
                                if !close_stands {
                                    stand_back_after(points, still_ns);
                                }
                                (put(listener, CongestionControl::Drop), stood_back())
                            });
                            Parker::new().park_timeout_ns(after_ns);
                            let closed = threads.spawn(|| {
                                if close_stands {
                                    stand_back_after(points, still_ns);
                                }
                                wz_capi_port::SessionDrive::close(listener);
                                stood_back()
                            });
                            Parker::new().park_timeout_ns(2 * WAIT_US * 1_000);
                            made = Some((own, closed));
                        });
                        let (own, closed) = made.take().expect("made with the place held");
                        let ((own, stood), closed) = (own.join(), closed.join());
                        (own, if close_stands { closed } else { stood })
                    });
                    let case = format!(
                        "library {by_the_library}, {close_stands} {still_ns} {points} {after_ns}: {own:?}"
                    );
                    let lost = listener.messages_lost_on_the_books();
                    let heard = world.heard(sim)[0];
                    assert_eq!(heard, usize::from(own.is_ok()), "{case}: {lost} lost");
                    // One its link was lost under as it waited is counted there, as told.
                    match own {
                        Ok(_) => assert_eq!(lost, 0, "{case}"),
                        Err(told) => assert_eq!(told, FanoutError::SessionClosed, "{case}"),
                    }
                    (stood, heard != 0)
                });
                came_to[usize::from(sent)] += 1;
                points += 1;
                if !stood {
                    if after_ns > 1 {
                        break;
                    }
                    (after_ns, points) = ((WAIT_US + 1) * 1_000, 0);
                }
            }
            let case =
                format!("library {by_the_library}, the close stands: {close_stands} {still_ns}");
            assert!(
                came_to.iter().all(|runs| *runs > 0),
                "CONTROL: {case}: {came_to:?}"
            );
        }
    }

    /// A droppable put of `payload` made on `listener` by a thread of its own while this one holds the place of
    /// its first client's link and runs no more: it is answered as sent.
    #[cfg(wz_lays_puts)]
    fn laid_beside_a_holder(listener: &IpEngine, payload: &[u8]) {
        scope(|threads| {
            holding(listener, || {
                let other = threads.spawn(|| put_of(listener, payload, CongestionControl::Drop));
                assert_eq!(other.join(), Ok(0), "answered with the place held");
            });
        });
    }

    /// What `client` hears on [`DOWN`]: the first byte of each put and how long it is, and a `q` of no
    /// length for each query, which it answers with nothing.
    #[cfg(wz_lays_puts)]
    fn order_heard(client: &IpEngine) -> Arc<wz_host_sync::Mutex<Vec<(u8, usize)>>> {
        use wz_capi_port::{ListenerAsk, QblId, QueryRow, QueryableSink};
        use wz_session_core::query_sink::QueryRef;

        let heard = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
        let (puts, asked) = (Arc::clone(&heard), Arc::clone(&heard));
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            puts.lock().push((sample.payload[0], sample.payload.len()));
        });
        let answers = QueryableSink::shared(move |_: &QueryRef<'_>, _: QueryRow, _: QblId| {
            asked.lock().push((b'q', 0));
        });
        for ask in [
            ListenerAsk::subscriber(Locality::Any, sink),
            ListenerAsk::queryable(Locality::Remote, false, false, answers),
        ] {
            client
                .declare_entity_on_wire(DOWN, WireKey::literal(), None, ask)
                .expect("the client declares it");
        }
        heard
    }

    /// What a session sends on a link after a put laid for it leaves behind that one: a droppable put, one
    /// that may not be dropped, and a query. Turned red by a send of a link that offers its own first
    /// (`Session::behind_laid` for a put, `Session::stands_behind_laid` for a query).
    #[cfg(wz_lays_puts)]
    #[test]
    fn what_a_link_is_sent_after_a_put_laid_for_it_leaves_behind_it() {
        use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::reply_sink::ReplyRef;

        drawn_schedules(|sim| {
            let world = Linked::up(sim, 1, HeldPublishDrop::HeldFaces, Some(1_000));
            let listener: &IpEngine = &world.listener;
            let order = order_heard(&world.clients[0]);
            sim.turns_to_rest();
            for congestion in [CongestionControl::Drop, CongestionControl::Block] {
                laid_beside_a_holder(listener, b"a");
                assert_eq!(put_of(listener, b"b", congestion), Ok(0));
                sim.turns_to_rest();
                let heard = core::mem::take(&mut *order.lock());
                assert_eq!(heard, [(b'a', 1), (b'b', 1)], "{congestion:?}");
            }
            laid_beside_a_holder(listener, b"a");
            let mut opts = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            let key = WireKey::literal();
            let asked = listener.issue_get(
                &GetOrder::plain(DOWN, &key, GetOf::Query(opts.ask())),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            assert_eq!(asked, Ok(1), "the client is asked");
            sim.turns_to_rest();
            assert_eq!(*order.lock(), [(b'a', 1), (b'q', 0)], "a query");
        });
    }

    /// The longest message the client's session rejoins, its key and headers counted.
    #[cfg(wz_lays_puts)]
    const REJOINED: usize = if wz_session_core::caps::PICO_FRAG_MAX_BYTES < 20_000 {
        wz_session_core::caps::PICO_FRAG_MAX_BYTES
    } else {
        20_000
    };
    #[cfg(wz_lays_puts)]
    static LONG: [u8; REJOINED - 1_024] = [b'l'; REJOINED - 1_024];
    /// Two of these, the link's room, hold a part of [`LONG`].
    #[cfg(wz_lays_puts)]
    const BATCH: usize = LONG.len() / 8;

    /// A put whose chain of fragments its full link keeps goes on as the link has room, ahead of the puts laid
    /// for the link meanwhile, which leave once it is whole. CONTROL: the put waited for the link's
    /// room. Turned red by a send that stands behind a put laid that the link refuses for that very
    /// chain (`goes_behind_a_chain`), whose wait is spent with the link free.
    #[cfg(wz_lays_puts)]
    #[test]
    fn a_long_put_under_way_goes_on_ahead_of_one_laid_beside_it() {
        use wz_runtime_coop::ClockSource;

        drawn_schedules(|sim| {
            let world = Linked::up_with(sim, 1, HeldPublishDrop::HeldFaces, |config| {
                config.batch_size = u16::try_from(BATCH).expect("a batch a wire length holds");
                config.tx_queue.wait_before_drop_us = 1_000;
                config.tx_queue.sizes = [2; wz_session_core::qos::Priority::NUM];
            });
            let listener: &IpEngine = &world.listener;
            let order = order_heard(&world.clients[0]);
            sim.turns_to_rest();
            let port = (world.endpoint.trim_start_matches("tcp/").parse()).expect("an address");
            let client = sim
                .dialled_from(super::super::sim::host(3), port)
                .expect("the client dialled");
            sim.withhold_room(client);
            let (waits, laid) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let waited = Arc::new(AtomicUsize::new(0));
            sim.beside_withheld_room({
                let (waits, laid) = (Arc::clone(&waits), Arc::clone(&laid));
                let waited = Arc::clone(&waited);
                move || {
                    waited.fetch_add(1, Ordering::SeqCst);
                    waits.unpark();
                    laid.park();
                }
            });
            sim.room_again_at(client, sim.clock().now_us() + 100);
            scope(|threads| {
                let beside = threads.spawn(|| {
                    waits.park();
                    laid_beside_a_holder(listener, b"a");
                    laid.unpark();
                });
                let own = put_of(listener, &LONG, CongestionControl::Block);
                assert_eq!(own, Ok(0), "it had its room");
                beside.join();
            });
            assert_eq!(waited.load(Ordering::SeqCst), 1, "CONTROL: it waited");
            sim.turns_to_rest();
            assert_eq!(*order.lock(), [(b'l', LONG.len()), (b'a', 1)]);
        });
    }

    /// A droppable put that finds the places of two links held, each until it answered, is held by
    /// both for one wait before a drop and a look, and not for one each: it goes on as sent, laid
    /// for the two and heard there once they are let go of, or, in a build that lays none, lost on the
    /// two and counted there. Turned red by a turn of a whole wait of its own
    /// (`Session::turn_left_us`). Where the faces share a send lock there is one turn to wait for.
    #[cfg(all(feature = "link-facts", wz_face_places))]
    #[test]
    fn a_droppable_put_waits_for_its_turns_once_in_all() {
        const WAIT_MS: u64 = 10;
        const MS_NS: u64 = 1_000_000;
        drawn_schedules(|sim| {
            let world = Linked::up_under(sim, 2, HeldPublishDrop::HeldFaces, |queue| {
                queue.wait_before_drop_us = WAIT_MS * 1_000;
            });
            let listener: &IpEngine = &world.listener;
            let clock = sim.clock();
            let (first_taken, second_taken) = (Parker::new(), Parker::new());
            let (first_ends, second_ends) = (Parker::new(), Parker::new());
            let (own, held_ns) = scope(|threads| {
                let first = threads.spawn(|| {
                    listener
                        .holding_the_send_place_of(0, || {
                            first_taken.unpark();
                            // The put waits on this place by now: its wait goes by on the
                            // session's clock as it does on the host's.
                            Parker::new().park_timeout_ns(MS_NS);
                            clock.advance_ms(WAIT_MS);
                            first_ends.park();
                        })
                        .expect("a client's face holds its link at the first place");
                });
                let second = threads.spawn(|| {
                    listener
                        .holding_the_send_place_of(1, || {
                            second_taken.unpark();
                            second_ends.park();
                        })
                        .expect("a client's face holds its link at the second place");
                });
                first_taken.park();
                second_taken.park();
                let from_ns = wz_host_sync::monotonic_ns();
                let own = put(listener, CongestionControl::Drop);
                let held_ns = wz_host_sync::monotonic_ns() - from_ns;
                first_ends.unpark();
                second_ends.unpark();
                first.join();
                second.join();
                (own, held_ns)
            });
            assert_eq!(own, Ok(0), "each link's own drop");
            assert!(
                (WAIT_MS * MS_NS..=(WAIT_MS + 1) * MS_NS).contains(&held_ns),
                "held {held_ns} ns"
            );
            let heard = usize::from(cfg!(wz_lays_puts));
            assert_eq!(world.heard(sim), [heard; 2]);
            assert_eq!(lost(listener), if heard == 1 { 0 } else { 2 });
        });
    }

    /// `put` on this thread, while another takes the session of `listener` after the put passed
    /// `points` and runs no more until it answered, or for a hundred milliseconds: whether this
    /// thread stood back, how long the put took, and what it came to.
    #[cfg(all(feature = "send-wait", wz_lays_puts))]
    fn beside_a_holder<R>(
        sim: &Sim,
        listener: &IpEngine,
        points: usize,
        put: impl FnOnce() -> R,
    ) -> (bool, u64, R) {
        const STILL_MS: u64 = 100;
        const MS_NS: u64 = 1_000_000;
        let clock = sim.clock();
        let answered = Parker::new();
        scope(|threads| {
            let holder = threads.spawn(|| {
                listener.holding_as_a_step(|| {
                    // The session's clock goes by as the host's does.
                    for _ in 0..STILL_MS {
                        if answered.park_timeout_ns(MS_NS) {
                            break;
                        }
                        clock.advance_ms(1);
                    }
                });
            });
            stand_back_after(points, 0);
            let from_ns = wz_host_sync::monotonic_ns();
            let came_to = put();
            let took_ns = wz_host_sync::monotonic_ns() - from_ns;
            let stood = stood_back();
            answered.unpark();
            holder.join();
            (stood, took_ns, came_to)
        })
    }

    /// A droppable put of a session that states no wait before a drop waits one look for the session
    /// another thread holds, and is counted lost once. CONTROL: with the session free it is heard.
    /// Turned red by a take of such a put with no bound, or one that waits for no step of the session
    /// (`Session::held_in_turn`).
    #[cfg(all(feature = "send-wait", wz_lays_puts))]
    #[test]
    fn a_droppable_put_that_may_wait_for_nothing_waits_a_look_for_the_session() {
        /// The look, and the turn of the clock its wait may end within.
        const LOOK_NS: core::ops::RangeInclusive<u64> = 1_000_000..=2_000_000;
        in_one_order(|sim| {
            let world = Linked::up_with(sim, 1, HeldPublishDrop::HeldFaces, |config| {
                config.tx_queue.wait_before_drop_us = 0;
            });
            let listener: &IpEngine = &world.listener;
            let droppable = || put(listener, CongestionControl::Drop);
            assert_eq!(droppable(), Ok(0), "CONTROL");
            assert_eq!(world.heard(sim), [1], "CONTROL: the session was free");
            let clock = sim.clock();
            let (held, answered) = (Parker::new(), Parker::new());
            let took_ns = scope(|threads| {
                let holder = threads.spawn(|| {
                    listener.holding_as_a_step(|| {
                        held.unpark();
                        for _ in 0..100 {
                            if answered.park_timeout_ns(1_000_000) {
                                break;
                            }
                            clock.advance_ms(1);
                        }
                    });
                });
                held.park();
                let from_ns = wz_host_sync::monotonic_ns();
                assert_eq!(droppable(), Err(FanoutError::HeldConduit));
                let took_ns = wz_host_sync::monotonic_ns() - from_ns;
                answered.unpark();
                holder.join();
                took_ns
            });
            assert!(LOOK_NS.contains(&took_ns), "held {took_ns} ns");
            assert_eq!(world.heard(sim), [1]);
            assert_eq!(listener.messages_lost(), Some(1));
        });
    }

    /// How a droppable put of the session's own may reach its subscribers.
    #[cfg(all(feature = "send-wait", feature = "local-subscriber", wz_lays_puts))]
    #[derive(Clone, Copy, Debug)]
    enum OwnPut {
        /// By options, of no publisher, to the links and the session's own.
        Written,
        /// By options, through a publisher's filter, to the links and the session's own.
        Published,
        /// By options, through a publisher's filter, to the session's own alone.
        ToItsOwn,
        /// As its publisher's plain way says, to the links alone, where the session has none of its own.
        Bare,
    }

    /// One droppable put made as `way` says, beside a thread that takes the session after `points`
    /// ([`beside_a_holder`]): whether the put's thread stood back, how long the put took, how many
    /// heard it, and how many it was counted lost for.
    #[cfg(all(feature = "send-wait", feature = "local-subscriber", wz_lays_puts))]
    fn kept_from_its_own(points: usize, way: OwnPut) -> (bool, u64, usize, usize) {
        use wz_capi_port::{FilteredPut, FilteredWrite};
        use wz_session_core::publish_options::{QosLevels, WriteOwn};

        in_one_order(move |sim| {
            let world = Linked::up_with(sim, 1, HeldPublishDrop::HeldFaces, |config| {
                config.tx_queue.wait_before_drop_us = 10_000;
            });
            let listener: &IpEngine = &world.listener;
            let own = (!matches!(way, OwnPut::Bare)).then(|| counting(listener, DOWN));
            let opts = PublishOptions::put().with_congestion_control(CongestionControl::Drop);
            let plain = opts.clone().plain_put_params().expect("a plain put");
            let (_hold, filter) = super::super::plain_put::way_with(listener, DOWN, plain, |_| {
                sim.turns_to_rest();
            });
            sim.turns_to_rest();
            let put = || match way {
                OwnPut::Written => FilteredPut::Sent(listener.publish_on_wire_all(
                    DOWN,
                    &WireKey::literal(),
                    b"v",
                    &opts,
                )),
                OwnPut::Published => {
                    listener.publish_filtered(filter, b"v", FilteredWrite::Options(&opts))
                }
                OwnPut::ToItsOwn => listener.publish_filtered(
                    filter,
                    b"v",
                    FilteredWrite::Options(&opts.clone().with_locality(Locality::SessionLocal)),
                ),
                OwnPut::Bare => listener.publish_filtered(
                    filter,
                    b"v",
                    FilteredWrite::Bare(
                        super::super::facts_of(QosLevels::of_plain(&plain)),
                        WriteOwn::NONE,
                    ),
                ),
            };
            let (stood, took_ns, came_to) = beside_a_holder(sim, listener, points, put);
            assert!(
                matches!(
                    came_to,
                    FilteredPut::Sent(Ok(_) | Err(FanoutError::HeldConduit))
                ),
                "{way:?} {points}: {came_to:?}"
            );
            let heard = world.heard(sim)[0] + own.map_or(0, |own| own.load(Ordering::SeqCst));
            let lost = listener.messages_lost().expect("no call of the session's");
            (
                stood,
                took_ns,
                heard,
                usize::try_from(lost).expect("a put is lost to two at most"),
            )
        })
    }

    /// A droppable put is answered within its one wait before a drop wherever another thread took the
    /// session from it, whoever it is meant for: the session's own subscribers among them, and the links
    /// whether its publisher's filter or none names it. Each it was meant for heard it, or it is counted
    /// lost for that one, or once where nothing of it was decided. CONTROL: in some order it was heard
    /// by all of them, and for the session's own in some it was not. Turned red by a take with no bound
    /// before the calls of the session's own subscribers (`Session::hand_to_subscribers`), or by the
    /// take that decides a put no link is sent (`Session::decide_in_turn`).
    #[cfg(all(feature = "send-wait", feature = "local-subscriber", wz_lays_puts))]
    #[test]
    fn a_droppable_put_to_its_own_is_answered_in_its_wait_though_the_session_is_kept_from_it() {
        /// The put's wait, a look, and the two turns of the clock a wait may end within.
        const MOST_NS: u64 = 13_000_000;
        let (mut late, mut told) = (Vec::new(), Vec::new());
        for (way, meant) in [
            (OwnPut::Written, 2),
            (OwnPut::Published, 2),
            (OwnPut::ToItsOwn, 1),
            (OwnPut::Bare, 1),
        ] {
            let (mut whole, mut lost_some) = (false, false);
            for points in 0.. {
                let (stood, took_ns, heard, lost) = kept_from_its_own(points, way);
                assert!(
                    heard + lost == meant || (heard, lost) == (0, 1),
                    "{way:?} {points}: {heard} heard, {lost} lost"
                );
                whole |= heard == meant;
                lost_some |= lost > 0;
                if took_ns > MOST_NS {
                    late.push((way, points, took_ns / 1_000));
                }
                if !stood {
                    break;
                }
            }
            told.push((way, whole, lost_some));
        }
        assert!(late.is_empty(), "answered late (way, points, us): {late:?}");
        for (way, whole, lost_some) in told {
            let kept_from = lost_some || matches!(way, OwnPut::Bare);
            assert!(whole && kept_from, "CONTROL: {way:?}: {whole} {lost_some}");
        }
    }

    /// What a run of [`a_droppable_put_is_answered_in_its_wait_wherever_the_session_is_kept_from_it`]
    /// came to: whether the put's thread stood back, how many points it passed where its world asked,
    /// how long the put took, what it was answered, and whether its client heard it.
    #[cfg(all(feature = "send-wait", wz_lays_puts))]
    type KeptFrom = (bool, usize, u64, Result<usize, FanoutError>, bool);

    /// What the put kept from the session states ([`kept_from_the_session`]).
    #[cfg(all(feature = "send-wait", wz_lays_puts))]
    #[derive(Clone, Copy, Debug)]
    enum States {
        /// Nothing.
        Nothing,
        /// An admission retry of two further passes, a millisecond apart.
        #[cfg(feature = "admission-retry")]
        ARetry,
        /// The client's node, as a set sent to whole or to none.
        #[cfg(feature = "publish-targets")]
        ASetOfNodes,
    }

    /// One droppable put that states `states`, on a link that has room, or after `ahead` puts left it
    /// none, while another thread takes the session after the put passed `points` and runs no more until
    /// it answered, or for a hundred milliseconds: what it came to ([`KeptFrom`]). `None` for `points`
    /// has nothing take the session, and says after how many puts the link has none.
    #[cfg(all(feature = "send-wait", wz_lays_puts))]
    fn kept_from_the_session(
        points: Option<usize>,
        ahead: Option<usize>,
        states: States,
    ) -> KeptFrom {
        use super::super::sim::room_again;

        const WAIT_US: u64 = 10_000;
        in_one_order(move |sim| {
            let world = Linked::up_with(sim, 1, HeldPublishDrop::HeldFaces, |config| {
                config.batch_size = u16::try_from(BATCH).expect("a batch a wire length holds");
                config.tx_queue.wait_before_drop_us = WAIT_US;
                config.tx_queue.sizes = [2; wz_session_core::qos::Priority::NUM];
            });
            let listener: &IpEngine = &world.listener;
            let port = (world.endpoint.trim_start_matches("tcp/").parse()).expect("an address");
            let client = sim
                .dialled_from(super::super::sim::host(3), port)
                .expect("the client dialled");
            let droppable = || put_of(listener, &LONG[..BATCH / 2], CongestionControl::Drop);
            let waited = Arc::new(AtomicUsize::new(0));
            let mut puts = 0;
            if ahead.is_some() {
                sim.withhold_room(client);
                let waited = Arc::clone(&waited);
                sim.beside_withheld_room(move || {
                    waited.fetch_add(1, Ordering::SeqCst);
                });
            }
            for _ in 0..ahead.unwrap_or(0) {
                if waited.load(Ordering::SeqCst) != 0 {
                    break;
                }
                assert_eq!(droppable(), Ok(0), "put {puts}");
                puts += 1;
            }
            let Some(points) = points else {
                room_again(client);
                sim.turns_to_rest();
                return (false, puts, 0, Ok(0), false);
            };
            #[cfg(feature = "publish-targets")]
            let node = [super::super::put_targets::padded(
                super::super::config_zid(0xc1).expect("the client's id"),
            )];
            let stating = || {
                let opts = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop);
                let opts = match states {
                    States::Nothing => opts,
                    #[cfg(feature = "admission-retry")]
                    States::ARetry => opts.with_admission_retry(
                        wz_session_core::admission_retry::AdmissionRetry::new(2, 1_000)
                            .expect("two further passes"),
                    ),
                    #[cfg(feature = "publish-targets")]
                    States::ASetOfNodes => opts.with_target_nodes(
                        wz_session_core::peer_target::TargetNodes::new(&node)
                            .expect("a set of one node"),
                    ),
                };
                let payload = &LONG[..BATCH / 2];
                listener.publish_on_wire_all(DOWN, &WireKey::literal(), payload, &opts)
            };
            let (stood, took_ns, own) = beside_a_holder(sim, listener, points, stating);
            if ahead.is_some() {
                room_again(client);
            }
            let heard = world.heard(sim)[0];
            let lost = listener.messages_lost().expect("no call of the session's");
            let lost = usize::try_from(lost).expect("one put is lost once");
            assert_eq!(
                heard + lost,
                puts + 1,
                "{states:?} {points} {ahead:?}: {heard} heard, {lost} lost, {own:?}"
            );
            (stood, puts, took_ns, own, lost == 0)
        })
    }

    /// A droppable put is answered within its one wait before a drop, and a look beside it, wherever it
    /// stood as another thread took the session and runs no more: as it begins, where a full link has it
    /// wait, and as it is counted; and as one that states a retry or a set of nodes asks whether the
    /// session refuses it, between its passes, and under its promises. It is heard, or counted lost once.
    /// CONTROL: in some order it was not heard, and on a link that has room in some it was. Turned red by a
    /// take of the session that no time bounds on the put's way (`Session::live_in_turn`,
    /// `Session::count_dropped_on`, `Session::refuses_retry`, `Session::writes_owed_between`,
    /// `Session::faces_still_reached`).
    #[cfg(all(feature = "send-wait", wz_lays_puts))]
    #[test]
    fn a_droppable_put_is_answered_in_its_wait_wherever_the_session_is_kept_from_it() {
        /// The put's wait, a look, and the two turns of the clock a wait may end within.
        const MOST_NS: u64 = 13_000_000;
        /// What the pauses of a stated retry, which its caller asks for, take beside them.
        const PAUSES_NS: u64 = 4_000_000;
        // The put the link has no room for is the one after those it took.
        let took = kept_from_the_session(None, Some(64), States::Nothing).1;
        assert!((1..64).contains(&took), "CONTROL: {took} puts were taken");
        let (mut late, mut runs) = (Vec::new(), Vec::new());
        for (states, most_ns) in [
            (States::Nothing, MOST_NS),
            #[cfg(feature = "admission-retry")]
            (States::ARetry, MOST_NS + PAUSES_NS),
            #[cfg(feature = "publish-targets")]
            (States::ASetOfNodes, MOST_NS),
        ] {
            for ahead in [None, Some(took - 1)] {
                let mut came_to = [0; 2];
                for points in 0.. {
                    let (stood, _, took_ns, own, heard) =
                        kept_from_the_session(Some(points), ahead, states);
                    came_to[usize::from(heard)] += 1;
                    if took_ns > most_ns {
                        late.push((states, ahead, points, took_ns / 1_000, own));
                    }
                    if !stood {
                        break;
                    }
                }
                runs.push((came_to, ahead, states));
            }
        }
        assert!(
            late.is_empty(),
            "answered late (statement, puts ahead, points, us, answer): {late:?}"
        );
        for ([unheard, heard], ahead, states) in runs {
            let sent = ahead.is_some() || heard > 0;
            assert!(
                unheard > 0 && sent,
                "CONTROL: {states:?} {ahead:?}: {heard} heard"
            );
        }
    }

    /// A droppable put that waited for its link's room, and finds the link's place held by a thread
    /// that runs no more once it comes back to it, is answered within what is left of its one wait, laid for
    /// the link and heard there once, whether its link keeps the rest of its fragments or none left.
    /// CONTROL: it waited for the room, and found the place held. Turned red by a pass after the first that
    /// waits for the place with no bound (`Session::pass_of`), which leaves the two threads waiting for
    /// each other, or by one that lays nothing.
    #[cfg(wz_lays_puts)]
    #[test]
    fn a_droppable_put_back_from_a_wait_for_room_waits_for_its_turn_in_what_is_left() {
        use wz_runtime_coop::ClockSource;

        const WAIT_US: u64 = 10_000;
        for bytes in [BATCH / 2, LONG.len()] {
            drawn_schedules(move |sim| {
                let world = Linked::up_with(sim, 1, HeldPublishDrop::HeldFaces, |config| {
                    config.batch_size = u16::try_from(BATCH).expect("a batch a wire length holds");
                    config.tx_queue.wait_before_drop_us = WAIT_US;
                    config.tx_queue.sizes = [2; wz_session_core::qos::Priority::NUM];
                });
                let listener: &IpEngine = &world.listener;
                let order = order_heard(&world.clients[0]);
                sim.turns_to_rest();
                let port = (world.endpoint.trim_start_matches("tcp/").parse()).expect("an address");
                let client = sim
                    .dialled_from(super::super::sim::host(3), port)
                    .expect("the client dialled");
                sim.withhold_room(client);
                let (waits, held) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
                let waited = Arc::new(AtomicUsize::new(0));
                sim.beside_withheld_room({
                    let (waits, held) = (Arc::clone(&waits), Arc::clone(&held));
                    let waited = Arc::clone(&waited);
                    move || {
                        waited.fetch_add(1, Ordering::SeqCst);
                        waits.unpark();
                        held.park();
                    }
                });
                sim.room_again_at(client, sim.clock().now_us() + 100);
                let answered = Parker::new();
                let puts = scope(|threads| {
                    let holder = threads.spawn(|| {
                        waits.park();
                        holding(listener, || {
                            held.unpark();
                            answered.park();
                        });
                    });
                    let mut puts = 0;
                    while waited.load(Ordering::SeqCst) == 0 {
                        assert!(puts < 64, "CONTROL: a put waited");
                        let own = put_of(listener, &LONG[..bytes], CongestionControl::Drop);
                        assert_eq!(own, Ok(0), "put {puts} of {bytes}");
                        puts += 1;
                    }
                    answered.unpark();
                    holder.join();
                    puts
                });
                assert!(found_held(listener) > 0, "CONTROL: the place was held");
                let given_us = listener.takes.turns_given_us.load(Ordering::SeqCst);
                assert!(given_us <= WAIT_US, "{bytes}: given {given_us} us more");
                sim.turns_to_rest();
                assert_eq!(*order.lock(), vec![(b'l', bytes); puts], "{bytes}");
            });
        }
    }

    /// A droppable put whose link keeps the rest of its fragments, and that comes back from the wait for
    /// room to a link whose place a thread holds that runs no more, is told the close of a session that
    /// closes as it waits for that place, before that thread lets go. CONTROL: it waited for the room, and found the place
    /// held. Turned red by a put that waits for its chain's place with no bound beside a close as it does
    /// else (`FaceLeg::has_begun`), which leaves the two threads waiting for each other.
    #[cfg(wz_lays_puts)]
    #[test]
    fn a_droppable_put_back_from_a_wait_for_room_beside_a_close_is_told_it() {
        use wz_runtime_coop::ClockSource;

        drawn_schedules(|sim| {
            let world = Linked::up_with(sim, 1, HeldPublishDrop::HeldFaces, |config| {
                config.batch_size = u16::try_from(BATCH).expect("a batch a wire length holds");
                config.tx_queue.wait_before_drop_us = 10_000;
                config.tx_queue.sizes = [2; wz_session_core::qos::Priority::NUM];
            });
            let listener: &IpEngine = &world.listener;
            let port = (world.endpoint.trim_start_matches("tcp/").parse()).expect("an address");
            let client = sim
                .dialled_from(super::super::sim::host(3), port)
                .expect("the client dialled");
            sim.withhold_room(client);
            let (waits, held) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let waited = Arc::new(AtomicUsize::new(0));
            sim.beside_withheld_room({
                let (waits, held) = (Arc::clone(&waits), Arc::clone(&held));
                let waited = Arc::clone(&waited);
                move || {
                    waited.fetch_add(1, Ordering::SeqCst);
                    waits.unpark();
                    held.park();
                }
            });
            sim.room_again_at(client, sim.clock().now_us() + 100);
            let (closes, answered) = (Parker::new(), Parker::new());
            let own = scope(|threads| {
                let holder = threads.spawn(|| {
                    waits.park();
                    holding(listener, || {
                        held.unpark();
                        // The put waits for this place by now, as it finds it held before the close.
                        while found_held(listener) == 0 {
                            Parker::new().park_timeout_ns(1_000);
                        }
                        closes.unpark();
                        answered.park();
                    });
                });
                let closer = threads.spawn(|| {
                    closes.park();
                    wz_capi_port::SessionDrive::close(listener);
                });
                let own = (0..64).find_map(|_| {
                    let own = put_of(listener, &LONG, CongestionControl::Drop);
                    (waited.load(Ordering::SeqCst) > 0).then_some(own)
                });
                answered.unpark();
                holder.join();
                closer.join();
                own.expect("CONTROL: a put waited")
            });
            assert!(found_held(listener) > 0, "CONTROL: the place was held");
            assert_eq!(own, Err(FanoutError::SessionClosed), "told the close");
        });
    }

    /// A droppable put that waited for its turn on the lock its session's sends share, which a send that
    /// waits for its link's room keeps for as long, has for its own link's room what that left of its one
    /// wait. CONTROL: a put that waits for no turn has the whole of it there. Turned red by a link
    /// given the put's whole wait after its turn (`Session::write_lane`, `Session::turn_left_us`).
    #[cfg(any(wz_in_place, wz_one_lock))]
    #[test]
    fn a_droppable_put_waits_once_for_its_turn_and_its_links_room() {
        use wz_runtime_coop::ClockSource;
        const WAIT_MS: u64 = 10;
        const MS_NS: u64 = 1_000_000;
        /// More puts than a link that takes nothing holds of its own.
        const MOST: usize = 64;
        in_one_order(|sim| {
            let world = Linked::up(sim, 1, HeldPublishDrop::EveryFace, Some(WAIT_MS * 1_000));
            let listener: &IpEngine = &world.listener;
            let to = world.endpoint.trim_start_matches("tcp/").parse();
            let client = sim
                .dialled_from(super::super::sim::host(3), to.expect("an address"))
                .expect("the client dialled");
            sim.withhold_room(client);
            let clock = sim.clock();
            let waited_us = || {
                let started = clock.now_us();
                // Dropped by its link in the send, it goes on as one sent; before the send, it is told.
                let own = put(listener, CongestionControl::Drop);
                assert!(matches!(own, Ok(0) | Err(FanoutError::HeldConduit)));
                clock.now_us() - started
            };
            let alone = (0..MOST).map(|_| waited_us()).find(|&us| us != 0);
            assert_eq!(alone, Some(WAIT_MS * 1_000), "CONTROL: held by no other");
            let taken = Parker::new();
            let waited = scope(|threads| {
                let holder = threads.spawn(|| {
                    holding(listener, || {
                        taken.unpark();
                        // The put waits for its turn by now: half its wait goes by.
                        Parker::new().park_timeout_ns(MS_NS);
                        clock.advance_ms(WAIT_MS / 2);
                    });
                });
                taken.park();
                let waited = waited_us();
                holder.join();
                waited
            });
            assert_eq!(found_held(listener), 1, "CONTROL: it waited for its turn");
            assert_eq!(waited, WAIT_MS * 1_000, "one wait in all");
        });
    }

    /// A droppable put's wait for its turn ends at its own wait before a drop, the place still
    /// held; one that states no wait ends it at once. The put is then laid for the link and answered as
    /// sent, or, in a build that lays none, dropped and its caller told. Turned red by a wait
    /// for the place that no time bounds, which leaves the two threads waiting for each other.
    #[test]
    fn a_droppable_puts_wait_for_its_turn_ends_at_its_own_time() {
        for wait_us in [0, 1_000] {
            every_schedule(move |sim| {
                let world = Linked::up(sim, 1, HeldPublishDrop::EveryFace, Some(wait_us));
                let listener: &IpEngine = &world.listener;
                let (taken, answered) = (Parker::new(), Parker::new());
                scope(|threads| {
                    let holder = threads.spawn(|| {
                        holding(listener, || {
                            taken.unpark();
                            answered.park();
                        });
                    });
                    taken.park();
                    let own = put(listener, CongestionControl::Drop);
                    answered.unpark();
                    holder.join();
                    let answer = if cfg!(wz_lays_puts) {
                        Ok(0)
                    } else {
                        Err(FanoutError::HeldConduit)
                    };
                    assert_eq!(own, answer, "answered with the place held");
                });
                assert_eq!(world.heard(sim), [usize::from(cfg!(wz_lays_puts))]);
            });
        }
    }
}
