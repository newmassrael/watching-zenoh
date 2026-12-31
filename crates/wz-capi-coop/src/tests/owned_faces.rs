// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the seat of a read team leaves to the pool's owners, and what an owner does at each end
//! of the faces it owns. The team is driven by the simulated world (`Sim::hand_team`): the seat
//! and each owner are turned on the test's thread, each only where its wait would end, so which of
//! them made a call and what ended a wait are the world's and not a host scheduler's. The order of
//! a seat and an owner on two threads is searched in `tests::listen`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_host_sync::Mutex;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{ConcurrentReads, SessionPolicy};
use wz_session_core::sink::SampleRef;

use super::listen::{put, world_client, world_listener_under, world_listening_on};
use super::sim::{
    break_streams_beside, each_seed, room_again, seat_turns, wakes_rung, IpEngine, Sim,
    TeamSession, SESSION_HOST,
};
use super::{client_config, config_zid};
use crate::{CoopConfig, EngineHold};

/// The key the subscribers hear and the peers put on.
const KEY: &str = "demo/owned/x";
/// A bound no wait of these tests is spent to: each ends by what it waits on, the clock standing.
const BOUND_MS: u32 = 60_000;

/// The policies of `config` with `reads` for its concurrent reads.
fn reading(config: &CoopConfig, reads: ConcurrentReads) -> SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_concurrent_reads(reads)
        .expect("a build carrying concurrent-reads admits either");
    policy
}

/// A session listening on a stream port of the world, read by a team `width` owners wide under
/// `reads`, no wait of it bounded within a test.
fn listening_team(sim: &Sim, width: usize, reads: ConcurrentReads) -> (TeamSession, String) {
    let (engine, endpoint) = team_listener(sim, reads);
    (sim.hand_team(engine, width), endpoint)
}

/// The session of [`listening_team`], not handed to its team yet.
fn team_listener(sim: &Sim, reads: ConcurrentReads) -> (EngineHold<IpEngine>, String) {
    team_listener_of(sim, reads, |_| {})
}

/// [`team_listener`] with its config changed by `tune` last.
fn team_listener_of(
    sim: &Sim,
    reads: ConcurrentReads,
    tune: impl FnOnce(&mut super::Stated),
) -> (EngineHold<IpEngine>, String) {
    world_listener_under(
        sim,
        SESSION_HOST,
        |config| {
            config.max_faces = 3;
            config.idle_wait_ms = BOUND_MS;
            config.lease_ms = 4 * u64::from(BOUND_MS);
            tune(config);
        },
        |config| reading(config, reads),
    )
}

/// How many faces of `session` the owners of its team own now.
fn owned(session: &IpEngine) -> usize {
    let takes = &session.takes;
    takes.faces_owned.load(Ordering::SeqCst) - takes.owned_given_back.load(Ordering::SeqCst)
}

/// What a session's subscriber on [`KEY`] heard.
#[derive(Clone, Default)]
struct Heard {
    /// The samples, in the order they were handed out.
    samples: Arc<Mutex<Vec<Vec<u8>>>>,
    /// How many of them a turn of the seat handed out.
    on_seat: Arc<AtomicUsize>,
}

impl Heard {
    /// A subscriber of `session`'s.
    fn by(session: &IpEngine) -> Self {
        let heard = Self::default();
        let into = heard.clone();
        session
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.samples.lock().push(sample.payload.to_vec());
                        if seat_turns() {
                            into.on_seat.fetch_add(1, Ordering::SeqCst);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        heard
    }

    fn count(&self) -> usize {
        self.samples.lock().len()
    }

    fn on_seat(&self) -> usize {
        self.on_seat.load(Ordering::SeqCst)
    }
}

/// A callback an owner runs keeps the hold of every link's transmit: the owner turns no other face
/// of the session until the hold is let go of, keeps both, and then hands what each held. Turned
/// red by an owner's pass that goes on past the call (`Session::own_pass`), which hands the other
/// face's sample under the hold, or one that ends as a closed session's and gives its faces back.
#[cfg(wz_transmit_hold)]
#[test]
fn an_owner_whose_callback_keeps_the_hold_turns_no_face_until_the_let_go() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let near = world_client(&sim, &endpoint, 3, 0xd3);
        let far = world_client(&sim, &endpoint, 4, 0xd4);
        sim.turns_until("CONTROL: both faces owned", || owned(&listener) == 2);
        let engine = Mutex::new(Some(listener.engine_hold()));
        let heard = Arc::new(AtomicUsize::new(0));
        let count = heard.clone();
        listener
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if let Some(engine) = engine.lock().take() {
                            assert_eq!(SessionDrive::hold_transmit(&*engine, true, 0), Ok(()));
                        }
                        count.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.turns_to_rest();
        put(&near, KEY, b"near");
        put(&far, KEY, b"far");
        // What the far face holds stays ready, so the world does not rest while the hold is kept.
        for _ in 0..16 {
            sim.turn();
        }
        assert_eq!(heard.load(Ordering::SeqCst), 1, "seed {seed:#x}");
        assert_eq!(owned(&listener), 2, "seed {seed:#x}: the owner keeps both");
        // The world turns the owner on this thread, so the hold is this thread's to let go of.
        assert_eq!(
            SessionDrive::hold_transmit(&*listener, false, 0),
            Ok(()),
            "seed {seed:#x}"
        );
        sim.turns_until("the other face's sample", || {
            heard.load(Ordering::SeqCst) == 2
        });
        assert_eq!(listener.faces_up(), 2, "seed {seed:#x}");
    });
}

/// A session closed from inside a subscriber's call in an owner's turn, one of its links with no room
/// for its Close: while that close waits for the room, a turn of the session's driver, as another
/// worker makes it, takes the session's lock and gives its worker back with a wait, and a second
/// close from inside a call returns at once. The path to the peers breaks there, so neither ends its
/// link: the links stand, waited for by no thread, and go with the driver's turns once the path is
/// whole again and their peers ended them; the driver ends then. CONTROL: both faces
/// were owned, and the close waited for the room. Turned red by a drain made under the session's
/// lock (`Session::drain_links`), which holds it at the wait; by a driver's turn that waits for the
/// peers (`Session::read_ends`) or a closer that does in the driver's place
/// (`Session::let_go_link_by`), counted where each waits (`Takes::read_out_waits`); by a close that
/// wakes no driver (`Session::tell_driver_of_the_close`); and by a driver's turn that ends beside
/// the close (`Session::driven_close`), which leaves the links held. Run under each seed of
/// `SEEDS`.
#[test]
fn a_close_in_an_owners_call_holds_nothing_at_its_wait_and_leaves_the_links_to_the_driver() {
    /// What the driver's turn beside the close's wait found.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Beside {
        LockHeld,
        Turned { waits: bool, links: usize },
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // One owner for both faces: a close waits for the turns of the other owners, and the world
        // turns them all on the thread that closes.
        let (listener, endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let near = world_client(&sim, &endpoint, 3, 0xd3);
        let _far = world_client(&sim, &endpoint, 4, 0xd4);
        sim.turns_until("CONTROL: both faces owned", || owned(&listener) == 2);
        let engine = Arc::new(Mutex::new(Some(listener.engine_hold())));
        // The wakes rung as the close returned to the callback, and beside its wait.
        let (rung, rung_beside) = (Arc::new(AtomicUsize::new(0)), Rc::new(Cell::new(0)));
        let (rings, rings_beside) = (rung.clone(), rung_beside.clone());
        listener
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let engine = engine.lock().take();
                        if let Some(engine) = engine {
                            SessionDrive::close(&*engine);
                            rings.store(wakes_rung(), Ordering::SeqCst);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.turns_to_rest();
        let at = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let far_end = sim
            .dialled_from(super::listen::host(4), at)
            .expect("CONTROL: the far client dialled the session");
        sim.withhold_room(far_end);
        let found = Rc::new(Cell::new(None));
        let (driver, beside, finds) = (
            listener.driver_beside(),
            listener.engine_hold(),
            found.clone(),
        );
        sim.beside_withheld_room(move || {
            // The lock is no lock two turns of one thread may both hold.
            finds.set(Some(if wz_platform::sync::SessionHeld::any_here() {
                Beside::LockHeld
            } else {
                SessionDrive::close(&*beside);
                Beside::Turned {
                    waits: matches!(driver(), wz_capi_port::DrivenTurn::Wait { .. }),
                    links: beside.links_held(),
                }
            }));
            rings_beside.set(wakes_rung());
            room_again(far_end);
            break_streams_beside();
        });
        put(&near, KEY, b"close");
        sim.turns_to_rest();
        assert_eq!(
            listener.links_held(),
            2,
            "seed {seed:#x}: the links of peers that end nothing kept for them"
        );
        sim.mend_every_stream();
        sim.turns_until("the links let go of", || listener.links_held() == 0);
        assert_eq!(
            found.get(),
            Some(Beside::Turned {
                waits: true,
                links: 2
            }),
            "seed {seed:#x}: a driver's turn beside the close's wait for room"
        );
        assert_eq!(
            rung.load(Ordering::SeqCst),
            rung_beside.get() + 1,
            "seed {seed:#x}: the driver woken by the close, its callback still running"
        );
        assert_eq!(
            listener.takes.read_out_waits.load(Ordering::Relaxed),
            0,
            "seed {seed:#x}: no thread waited for a peer to end its link"
        );
        sim.turns_to_rest();
        assert_eq!(
            listener.driver_beside()(),
            wz_capi_port::DrivenTurn::Stopped,
            "seed {seed:#x}: the driver ends once the links are gone"
        );
    });
}

/// A callback of one session holds no value of another session of the process, in a pool one owner wide:
/// while the first session's callback stands, a turn of the other's read task hands what its peer put,
/// each value as it comes. The CONTROLS are that the first session's face is an owner's, that its callback
/// ran on that owner and not in a seat, and that the other's values came while it stood. Turned red by an
/// owner given faces of two sessions (`OwnerPool::choose`), at which the values wait for the callback, and
/// for each one behind it. Run under each seed of `SEEDS`.
#[test]
fn a_sessions_callback_holds_no_value_of_another_session() {
    const PUTS: u8 = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (slow, slow_at) = listening_team(&sim, 1, ConcurrentReads::On);
        let (other, other_at) = world_listener_under(
            &sim,
            super::listen::host(8),
            |config| {
                config.max_faces = 3;
                config.idle_wait_ms = BOUND_MS;
                config.lease_ms = 4 * u64::from(BOUND_MS);
                config.asks.zid = config_zid(0xa8);
            },
            |config| reading(config, ConcurrentReads::On),
        );
        let other = sim.hand_team_beside(other, &slow);
        let near = world_client(&sim, &slow_at, 3, 0xd3);
        sim.turns_until("CONTROL: the slow session's face owned", || {
            owned(&slow) == 1
        });
        let far = world_client(&sim, &other_at, 4, 0xd4);
        sim.turns_until("CONTROL: the other's peer up", || other.faces_up() == 1);
        let heard = Heard::by(&other);
        let inside = Arc::new(Mutex::new(None));
        let beside = Mutex::new(Some((
            other.driver_beside(),
            far.holder().clone(),
            heard.clone(),
        )));
        let found = inside.clone();
        slow.declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let Some((driver, peer, heard)) = beside.lock().unwrap().take() else {
                        return;
                    };
                    let on_seat = seat_turns();
                    let mut counts = Vec::new();
                    for number in 0..PUTS {
                        put(&peer, KEY, &[number]);
                        let _ = driver();
                        counts.push(heard.count());
                    }
                    *found.lock().unwrap() = Some((on_seat, counts));
                }),
            ),
        )
        .expect("the session declares the subscriber");
        sim.turns_to_rest();
        put(&near, KEY, b"slow");
        sim.turns_until("the callback to return", || {
            inside.lock().unwrap().is_some()
        });
        let (on_seat, counts) = inside.lock().unwrap().take().expect("the callback ran");
        assert!(
            !on_seat,
            "CONTROL: the callback is an owner's, seed {seed:#x}"
        );
        assert_eq!(
            counts,
            [1, 2, 3],
            "each value heard while the other session's callback stands, seed {seed:#x}"
        );
        let sent: Vec<Vec<u8>> = (0..PUTS).map(|number| vec![number]).collect();
        assert_eq!(*heard.samples.lock().unwrap(), sent, "seed {seed:#x}");
    });
}

/// Replies made in a callback on an owner, past what its link and the session hold, wait for the link's
/// room, in a pool two owners wide and in one the callback's own thread is all of: each is told sent.
/// What the session's other peer puts meanwhile is taken off its link inside the wait, and handed to the
/// program where another owner reads, or once the callback returned: in the order it was put, and by the
/// one owner never inside the callback. The CONTROLS are that both faces are owned, that a wait was
/// made, and that the puts lay on the other link as it was. Turned red by a reply refused at once in the
/// last owner left (`OwnerPool::mark_here`), by a wait there that leaves the other link unread
/// (`Session::read_on`), or by one that hands over what it reads.
#[cfg(wz_reads_on)]
#[test]
fn a_reply_waits_in_an_owners_callback_and_leaves_no_link_unread() {
    use super::get::{ask, remote_get};
    use super::queryable::{declare, reply_own};
    use super::sim::{beside_the_next_withheld_room, unread_from};
    /// More than a link's batches and the session hold of replies this long.
    const REPLIES: usize = 48;
    const LONG: usize = 3_500;
    const ASKED: &str = "demo/asked/x";
    const PUTS: u8 = 3;
    /// What the wait found: the puts' bytes as they were made, and as the next look for room began, and
    /// the values the program heard by then.
    type Found = Rc<Cell<Option<(usize, usize, usize)>>>;
    for width in [1, 2] {
        each_seed(|seed| {
            let of = format!("{width} wide, seed {seed:#x}");
            let sim = Sim::new(seed);
            let (listener, endpoint) = listening_team(&sim, width, ConcurrentReads::On);
            let near = world_client(&sim, &endpoint, 3, 0xd3);
            let far = world_client(&sim, &endpoint, 4, 0xd4);
            sim.turns_until("CONTROL: both faces owned", || owned(&listener) == 2);
            let heard = Heard::by(&listener);
            let told: Arc<Mutex<Vec<bool>>> = Arc::default();
            let before: Arc<AtomicUsize> = Arc::default();
            let (into, at_end, values) = (told.clone(), before.clone(), heard.clone());
            declare(&listener.engine_hold(), ASKED, move |engine, query, row| {
                for _ in 0..REPLIES {
                    let went = reply_own(engine, query, row, &[0x5a; LONG]).is_ok();
                    into.lock().push(went);
                }
                at_end.store(values.count(), Ordering::SeqCst);
            });
            sim.turns_to_rest();
            let at = endpoint
                .trim_start_matches("tcp/")
                .parse()
                .expect("a tcp endpoint names an address");
            let end_of = |last| {
                sim.dialled_from(super::listen::host(last), at)
                    .expect("CONTROL: the client dialled the session")
            };
            let (near_end, far_end) = (end_of(3), end_of(4));
            sim.withhold_room(near_end);
            let found = Found::default();
            let (finds, puts, values) = (found.clone(), far.holder().clone(), heard.clone());
            sim.beside_withheld_room(move || {
                for number in 0..PUTS {
                    put(&puts, KEY, &[number]);
                }
                let lay = unread_from(far_end);
                beside_the_next_withheld_room(move || {
                    finds.set(Some((lay, unread_from(far_end), values.count())));
                    room_again(near_end);
                });
            });
            let began = sim.clock().now_us();
            let opts = remote_get()
                .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
            let (asked, leg) = ask(&*near, ASKED, &opts, None);
            asked.expect("the near client's get is sent");
            sim.turns_until("the callback to return", || told.lock().len() == REPLIES);
            let waited_us = sim.clock().now_us() - began;
            assert!(waited_us < 1_000_000, "{waited_us} us, {of}");
            let went = told.lock().iter().filter(|went| **went).count();
            assert_eq!(went, REPLIES, "{of}");
            let (lay, left, inside) = found.get().expect("CONTROL: a wait was made");
            assert!(lay > 0, "CONTROL: the puts lay on the other link, {of}");
            if width == 1 {
                assert_eq!((left, inside), (0, 0), "read, and handed to nobody, {of}");
                assert_eq!(before.load(Ordering::SeqCst), 0, "{of}");
            }
            sim.give_room(near_end);
            sim.turns_until("the get to end", || leg.lock().unwrap().ended);
            assert_eq!(leg.lock().unwrap().replies.len(), REPLIES, "{of}");
            sim.turns_until("every put to be heard", || {
                heard.count() == usize::from(PUTS)
            });
            let sent: Vec<Vec<u8>> = (0..PUTS).map(|number| vec![number]).collect();
            assert_eq!(*heard.samples.lock(), sent, "{of}");
            assert_eq!(listener.faces_up(), 2, "{of}");
        });
    }
}

/// The wait of a reply in the callback of the last owner left reads the links of every session of the
/// pool, not those of its own session alone: what a peer of another session puts meanwhile is taken off
/// its link inside the wait, and handed over by that session once the callback returned, in the order it
/// was put. The CONTROLS are that one owner holds the faces of both sessions, that a wait was made, and
/// that the puts lay on the link as it was. Turned red by a wait that reads its own session's links
/// alone (`OwnerPool::read_others_on`), whose peer's session stands still for as long as it lasts.
#[cfg(wz_reads_on)]
#[test]
fn a_reply_waiting_in_the_last_owner_reads_the_other_sessions_links() {
    use super::get::{ask, remote_get};
    use super::queryable::{declare, reply_own};
    use super::sim::{beside_the_next_withheld_room, unread_from};
    /// More than a link's batches and the session hold of replies this long.
    const REPLIES: usize = 48;
    const LONG: usize = 3_500;
    const ASKED: &str = "demo/asked/x";
    const PUTS: u8 = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (answering, asked_at) = listening_team(&sim, 1, ConcurrentReads::On);
        let (other, other_at) = world_listener_under(
            &sim,
            super::listen::host(8),
            |config| {
                config.max_faces = 3;
                config.idle_wait_ms = BOUND_MS;
                config.lease_ms = 4 * u64::from(BOUND_MS);
                config.asks.zid = super::config_zid(0xa8);
            },
            |config| reading(config, ConcurrentReads::On),
        );
        let other = sim.hand_team_beside(other, &answering);
        let near = world_client(&sim, &asked_at, 3, 0xd3);
        let far = world_client(&sim, &other_at, 4, 0xd4);
        sim.turns_until("CONTROL: both faces owned", || {
            owned(&answering) == 1 && owned(&other) == 1
        });
        let heard = Heard::by(&other);
        let told: Arc<Mutex<Vec<bool>>> = Arc::default();
        let into = told.clone();
        declare(
            &answering.engine_hold(),
            ASKED,
            move |engine, query, row| {
                for _ in 0..REPLIES {
                    let went = reply_own(engine, query, row, &[0x5a; LONG]).is_ok();
                    into.lock().push(went);
                }
            },
        );
        sim.turns_to_rest();
        let end_of = |last, endpoint: &str| {
            let at = endpoint.trim_start_matches("tcp/").parse();
            sim.dialled_from(super::listen::host(last), at.expect("a tcp endpoint"))
                .expect("CONTROL: the client dialled the session")
        };
        let (near_end, far_end) = (end_of(3, &asked_at), end_of(4, &other_at));
        sim.withhold_room(near_end);
        let found = Rc::new(Cell::new(None));
        let (finds, puts, values) = (found.clone(), far.holder().clone(), heard.clone());
        sim.beside_withheld_room(move || {
            for number in 0..PUTS {
                put(&puts, KEY, &[number]);
            }
            let lay = unread_from(far_end);
            beside_the_next_withheld_room(move || {
                finds.set(Some((lay, unread_from(far_end), values.count())));
                room_again(near_end);
            });
        });
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        let (asked, leg) = ask(&*near, ASKED, &opts, None);
        asked.expect("the near client's get is sent");
        sim.turns_until("the callback to return", || told.lock().len() == REPLIES);
        assert!(told.lock().iter().all(|went| *went), "seed {seed:#x}");
        let (lay, left, inside) = found.get().expect("CONTROL: a wait was made");
        assert!(lay > 0, "CONTROL: the puts lay on the link, seed {seed:#x}");
        assert_eq!(
            (left, inside),
            (0, 0),
            "read, handed to nobody, seed {seed:#x}"
        );
        sim.give_room(near_end);
        sim.turns_until("the get to end", || leg.lock().unwrap().ended);
        sim.turns_until("every put to be heard", || {
            heard.count() == usize::from(PUTS)
        });
        let sent: Vec<Vec<u8>> = (0..PUTS).map(|number| vec![number]).collect();
        assert_eq!(*heard.samples.lock(), sent, "seed {seed:#x}");
    });
}

/// The socket of another session of the pool, which a reply that waits in the callback of the last owner
/// left sleeps on, is closed by no end of its link meanwhile: it goes as the wait lets go of it. The owner
/// that holds the other session's face waited in a callback too, which returns first: it reads the face,
/// whose peer left, and ends it. The CONTROLS are that the reply waited still as the face went down. Turned
/// red by a wait that names that socket and holds nothing of it (`Session::read_on_by`), or by a hold that
/// outlasts the wait (`owners::Reach::let_go_read`).
#[cfg(wz_reads_on)]
#[test]
fn another_sessions_socket_a_waiting_reply_sleeps_on_is_open_until_the_wait_ends() {
    use super::get::{ask, remote_get};
    use super::queryable::{declare, reply_own};
    use super::sim::{leave_stream_beside, names_closed, streams_at, Leaves};
    /// More than a link's batches and the session hold of replies this long.
    const REPLIES: usize = 48;
    const LONG: usize = 3_500;
    const ASKED: &str = "demo/asked/x";
    /// The word of a thread of the second owner's, which no thread here has.
    const OWNER: usize = 1;
    /// More turns than the owner takes to read a link's end.
    const TURNS: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (answering, asked_at) = listening_team(&sim, 2, ConcurrentReads::On);
        let at_other = super::listen::host(8);
        let (other, other_at) = world_listener_under(
            &sim,
            at_other,
            |config| {
                config.max_faces = 3;
                config.idle_wait_ms = BOUND_MS;
                config.lease_ms = 4 * u64::from(BOUND_MS);
                config.asks.zid = super::config_zid(0xa8);
            },
            |config| reading(config, ConcurrentReads::On),
        );
        let other = sim.hand_team_beside(other, &answering);
        let near = world_client(&sim, &asked_at, 3, 0xd3);
        let _far = world_client(&sim, &other_at, 4, 0xd4);
        sim.turns_until("CONTROL: both faces owned", || {
            owned(&answering) == 1 && owned(&other) == 1
        });
        let told: Arc<AtomicUsize> = Arc::default();
        let into = told.clone();
        declare(
            &answering.engine_hold(),
            ASKED,
            move |engine, query, row| {
                for _ in 0..REPLIES {
                    let _ = reply_own(engine, query, row, &[0x5a; LONG]);
                    into.fetch_add(1, Ordering::SeqCst);
                }
            },
        );
        sim.turns_to_rest();
        let end_of = |last, endpoint: &str| {
            let at = endpoint.trim_start_matches("tcp/").parse();
            sim.dialled_from(super::listen::host(last), at.expect("a tcp endpoint"))
                .expect("CONTROL: the client dialled the session")
        };
        let (near_end, far_end) = (end_of(3, &asked_at), end_of(4, &other_at));
        sim.withhold_room(near_end);
        let member = other.owner_of_row(0).expect("CONTROL: the face is owned");
        assert_ne!(
            answering.owner_of_row(0),
            Some(member),
            "CONTROL: by another"
        );
        let owner = Rc::new(RefCell::new(other.take_owner_at(member)));
        let found = Rc::new(Cell::new(None));
        let (finds, inside) = (found.clone(), told.clone());
        let (turned, ends, clock) = (owner.clone(), other.engine_hold(), sim.clock());
        sim.beside_withheld_room(move || {
            leave_stream_beside(far_end, Leaves::Reset);
            ends.pool().call_returned(member);
            turned
                .borrow_mut()
                .turn_beside_until(&clock, TURNS, || ends.faces_up() == 0);
            finds.set(Some((
                ends.faces_up() == 0 && inside.load(Ordering::SeqCst) < REPLIES,
                streams_at(at_other),
            )));
            room_again(near_end);
        });
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        answering.pool().marked_as(member, OWNER, || {
            let (asked, _leg) = ask(&*near, ASKED, &opts, None);
            asked.expect("the near client's get is sent");
            sim.turns_until("the callback to return", || {
                told.load(Ordering::SeqCst) == REPLIES
            });
        });
        let owner = Rc::into_inner(owner).expect("what was set beside the wait ran");
        other.give_owner_back(owner.into_inner());
        assert_eq!(names_closed(), 0, "a name closed in a wait, seed {seed:#x}");
        assert_eq!(
            found.get(),
            Some((true, 1)),
            "the face down with the callback under way, and its socket open, seed {seed:#x}"
        );
        assert_eq!(streams_at(at_other), 0, "seed {seed:#x}");
    });
}

/// The wait of a reply in the callback of the last owner left sleeps until the room comes, whatever other
/// sessions the pool has: their links end the sleep as its own do, so what a peer of another session puts
/// meanwhile is taken off its link as it comes. The CONTROLS are that the wait lasted until the room came
/// and that the value was heard after the callback alone. Turned red by a wait that looks at the other
/// sessions every so often (`Session::read_owned_on` naming nothing): a thousand looks for each second of
/// it.
#[cfg(wz_reads_on)]
#[test]
fn a_reply_waiting_in_the_last_owner_looks_at_no_clock() {
    use super::get::{ask, remote_get};
    use super::queryable::{declare, reply_own};
    use super::sim::unread_from;
    /// More than a link's batches and the session hold of replies this long.
    const REPLIES: usize = 48;
    const LONG: usize = 3_500;
    const ASKED: &str = "demo/asked/x";
    const ROOM_US: u64 = 500_000;
    /// One for each reply at most, and those the other peer's value and the KeepAlives end.
    const LOOKS: usize = REPLIES + 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (answering, asked_at) = listening_team(&sim, 1, ConcurrentReads::On);
        let (other, other_at) = world_listener_under(
            &sim,
            super::listen::host(8),
            |config| {
                config.max_faces = 3;
                config.idle_wait_ms = BOUND_MS;
                config.lease_ms = 4 * u64::from(BOUND_MS);
                config.asks.zid = super::config_zid(0xa8);
            },
            |config| reading(config, ConcurrentReads::On),
        );
        let other = sim.hand_team_beside(other, &answering);
        let near = world_client(&sim, &asked_at, 3, 0xd3);
        let far = world_client(&sim, &other_at, 4, 0xd4);
        sim.turns_until("CONTROL: both faces owned", || {
            owned(&answering) == 1 && owned(&other) == 1
        });
        let heard = Heard::by(&other);
        let told: Arc<Mutex<Vec<(bool, usize)>>> = Arc::default();
        let (into, values) = (told.clone(), heard.clone());
        declare(
            &answering.engine_hold(),
            ASKED,
            move |engine, query, row| {
                for _ in 0..REPLIES {
                    let went = reply_own(engine, query, row, &[0x5a; LONG]).is_ok();
                    into.lock().push((went, values.count()));
                }
            },
        );
        sim.turns_to_rest();
        let end_of = |last, endpoint: &str| {
            let at = endpoint.trim_start_matches("tcp/").parse();
            sim.dialled_from(super::listen::host(last), at.expect("a tcp endpoint"))
                .expect("CONTROL: the client dialled the session")
        };
        let (near_end, far_end) = (end_of(3, &asked_at), end_of(4, &other_at));
        sim.withhold_room(near_end);
        let puts = far.holder().clone();
        sim.beside_withheld_room(move || put(&puts, KEY, b"far"));
        let from_us = sim.clock().now_us();
        sim.room_again_at(near_end, from_us + ROOM_US);
        let looks = || answering.takes.slot_waits_made.load(Ordering::SeqCst);
        let before = looks();
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        let (asked, leg) = ask(&*near, ASKED, &opts, None);
        asked.expect("the near client's get is sent");
        sim.turns_until("the callback to return", || told.lock().len() == REPLIES);
        let (made, took_us) = (looks() - before, sim.clock().now_us() - from_us);
        assert!(took_us >= ROOM_US, "CONTROL: {took_us} us, seed {seed:#x}");
        assert!(
            made <= LOOKS,
            "{made} looks in {took_us} us, seed {seed:#x}"
        );
        assert!(
            told.lock().iter().all(|told| *told == (true, 0)),
            "seed {seed:#x}"
        );
        assert_eq!(unread_from(far_end), 0, "seed {seed:#x}");
        sim.turns_until("the get to end", || leg.lock().unwrap().ended);
        sim.turns_until("the far client's value", || heard.count() == 1);
    });
}

/// A link whose read slot another thread holds is looked at again in a while, but where that thread is an
/// owner whose callback waits: the slot is its own until the call returns, and it reads the link on
/// itself, so the last owner's wait sleeps on the rest. The CONTROLS are the same holder in no call that
/// waits, and one that is no owner. Turned red by a wait that looks every so often at a link another
/// waiting owner holds (`Session::held_apart`).
#[cfg(wz_reads_on)]
#[test]
fn a_link_a_waiting_owner_holds_is_left_to_it() {
    /// The words of an owner's thread and of another's, which no thread here has.
    const OWNER: usize = 1;
    const OTHER: usize = 2;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 2, ConcurrentReads::On);
        let _client = world_client(&sim, &endpoint, 3, 0xd3);
        sim.turns_until("CONTROL: the face owned", || owned(&listener) == 1);
        let looks_again = |by| listener.looks_again_at_row_held_by(0, by);
        assert!(looks_again(OWNER), "CONTROL: held by nobody that waits");
        listener.pool().marked_as(0, OWNER, || {
            assert!(!looks_again(OWNER));
            assert!(looks_again(OTHER), "CONTROL: another thread's");
        });
        assert!(looks_again(OWNER), "the call returned");
    });
}

/// A room asked for in one owner's turn on the link another owner reads wakes the reader of that link,
/// whose wait looks for no room of it yet; asked for again before that link was looked at, it wakes no
/// one. The CONTROL is that each face had an owner. Turned red by an ask on a reader's thread that wakes
/// nobody, where the answer it is made for stands until something else ends that owner's wait
/// (`Session::ask_room`). Run under each seed of `SEEDS`.
#[cfg(all(wz_owes_answers, feature = "replay-cache"))]
#[test]
fn room_asked_for_on_another_owners_link_wakes_its_reader() {
    use super::get::{ask, remote_get};
    use super::queryable::declare;
    use wz_capi_port::{AfterAnswer, AfterRefused, Awaited, QueryRow};

    /// The node, which the callback shares.
    struct Shared(AfterAnswer);
    // SAFETY: the world turns every thread of its on the test's own.
    unsafe impl Sync for Shared {}
    unsafe extern "C" fn nothing(_: *mut core::ffi::c_void) {}
    each_seed(|seed| {
        // Kept for good: the session's close runs what waits still.
        let node: &'static Shared = Box::leak(Box::new(Shared(AfterAnswer::awaiting(
            nothing,
            core::ptr::null_mut(),
            Awaited::Room,
        ))));
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 2, ConcurrentReads::On);
        let near = world_client(&sim, &endpoint, 3, 0xd3);
        let far = world_client(&sim, &endpoint, 4, 0xd4);
        sim.turns_until("CONTROL: both faces owned", || owned(&listener) == 2);
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let rung: Arc<Mutex<Vec<bool>>> = Arc::default();
        let (rows, rings) = (kept.clone(), rung.clone());
        declare(&listener.engine_hold(), KEY, move |engine, _, row| {
            let row = engine.keep_query(row).expect("room to keep the query");
            let mut rows = rows.lock();
            rows.push(row.expect("a query of a link"));
            let [others, _] = rows[..] else {
                return;
            };
            for told in [Ok(()), Err(AfterRefused::Waits)] {
                let before = wakes_rung();
                // SAFETY: the node stands for good, and is kept in this session alone.
                let waits =
                    unsafe { engine.after_answer(others, core::ptr::NonNull::from(&node.0)) };
                assert_eq!(waits, told);
                rings.lock().push(wakes_rung() > before);
            }
        });
        sim.turns_to_rest();
        for peer in [&near, &far] {
            let before = kept.lock().len();
            let (asked, _leg) = ask(&**peer, KEY, &remote_get(), None);
            asked.expect("the get is sent");
            sim.turns_until("the query to be kept", || kept.lock().len() > before);
        }
        assert_eq!(*rung.lock(), [true, false], "seed {seed:#x}");
        for row in kept.lock().drain(..) {
            listener.release_query(row);
        }
    });
}

/// A turn of the driver's made while a program's blocking put waits for its link's room waits for
/// nothing, as no turn does whatever a peer does (`wz_capi_port::DrivenSession::turn`): the clock
/// stands where it stood, on the live session and once its links ended it, whose turn lets go of
/// the links the put may be writing on (`Session::driven_close`). CONTROL: the put waited, and the
/// driver ends. Turned red by a build whose put holds at that wait what the turn takes: one with
/// `driven-reader` whose sends wait in place (no `reader-never-waits`), where the turn asks for
/// the send lock the put holds. Run under each seed of `SEEDS`.
#[test]
fn a_drivers_turn_beside_a_put_that_waits_for_room_waits_for_nothing() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    /// More puts than a link's ring holds.
    const PUTS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let peer = world_client(&sim, &endpoint, 3, 0xd3);
        sim.turns_until("CONTROL: the face owned", || owned(&listener) == 1);
        let _heard = Heard::by(&peer);
        sim.turns_to_rest();
        let at = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let far_end = sim
            .dialled_from(super::listen::host(3), at)
            .expect("CONTROL: the client dialled the session");
        sim.withhold_room(far_end);
        let spent = Rc::new(Cell::new(None));
        let (driver, session, clock, finds) = (
            listener.driver_beside(),
            listener.engine_hold(),
            sim.clock(),
            spent.clone(),
        );
        sim.beside_withheld_room(move || {
            let turn_us = || {
                let from_us = clock.now_us();
                let _ = driver();
                clock.now_us() - from_us
            };
            let live_us = turn_us();
            session.end_with_links();
            finds.set(Some((live_us, turn_us())));
        });
        for _ in 0..PUTS {
            if spent.get().is_some() {
                break;
            }
            let _ = listener.publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &[7; 1_000],
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
        }
        assert_eq!(
            spent.get(),
            Some((0, 0)),
            "seed {seed:#x}: the time a turn beside the put's wait took, live and ended"
        );
        room_again(far_end);
        sim.turns_to_rest();
        assert_eq!(
            listener.driver_beside()(),
            wz_capi_port::DrivenTurn::Stopped,
            "seed {seed:#x}: the driver ends once the links are gone"
        );
    });
}

/// Where the faces go to the pool's owners the seat makes no program call: the periodic jobs that
/// come due while it waits on its port alone are run by an owner. CONTROL: the job ran three times.
/// Turned red by a seat that runs the due jobs itself (`Session::make_seat_calls`). Run under each
/// seed of `SEEDS`.
#[cfg(feature = "ticker")]
#[test]
fn the_seat_makes_no_program_call() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let (runs, on_seat) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (count, seated) = (runs.clone(), on_seat.clone());
        let id = listener
            .start_ticker(
                5,
                wz_capi_port::Tick::shared(move || {
                    count.fetch_add(1, Ordering::SeqCst);
                    if seat_turns() {
                        seated.fetch_add(1, Ordering::SeqCst);
                    }
                    true
                }),
            )
            .expect("the listener runs periodic jobs");
        sim.turns_with_time(5, "CONTROL: the job ran three times", || {
            runs.load(Ordering::SeqCst) >= 3
        });
        listener.stop_ticker(id);
        assert_eq!(
            on_seat.load(Ordering::SeqCst),
            0,
            "no call in a turn of the seat"
        );
        assert!(
            listener.takes.calls_owed.load(Ordering::SeqCst) >= 1,
            "the seat owed the runs to an owner"
        );
    });
}

/// A job on `listener` every `period_ms` that counts its runs, and the count.
#[cfg(feature = "ticker")]
fn counting(listener: &TeamSession, period_ms: u64) -> Arc<AtomicUsize> {
    let runs = Arc::new(AtomicUsize::new(0));
    let count = runs.clone();
    listener
        .start_ticker(
            period_ms,
            wz_capi_port::Tick::shared(move || {
                count.fetch_add(1, Ordering::SeqCst);
                true
            }),
        )
        .expect("the listener runs periodic jobs");
    runs
}

/// A periodic job handed to an owner bounds no wait of the seat's while that owner has yet to run
/// it: the seat waits on for what else comes, however long the host gives the owner no processor.
/// CONTROL: the job was handed on, did not run while the owner stood, ran once it turned, and came
/// again a period on with nothing else to end the seat's wait. Turned red by a due that counts the
/// jobs handed on (`Timing::own_timers_us`), at which each wait of the seat is none, and by a job
/// put back with the seat not told (`Session::run_due_tickers`), whose next run waits for the end of
/// a wait bounded without it. Run under each seed of `SEEDS`.
#[cfg(feature = "ticker")]
#[test]
fn a_job_handed_to_an_owner_ends_no_wait_of_the_seat_until_it_ran() {
    const PERIOD_MS: u64 = 200;
    /// Turns of the world while the owner stands still.
    const TURNS: usize = 16;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let runs = counting(&listener, PERIOD_MS);
        sim.turns_to_rest();
        let owner = listener.take_owner();
        sim.advance_ms(PERIOD_MS + 1);
        sim.turn();
        let handed = || listener.takes.calls_owed.load(Ordering::SeqCst);
        assert_eq!(handed(), 1, "seed {seed:#x}: CONTROL: handed to the owner");
        let passes = || listener.takes.passes_ended.load(Ordering::SeqCst);
        let before = passes();
        for _ in 0..TURNS {
            sim.turn();
        }
        assert_eq!(
            passes() - before,
            0,
            "seed {seed:#x}: passes of the seat while the owner has yet to run the job"
        );
        assert_eq!(handed(), 1, "seed {seed:#x}: handed on once");
        assert_eq!(runs.load(Ordering::SeqCst), 0, "CONTROL: the owner stood");
        listener.give_owner_back(owner);
        sim.turns_until("CONTROL: the job ran", || runs.load(Ordering::SeqCst) == 1);
        sim.turns_to_rest();
        sim.advance_ms(PERIOD_MS + 1);
        sim.turns_until("the job's next run", || runs.load(Ordering::SeqCst) == 2);
    });
}

/// A job handed to an owner that had not taken it is due again once a stop of the read takes it
/// back: the program's own read after the stop runs it. CONTROL: handed on, it bounded no wait of
/// the session's, and the stop did not run it. Turned red by a stop that leaves it handed on
/// (`Session::take_back_owed`), whose due no read finds. Run under each seed of `SEEDS`.
#[cfg(feature = "ticker")]
#[test]
fn a_job_a_stop_takes_back_is_due_again() {
    const PERIOD_MS: u64 = 200;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let runs = counting(&listener, PERIOD_MS);
        sim.turns_to_rest();
        let owner = listener.take_owner();
        sim.advance_ms(PERIOD_MS + 1);
        sim.turn();
        assert_eq!(
            listener.takes.calls_owed.load(Ordering::SeqCst),
            1,
            "seed {seed:#x}: CONTROL: handed to the owner"
        );
        assert!(
            u64::from(listener.dues_left_ms()) > PERIOD_MS,
            "seed {seed:#x}: CONTROL: handed on, it bounds no wait"
        );
        listener.end_driver();
        listener.take_back_from_owners();
        assert_eq!(listener.dues_left_ms(), 0, "seed {seed:#x}: due again");
        assert_eq!(
            runs.load(Ordering::SeqCst),
            0,
            "CONTROL: the stop runs none"
        );
        SessionDrive::read(&*listener, false).expect("the session is open");
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "seed {seed:#x}: run by the read after the stop"
        );
        listener.give_owner_back(owner);
    });
}

/// A job handed on runs once in every order of the owner's turn and the stop that takes it back, and
/// is due again a period on. CONTROL: some order had the owner run it, and some the read after the
/// stop. Turned red by a take back that leaves the jobs handed on with no owner to run them
/// (`Session::take_back_owed`), or by a job's row given to two runners.
#[cfg(all(feature = "ticker", feature = "model"))]
#[test]
fn a_job_taken_back_beside_its_owners_turn_runs_once() {
    const PERIOD_MS: u64 = 200;
    let (by_owner, by_read) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (owners, reads) = (by_owner.clone(), by_read.clone());
    super::sim::every_schedule(move |sim| {
        let (listener, _endpoint) = listening_team(sim, 1, ConcurrentReads::On);
        let runs = counting(&listener, PERIOD_MS);
        sim.turns_to_rest();
        let mut owner = listener.take_owner();
        sim.advance_ms(PERIOD_MS + 1);
        sim.turn();
        listener.end_driver();
        let now_us = sim.clock().now_us();
        wz_host_sync::model::scope(|threads| {
            let turned = threads.spawn(move || {
                owner.turn(now_us, &mut Vec::new());
                owner
            });
            listener.take_back_from_owners();
            listener.give_owner_back(turned.join());
        });
        match runs.load(Ordering::SeqCst) {
            0 => {
                assert_eq!(listener.dues_left_ms(), 0, "taken back, it is due again");
                reads.fetch_add(1, Ordering::SeqCst)
            }
            _ => owners.fetch_add(1, Ordering::SeqCst),
        };
        SessionDrive::read(&*listener, false).expect("the session is open");
        assert_eq!(runs.load(Ordering::SeqCst), 1, "run once");
        sim.advance_ms(PERIOD_MS + 1);
        SessionDrive::read(&*listener, false).expect("the session is open");
        assert_eq!(runs.load(Ordering::SeqCst), 2, "due again a period on");
    });
    assert!(by_owner.load(Ordering::SeqCst) > 0, "CONTROL: by the owner");
    assert!(by_read.load(Ordering::SeqCst) > 0, "CONTROL: by the read");
}

/// A job that comes due beside a turn of the owner is handed on and run with the clock standing, in
/// every order of that turn and the seat's. Turned red by a hand whose wake an owner's turn under way
/// spends (`OwnerPool::take_owed`). CONTROL: the job was not due before.
#[cfg(all(feature = "ticker", feature = "model"))]
#[test]
fn a_job_handed_on_beside_its_owners_turn_runs_with_the_clock_standing() {
    const PERIOD_MS: u64 = 200;
    super::sim::every_schedule(|sim| {
        let (listener, _endpoint) = listening_team(sim, 1, ConcurrentReads::On);
        let runs = counting(&listener, PERIOD_MS);
        sim.turns_to_rest();
        assert_eq!(runs.load(Ordering::SeqCst), 0, "CONTROL: not due before");
        let mut owner = listener.take_owner();
        sim.advance_ms(PERIOD_MS + 1);
        let now_us = sim.clock().now_us();
        wz_host_sync::model::scope(|threads| {
            let turned = threads.spawn(move || {
                owner.turn(now_us, &mut Vec::new());
                owner
            });
            sim.turn();
            listener.give_owner_back(turned.join());
        });
        sim.turns_until("the job ran", || runs.load(Ordering::SeqCst) == 1);
    });
}

/// Of two jobs due at once, one whose run lasts holds up only itself: the seat, told that the other
/// is due still, hands it to the owner that is free, with the clock standing. CONTROL: the first
/// ran in the turn of the owner that took both, until the other had run. Turned red by a runner that
/// takes one of the jobs handed to it and leaves the others handed on, or tells no seat of them
/// (`Session::run_due_tickers`).
#[cfg(all(feature = "ticker", feature = "model"))]
#[test]
fn a_job_due_beside_one_whose_run_lasts_goes_to_another_owner() {
    use wz_host_sync::Parker;

    const PERIOD_MS: u64 = 200;
    super::sim::every_schedule(|sim| {
        let (listener, _endpoint) = listening_team(sim, 2, ConcurrentReads::On);
        let (begun, ends) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
        let (runs, until) = (begun.clone(), ends.clone());
        listener
            .start_ticker(
                PERIOD_MS,
                wz_capi_port::Tick::shared(move || {
                    runs.unpark();
                    until.park();
                    false
                }),
            )
            .expect("the listener runs periodic jobs");
        let other = counting(&listener, PERIOD_MS);
        sim.turns_to_rest();
        let mut first = listener.take_owner();
        sim.advance_ms(PERIOD_MS + 1);
        sim.turn();
        let now_us = sim.clock().now_us();
        wz_host_sync::model::scope(|threads| {
            let turned = threads.spawn(move || {
                first.turn(now_us, &mut Vec::new());
                first
            });
            begun.park();
            sim.turns_until("the other job ran beside the first", || {
                other.load(Ordering::SeqCst) == 1
            });
            ends.unpark();
            listener.give_owner_back(turned.join());
        });
    });
}

/// The dialling side's measure of a face that comes up in a turn of the seat (4.6.2 of the
/// Windows I/O note): a client whose link is lost dials again in a turn of its seat, eight times,
/// and the peer it reaches puts as soon as its own face is up, so its puts lie behind its OpenAck
/// in what the client has yet to read. Whatever the seat's turn read past the handshake is handed
/// out by an owner. CONTROL: puts were left with the client's face not up yet, and each was heard
/// once and in order. Turned red by a turn of the seat that hands out what its handshake's last
/// read held (`Session::lead`, a face's step before its give). Run under each seed of `SEEDS`.
#[test]
fn a_redial_whose_peer_puts_at_once_hands_out_nothing_on_the_seat() {
    /// Redials made.
    const REDIALS: u8 = 8;
    /// Puts the peer makes at each.
    const PUTS: u8 = 3;
    let behind = Cell::new(0);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let steady = |config: &mut crate::tests::Stated| {
            config.lease_ms = 4 * u64::from(BOUND_MS);
        };
        let (first, endpoint) = world_listening_on(&sim, SESSION_HOST, steady);
        let config = client_config()
            .with(|config| CoopConfig {
                idle_wait_ms: BOUND_MS,
                lease_ms: 4 * u64::from(BOUND_MS),
                redial_ms: core::num::NonZeroU64::new(50),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xd1),
                ..asks
            })
            .dial(vec![endpoint.clone()]);
        let policy = reading(&config, ConcurrentReads::On);
        let dialler = sim.hand_team(
            sim.open_ip_keyed(
                super::listen::host(3),
                config,
                policy,
                crate::OpenKeyIds::none(),
            )
            .expect("the client opens"),
            1,
        );
        let heard = Heard::by(&dialler);
        sim.turns_until("the listener reached", || first.faces_up() == 1);
        // The seat gives a face to an owner in the first pass that finds something to read, and a
        // listener tells a link it took nothing of its own accord before its keep-alive is due.
        put(&first, KEY, &[REDIALS, 0]);
        let mut sent = vec![vec![REDIALS, 0]];
        sim.turns_until("CONTROL: the client's face owned", || {
            owned(&dialler) == 1 && heard.count() == sent.len()
        });
        let mut peer = first;
        for round in 0..REDIALS {
            let given = dialler.takes.faces_owned.load(Ordering::SeqCst);
            drop(peer);
            sim.turns_until("CONTROL: the client's link lost", || {
                dialler.faces_up() == 0
            });
            peer = world_listening_on(&sim, SESSION_HOST, |config| {
                steady(config);
                config.set_listen(vec![endpoint.clone()]);
                config.asks.zid = config_zid(0xa7 + round);
            })
            .0;
            sim.turns_with_time(10, "the listener reached again", || peer.faces_up() == 1);
            if dialler.faces_up() == 0 {
                behind.set(behind.get() + 1);
            }
            for n in 0..PUTS {
                put(&peer, KEY, &[round, n]);
                sent.push(vec![round, n]);
            }
            sim.turns_until("the listener's puts heard", || heard.count() >= sent.len());
            sim.turns_until("CONTROL: the client's face owned again", || {
                dialler.takes.faces_owned.load(Ordering::SeqCst) > given
            });
        }
        assert_eq!(
            *heard.samples.lock(),
            sent,
            "CONTROL: each put heard once, in the order sent"
        );
        assert_eq!(
            heard.on_seat(),
            0,
            "the seat's turns of {REDIALS} redials handed out what the peer sent past the handshake"
        );
    });
    assert!(
        behind.get() > 0,
        "CONTROL: puts left behind the OpenAck, the client's face not up yet"
    );
}

/// An owner whose client dialled a `udp/` port leaves what lies behind a datagram that came alone to
/// its set's wait, looking there itself less than every other time, and loses none by it: a burst
/// behind the lone ones is heard whole and in order with the world's clock standing, no wait's bound
/// spent. CONTROL: the face is an owner's, and it looked some of the times. Turned red by an owner
/// that says nothing of its wait (`Session::own_pass`), whose link asks the socket once more for
/// each datagram, and by a wait that does not find what the walk left. Run under each seed of
/// `SEEDS`.
#[cfg(feature = "udp-listen")]
#[test]
fn an_owner_leaves_what_lies_behind_a_lone_datagram_to_its_sets_wait() {
    /// The puts sent with the world at rest between them, and those sent at once.
    const LONE: u8 = 64;
    const BURST: u8 = 40;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lease_ms = 4 * u64::from(BOUND_MS);
        let (peer, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
            config.lease_ms = lease_ms;
        });
        let config = client_config()
            .with(|config| CoopConfig {
                idle_wait_ms: BOUND_MS,
                lease_ms,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xd1),
                ..asks
            })
            .dial(vec![endpoint]);
        let policy = reading(&config, ConcurrentReads::On);
        let at = super::listen::host(3);
        let opened = sim.open_ip_keyed(at, config, policy, crate::OpenKeyIds::none());
        let dialler = sim.hand_team(opened.expect("the client opens"), 1);
        let heard = Heard::by(&dialler);
        sim.turns_until("the listener reached", || peer.faces_up() == 1);
        sim.turns_to_rest();
        put(&peer, KEY, b"first");
        sim.turns_until("CONTROL: the client's face owned", || {
            owned(&dialler) == 1 && heard.count() == 1
        });
        sim.turns_to_rest();
        let (began_us, found_none) = (sim.clock().now_us(), sim.empty_receives(at));
        let mut sent = vec![b"first".to_vec()];
        for n in 0..LONE {
            put(&peer, KEY, &[n]);
            sent.push(vec![n]);
            sim.turns_until("the lone put heard", || heard.count() == sent.len());
            sim.turns_to_rest();
        }
        let looked = sim.empty_receives(at) - found_none;
        assert!(
            (1..usize::from(LONE) / 2).contains(&looked),
            "seed {seed:#x}: {looked} receives found nothing behind {LONE} lone puts"
        );
        for n in 0..BURST {
            put(&peer, KEY, &[LONE + n]);
            sent.push(vec![LONE + n]);
        }
        sim.turns_until("the burst heard", || heard.count() == sent.len());
        assert_eq!(*heard.samples.lock(), sent, "seed {seed:#x}");
        assert_eq!(
            sim.clock().now_us(),
            began_us,
            "seed {seed:#x}: no bound spent"
        );
    });
}

/// A connection that arrives while every face is owned and the seat waits on the ports alone is
/// taken at once, not at the seat's wait bound: the port is in what the seat waits on, beside the
/// session's own entry. The world's clock stands from the dial to the second face. CONTROL: the
/// first face owned and the world at rest as the second client dials. Turned red by a seat whose
/// wait leaves the port out once its faces are owned (`LinkSupervisor::put_session_waits`), which
/// takes the connection only at its bound; and, where the session admits one handshake at a time,
/// by a driver's wait that keeps the entries put while the first client's handshake held the port
/// (`Session::driven_waits`). Run under each seed of `SEEDS`, with the handshakes the build admits
/// and with one.
#[test]
fn a_connection_arriving_while_the_faces_are_owned_is_taken_at_once() {
    let taken = |seed, handshakes: Option<usize>| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = team_listener_of(&sim, ConcurrentReads::On, |config| {
            config.accept_pending = handshakes.unwrap_or(config.accept_pending);
        });
        let listener = sim.hand_team(engine, 1);
        let _first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the first face owned", || owned(&listener) == 1);
        sim.turns_to_rest();
        let dialled_us = sim.clock().now_us();
        let _second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the second client's face, owned", || owned(&listener) == 2);
        assert_eq!(
            sim.clock().now_us(),
            dialled_us,
            "the connection was taken with no wait's bound spent"
        );
    };
    each_seed(|seed| {
        for handshakes in [None, Some(1)] {
            taken(seed, handshakes);
        }
    });
}

/// A listener that takes one handshake at once names its port to its driver again as soon as the
/// one under way ended, not at the driver's next wake: a second client is taken with no wait's
/// bound spent. The port is held while the handshake runs, so the entries the seat put meanwhile
/// leave it out, and the turn that ends the handshake serves the session once its read stood up.
/// CONTROL: the first face owned and the world at rest as the second client dials. Turned red by
/// a wait gathered for the driver on the entries kept from before that turn
/// (`Session::driven_waits`). Run under each seed of `SEEDS`.
#[test]
fn a_listener_of_one_handshake_at_once_names_its_port_again_as_it_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 3;
                config.accept_pending = 1;
                config.idle_wait_ms = BOUND_MS;
                config.lease_ms = 4 * u64::from(BOUND_MS);
            },
            |config| reading(config, ConcurrentReads::On),
        );
        let listener = sim.hand_team(engine, 1);
        let _first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the first face owned", || owned(&listener) == 1);
        sim.turns_to_rest();
        let dialled_us = sim.clock().now_us();
        let _second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the second client's face, owned", || owned(&listener) == 2);
        assert_eq!(
            sim.clock().now_us(),
            dialled_us,
            "the connection was taken with no wait's bound spent"
        );
    });
}

/// A face whose link its peer closes while an owner of the team owns it goes down at once, not at
/// the seat's wait bound, and its owner gives it back to the seat: the owner's wait on its set
/// ends at the close, its turn of the face reads the link's end, and a face whose end is over is
/// no longer the owner's (`Session::keeps_owned`), so the seat, woken by the give-back
/// (`Session::back_owned`), turns what is left of it, the clock standing. The row is then the next
/// client's. CONTROL: the face owned before its peer closed. Turned red by an owner that keeps a
/// row at rest (`Session::keeps_owned`), or a close no wait of the team reads before the seat's
/// bound. Run under each seed of `SEEDS`.
#[test]
fn a_face_whose_link_ends_under_its_owner_goes_down_at_once_and_back_to_the_seat() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let heard = Heard::by(&listener);
        let peer = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the face owned", || owned(&listener) == 1);
        sim.turns_to_rest();
        let closed_us = sim.clock().now_us();
        drop(peer);
        sim.turns_until("the listener's face down and given back", || {
            listener.faces_up() == 0 && owned(&listener) == 0
        });
        let next = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the next client's face, owned", || owned(&listener) == 1);
        put(&next, KEY, b"next");
        sim.turns_until("the next client's put", || heard.count() == 1);
        assert_eq!(
            sim.clock().now_us(),
            closed_us,
            "the end and the next face cost no wait's bound"
        );
    });
}

/// A session whose `concurrent-reads` policy is off, as upstream leaves it, has one reader: its
/// stack makes sets and the pool would make an owner, yet no face goes to one, each put handed out
/// in a turn of the seat. CONTROL: the same puts under the policy on are handed out by an owner,
/// none in a turn of the seat. Two places keep it, so it turns red where neither asks whether the
/// session has one reader: the start that opens the pool for it (`Session::open_owners`) and the
/// give (`Session::give_owner`). Run under each seed of `SEEDS`.
#[test]
fn a_session_that_has_one_reader_gives_no_face_to_an_owner() {
    const PUTS: u8 = 20;
    each_seed(|seed| {
        for (reads, on_seat) in [
            (ConcurrentReads::Off, usize::from(PUTS)),
            (ConcurrentReads::On, 0),
        ] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = listening_team(&sim, 1, reads);
            let heard = Heard::by(&listener);
            let peer = world_client(&sim, &endpoint, 3, 0xc1);
            sim.turns_until("both faces up", || {
                listener.faces_up() == 1 && peer.faces_up() == 1
            });
            sim.turns_to_rest();
            for n in 0..PUTS {
                put(&peer, KEY, &[n]);
                sim.turns_until("CONTROL: the put heard", || heard.count() > usize::from(n));
            }
            assert_eq!(heard.on_seat(), on_seat, "handed out in the seat's turns");
            let takes = &listener.takes;
            assert_eq!(
                takes.faces_owned.load(Ordering::SeqCst),
                usize::from(on_seat == 0),
                "faces given to an owner"
            );
        }
    });
}

/// What a send that leaves an owned face's link owing a write wakes is the owner of the face,
/// which waits on the link, and not the session's seat, which does not: the owner is turned at the
/// wake, its bound far off. The reader woken is the record its row was laid with (`LinkReader`),
/// so a link placed after the open takes no memory for it: made, cloned, dropped and woken, it
/// takes nothing of the heap. CONTROL: one face owned, whose owner a turn of the world with no wake
/// leaves in its wait. Turned red by a link's reader that is always the seat (`LinkReader::wake`),
/// or one made in a block of its own (`Session::link_reader`). Run under each seed of `SEEDS`.
#[test]
fn a_write_left_owed_on_an_owned_face_wakes_its_owner_and_takes_no_heap() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let _peer = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the face owned", || owned(&listener) == 1);
        sim.turns_to_rest();
        let passes = || listener.takes.owner_passes.load(Ordering::SeqCst);
        let before = passes();
        sim.turn();
        assert_eq!(passes(), before, "CONTROL: nothing ends the owner's wait");
        let mut woken = 0;
        let allocations =
            super::redial_heap::counted(|| woken = listener.wake_owned_links_readers());
        assert_eq!(woken, 1, "CONTROL: one face owned");
        assert_eq!(
            allocations, 0,
            "the reader of an owned face's link took the heap"
        );
        sim.turn();
        assert_eq!(passes(), before + 1, "the wake ended the owner's wait");
    });
}

/// A row that left an owner in a long turn, had its link end and another placed in it, and came back to
/// that owner before the turn ended, is taken in as one given anew: once the owner read its share again,
/// what the new peer sends ends its wait. Each step is the test's to make: inside a callback of the
/// first owner's, the second takes its other face as stuck and sees that link end, and the seat places a
/// new client's link in the row and gives it back to the first, which holds as few faces as the
/// second. The clock stands from there, so no due of the link hides a socket the set does not hold.
/// CONTROLs: the owner of the row at each step, and the wait that nothing ends before the new
/// client's put. Turned red by an owner that reads its share again by the rows alone
/// (`Owned::follow`): its set holds the closed socket of the link before. Run under each seed of
/// `SEEDS`.
#[test]
fn a_row_that_comes_back_with_another_link_is_read_by_the_owner_that_held_the_last() {
    use std::cell::RefCell;

    use super::sim::{as_another_thread, HandedSession, TurnedOwner};
    use crate::engine::owners::PooledSession;

    /// The put whose callback stands while the row goes round.
    const STANDS: &[u8] = b"stands";
    /// The turns an owner is given to do what it is turned for.
    const ENOUGH: usize = 8;
    /// What passes between two looks of an owner that watches another's turn.
    const LOOK_MS: u64 = 10;

    type Scene = Box<dyn FnOnce()>;
    std::thread_local! {
        /// What the other threads do while the callback stands.
        static BESIDE: RefCell<Option<Scene>> = const { RefCell::new(None) };
    }
    /// What the scene leaves: whether the second owner took the row, whether it gave it back, and
    /// what lives on, the second owner and the new client.
    type Left = Rc<RefCell<Option<(bool, bool, TurnedOwner, HandedSession)>>>;

    fn owner_of(session: &IpEngine, at: usize) -> Option<usize> {
        PooledSession::owners(session).owner_of(at)
    }

    each_seed(|seed| {
        let sim = Rc::new(Sim::new(seed));
        let (listener, endpoint) = listening_team(&sim, 2, ConcurrentReads::On);
        let heard = Arc::new(AtomicUsize::new(0));
        let count = heard.clone();
        listener
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        if sample.payload.to_vec() == STANDS {
                            if let Some(scene) = BESIDE.with(RefCell::take) {
                                as_another_thread(scene);
                            }
                        }
                        count.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        // Each face to the owner holding the fewest: the first, the second, the first again.
        let joins = |last, id, faces| {
            let peer = world_client(&sim, &endpoint, last, id);
            sim.turns_until("CONTROL: the face owned", || owned(&listener) == faces);
            peer
        };
        let slow = joins(3, 0xc1, 1);
        let _other = joins(4, 0xc2, 2);
        let gone = joins(5, 0xc3, 3);
        sim.turns_to_rest();
        let rows: Vec<_> = (0..3).map(|at| owner_of(&listener, at)).collect();
        assert_eq!(rows, [Some(0), Some(1), Some(0)], "CONTROL ({seed:#x})");
        /// The row of the last client.
        const ROW: usize = 2;

        let mut owners = listener.take_owners().into_iter();
        let mut first = owners.next().expect("the first owner");
        let mut second = owners.next().expect("the second owner");
        let left = Left::default();
        let (world, session, into) = (sim.clone(), listener.engine_hold(), left.clone());
        let at = endpoint.clone();
        let beside = move || {
            for _ in 0..ENOUGH {
                if owner_of(&session, ROW) == Some(1) {
                    break;
                }
                second.turn_as_its_thread(&world);
                world.advance_ms(LOOK_MS);
            }
            let taken = owner_of(&session, ROW) == Some(1);
            drop(gone);
            for _ in 0..ENOUGH {
                if owner_of(&session, ROW) != Some(1) {
                    break;
                }
                second.turn_as_its_thread(&world);
            }
            let given_back = owner_of(&session, ROW).is_none();
            let new = world_client(&world, &at, 6, 0xc4);
            world.turns_until("CONTROL: the row the first owner's again", || {
                owner_of(&session, ROW) == Some(0)
            });
            *into.borrow_mut() = Some((taken, given_back, second, new));
        };
        let delivering = listener.engine_hold();
        let scene: Scene = Box::new(move || delivering.beside_own_delivery(beside));
        BESIDE.with(|beside| *beside.borrow_mut() = Some(scene));
        put(&slow, KEY, STANDS);
        assert!(first.wait_ends(&sim), "CONTROL: the slow put ({seed:#x})");
        first.turn_as_its_thread(&sim);
        assert_eq!(heard.load(Ordering::SeqCst), 1, "CONTROL ({seed:#x})");
        let (taken, given_back, _second, new) = left.take().expect("the scene ran in the callback");
        assert!(taken, "CONTROL: the second owner's ({seed:#x})");
        assert!(given_back, "CONTROL: its link ended ({seed:#x})");

        // Its share moved, which it reads again at this turn, and what the new link brought so far.
        for _ in 0..ENOUGH {
            first.turn_as_its_thread(&sim);
            if !first.wait_ends(&sim) {
                break;
            }
        }
        assert!(!first.wait_ends(&sim), "CONTROL: nothing left ({seed:#x})");
        put(&new, KEY, b"new");
        assert!(
            first.wait_ends(&sim),
            "the first owner's set holds the row's new link ({seed:#x})"
        );
        first.turn_as_its_thread(&sim);
        assert_eq!(heard.load(Ordering::SeqCst), 2, "the new client's put");
    });
}

/// An owner that finds the read slot of a face its wait found ready held elsewhere sleeps till the
/// holder lets go of it, which wakes the owner: the input is heard then, the clock standing. CONTROL:
/// the owner tried the slot while it was held, and heard nothing. Turned red by a holder that wakes
/// nobody (`SlotHold`'s drop), whose owner looks again as its own time comes, or by an owner that
/// leaves no tell (`Session::owners_slot`). Run under each seed of `SEEDS`.
#[test]
fn a_slot_let_go_of_wakes_the_owner_that_found_it_held() {
    /// The one listened row a link is taken into first.
    const AT: usize = 0;
    /// The turns the owner is given to find the put.
    const ENOUGH: usize = 8;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let heard = Heard::by(&listener);
        let peer = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the face owned", || owned(&listener) == 1);
        sim.turns_to_rest();
        let mut owner = listener.owner_beside(&sim);
        let tries = || listener.takes.read_slot_takes.load(Ordering::SeqCst);
        let before = tries();
        listener
            .beside_held_slot(AT, || {
                put(&peer, KEY, b"held");
                for _ in 0..ENOUGH {
                    if tries() != before {
                        break;
                    }
                    let again = owner().expect("the team has an owner");
                    assert!(!again, "no turn at once while the slot is held ({seed:#x})");
                }
            })
            .expect("the face's row");
        assert_ne!(tries(), before, "CONTROL: the slot was tried ({seed:#x})");
        assert_eq!(heard.count(), 0, "CONTROL: held meanwhile ({seed:#x})");
        sim.turns_until("the put, once the slot was free", || heard.count() == 1);
    });
}

/// The seat wakes an owner for a face it gave once the face's read slot is free: the owner's one turn
/// at the wake, made before the seat goes on, as on a host whose one processor runs the owner first,
/// takes the face in and steps it. Turned red by a wake made while the seat holds the slot
/// (`Session::give_owner`), at which the owner finds it held and, where that leaves it no wait
/// (`Session::owned_wait_ms`), looks again without end. Run under each seed of `SEEDS`.
#[test]
fn an_owner_woken_for_a_given_face_takes_it_in_that_turn() {
    use std::cell::RefCell;

    use crate::engine::owners::PooledSession;

    /// The turns an owner that looks again with no wait is given.
    const ENOUGH: usize = 8;
    /// The one listened row a link is taken into first.
    const AT: usize = 0;

    // Given in the turn its link came up in, and by the first pass of a read armed once it was up.
    let scene = |seed: u64, up_before: bool| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = team_listener(&sim, ConcurrentReads::On);
        let peer = || world_client(&sim, &endpoint, 3, 0xc1);
        let before = up_before.then(|| {
            let driven = sim.beside(&engine);
            let peer = peer();
            sim.turns_until("CONTROL: the face up", || engine.faces_up() == 1);
            sim.turns_to_rest();
            drop(driven);
            peer
        });
        let listener = sim.hand_team(engine, 1);
        // At each wake that finds the face an owner's: the turns until one leaves the owner a wait,
        // and whether the face was stepped in them.
        let seen: Rc<RefCell<Vec<(usize, bool)>>> = Rc::default();
        let (session, note) = (listener.engine_hold(), Rc::clone(&seen));
        let mut owner = listener.owner_beside(&sim);
        sim.beside_set_wakes(move || {
            let steps = || session.takes.owner_steps[1].load(Ordering::SeqCst);
            let before = steps();
            let mut turns = 0;
            while turns < ENOUGH {
                let Some(again) = owner() else { break };
                turns += 1;
                if !again {
                    break;
                }
            }
            if turns > 0 && PooledSession::owners(&*session).owner_of(AT).is_some() {
                note.borrow_mut().push((turns, steps() > before));
            }
        });
        let peer = before.unwrap_or_else(peer);
        if up_before {
            // A step that waits for nothing walks no row while nothing came since the last.
            put(&peer, KEY, b"for the pass");
        }
        sim.turns_until("CONTROL: the face owned", || owned(&listener) == 1);
        assert_eq!(
            seen.borrow().first(),
            Some(&(1, true)),
            "the wake of the give (up before: {up_before}, seed {seed:#x})"
        );
    };
    each_seed(|seed| {
        for up_before in [false, true] {
            scene(seed, up_before);
        }
    });
}

/// A face whose read finds its send place held by another thread's send stays its owner's: what the
/// read leaves to that send's holder the holder wakes the owner for, so the peer's next put is
/// handed out by the owner too, where a callback may block. The peer's two puts are read beside a
/// write of the session's own put to it, which holds the place. CONTROL: the read told that it waits
/// for that holder, and both puts were heard. Turned red by a face given back to the seat for that
/// wait (`Session::ownable`), whose turn hands out the second. Run under each seed of `SEEDS`.
#[cfg(all(wz_place_waits, not(wz_dial_alone), wz_runtime_link_owes))]
#[test]
fn a_face_whose_send_place_is_held_stays_with_its_owner() {
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 1, ConcurrentReads::On);
        let peer = Rc::new(world_client(&sim, &endpoint, 3, 0xd3));
        sim.turns_until("CONTROL: the face owned", || owned(&listener) == 1);
        let heard = Heard::by(&listener);
        let _hears = Heard::by(&peer);
        sim.turns_to_rest();
        let waited = Rc::new(Cell::new(false));
        sim.beside_stream_writes({
            let (session, heard) = (listener.engine_hold(), heard.clone());
            let (peer, waited) = (Rc::clone(&peer), Rc::clone(&waited));
            let mut puts = 0;
            move || {
                if puts > 0 {
                    return;
                }
                for n in 1..=2 {
                    puts = n;
                    put(&peer, KEY, &[n]);
                    for _ in 0..64 {
                        if heard.count() >= usize::from(n) {
                            break;
                        }
                        super::sim::turn_beside();
                    }
                    waited.set(waited.get() || session.face_waits_for_place(0));
                }
            }
        });
        // Express, so the put is written by its own call.
        listener
            .publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                b"held",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_express(true),
            )
            .expect("the link takes the put");
        sim.stop_beside_stream_writes();
        sim.turns_until("CONTROL: both puts heard", || heard.count() == 2);
        assert!(
            waited.get(),
            "CONTROL seed {seed:#x}: a read found the place held"
        );
        assert_eq!(heard.on_seat(), 0, "seed {seed:#x}: handed out in the seat");
    });
}

/// A face whose link waits for a buffer another link holds stays its owner's, which reads it once
/// the buffer is free, so what it then reads is handed out by the owner. One peer's chain of
/// fragments stops after its first, which holds the session's one chain buffer, and another's first
/// fragment comes meanwhile. CONTROL: that fragment was held for the buffer, and both messages
/// were heard whole. Turned red by a face given back to the seat for that wait
/// (`Session::ownable`), whose second message is then no owner's to read. Run under each seed of
/// `SEEDS`.
#[cfg(all(feature = "reassembly-router", not(feature = "grow-with-peers")))]
#[test]
fn a_face_that_waits_for_a_buffer_stays_with_its_owner() {
    use super::sim::{beside_the_next_withheld_room, room_for_one_write, turn_beside};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    /// The peers' batches, and a message of more fragments than a link's queue holds, so one write
    /// never carries a chain whole.
    const BATCH: u16 = 200;
    const WHOLE: usize = 3_900;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 3;
                config.idle_wait_ms = BOUND_MS;
                config.lease_ms = 4 * u64::from(BOUND_MS);
                config.limits = super::entity_tables::lowered(|limits| {
                    limits
                        .select_reassembly_chains(wz_session_core::limit_binding::Quota::at_most(1))
                });
            },
            |config| super::in_routers(reading(config, ConcurrentReads::On)),
        );
        let listener = sim.hand_team(engine, 1);
        let dialler = |last: u8, id: u8| {
            sim.open_handed(
                super::listen::host(last),
                client_config()
                    .with(|config| CoopConfig {
                        batch_size: BATCH,
                        lease_ms: 4 * u64::from(BOUND_MS),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(id),
                        ..asks
                    })
                    .dial(vec![endpoint.clone()]),
            )
        };
        let (first, second) = (dialler(3, 0xd3), dialler(4, 0xd4));
        sim.turns_until("CONTROL: both faces owned", || owned(&listener) == 2);
        let heard = Heard::by(&listener);
        sim.turns_to_rest();
        let send = |peer: &IpEngine, byte: u8| {
            peer.publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &[byte; WHOLE],
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
            .expect("the link takes the put");
        };
        let at = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let held = |session: &IpEngine| -> u32 {
            [0, 1]
                .map(|row| session.face_rx_paths(row).map_or(0, |p| p.fragment_held))
                .iter()
                .sum()
        };
        let found = Rc::new(Cell::new(0));
        sim.withhold_room(at);
        sim.beside_withheld_room({
            let (session, found) = (listener.engine_hold(), Rc::clone(&found));
            move || {
                // The first peer's first fragment, read: its chain holds the buffer.
                room_for_one_write(at);
                beside_the_next_withheld_room(move || {
                    (0..8).for_each(|_| turn_beside());
                    // The second peer's first fragment, which finds none.
                    beside_the_next_withheld_room(move || {
                        room_for_one_write(at);
                        beside_the_next_withheld_room(move || {
                            (0..8).for_each(|_| turn_beside());
                            found.set(held(&session));
                            room_again(at);
                        });
                    });
                    send(&second, 2);
                });
            }
        });
        send(&first, 1);
        sim.turns_until("CONTROL: both messages heard", || heard.count() == 2);
        assert!(
            found.get() > 0,
            "CONTROL seed {seed:#x}: a fragment was held for the buffer"
        );
        let mut whole = heard.samples.lock().clone();
        whole.sort();
        assert_eq!(whole, [vec![1; WHOLE], vec![2; WHOLE]], "seed {seed:#x}");
        assert_eq!(heard.on_seat(), 0, "seed {seed:#x}: handed out in the seat");
    });
}

/// The puts of each of three peers are handed out once each and in the order the peer made them,
/// while the peers' faces are stepped by the team's two owners, the first puts sent before the seat
/// gave the faces. CONTROL: every face was given. Turned
/// red by a face given whose input its owner does not wait on (`Session::give_owner`, the set's
/// hold), which stalls the puts behind it. Run under each seed of `SEEDS`.
#[test]
fn a_read_team_hands_each_peers_puts_out_once_and_in_order() {
    const PUTS: u8 = 200;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_team(&sim, 2, ConcurrentReads::On);
        let heard = Heard::by(&listener);
        let peers = [(3, 0xc1), (4, 0xc2), (5, 0xc3)]
            .map(|(host, id)| world_client(&sim, &endpoint, host, id));
        for n in 0..PUTS {
            for (from, peer) in (0u8..).zip(&peers) {
                put(peer, KEY, &[from, n]);
            }
            // A turn now and then, so a step finds one put here and a batch of them there.
            if n % 3 == 0 {
                sim.turn();
            }
        }
        let expected = usize::from(PUTS) * peers.len();
        sim.turns_until("every put heard", || heard.count() >= expected);
        sim.turns_to_rest();
        assert_eq!(owned(&listener), 3, "CONTROL: every face was given");
        assert_eq!(
            listener.takes.rows_stepped_twice.load(Ordering::SeqCst),
            0,
            "no face stepped by two reads at once"
        );
        assert_eq!(
            listener
                .takes
                .faces_left_to_followers
                .load(Ordering::SeqCst),
            0,
            "the seat of a team of owners left no face to a follower"
        );
        let samples = heard.samples.lock();
        for from in 0u8..3 {
            let sent: Vec<u8> = samples
                .iter()
                .filter(|sample| sample[0] == from)
                .map(|sample| sample[1])
                .collect();
            assert_eq!(
                sent,
                (0..PUTS).collect::<Vec<_>>(),
                "peer {from}'s puts, each handed out once, in order"
            );
        }
    });
}

/// What the checker searches of a path's receive task beside the stop that ends its run.
#[cfg(all(feature = "link-tasks", feature = "model"))]
mod searches {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_host_sync::model::unsearched;
    use wz_host_sync::yield_now;
    use wz_session_core::link_settings::{LinkSettings, LinkStatements, PathTasks};
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::ConcurrentReads;
    use wz_session_core::sink::SampleRef;

    use super::super::sim::{every_schedule, SimEngine, STAND_IN_AT};
    use super::super::{CatchAll, Command};
    use super::KEY;

    /// Turns of a session or of a thread beside it within which what a search waits for comes.
    const TURNS: usize = 256;

    /// Wait until `done`, each other thread of the search let run after each `turn`.
    fn until(what: &str, mut turn: impl FnMut(), mut done: impl FnMut() -> bool) {
        for _ in 0..TURNS {
            if done() {
                return;
            }
            turn();
            yield_now();
        }
        panic!("{what} did not come within {TURNS} turns");
    }

    /// A link the seat turns between the end of a run and the end of the path's receive task of
    /// that run is not that task's: the stop, once it joined the task, leaves the link owned by
    /// none, and the receive task of the next run is given it and hands out what comes over it. What
    /// is searched is that overlap, from the run's end to the join: the task's start before it and
    /// the next run after it are one schedule each.
    /// CONTROL: in some schedule the task still took faces in once the seat had turned the link;
    /// and the next run's task owns it. Turned red by a face given to a task in any run but the
    /// one the task lets go of it in (`Session::give_path`): the row stays marked, and no thread
    /// reads its link.
    #[test]
    fn a_link_turned_between_a_runs_end_and_its_tasks_is_read_in_the_next_run() {
        let beside_the_task = Arc::new(AtomicUsize::new(0));
        let seen = beside_the_task.clone();
        every_schedule(move |sim| {
            sim.makes_ready_sets();
            let router = sim.stand_in(CatchAll::None);
            let dialled = format!("udp/{STAND_IN_AT}");
            let receive = PathTasks {
                receive: true,
                ..PathTasks::NONE
            };
            let mut statements = LinkStatements::new();
            statements
                .state_path("own", &[&dialled], LinkSettings::default(), receive)
                .expect("a path of one endpoint");
            let config = sim.config().dial(vec![dialled.clone()]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("a build with a team admits it on");
            let engine = sim.open_stating_under(config, statements, policy);
            let heard = Arc::new(AtomicUsize::new(0));
            let into = heard.clone();
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                            into.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            let step = |engine: &SimEngine| {
                let _ = SessionDrive::step_once(engine, 0);
                sim.turn();
            };
            let begin = || {
                let run = engine.start_paths_alone();
                until("the task's body", || {}, || engine.path_reads(0));
                run
            };
            let run = unsearched(begin);
            // The two halves of a stop, the seat's turn of the link between them.
            engine.end_reader_run();
            router.send(Command::Push(KEY, b"1"));
            until(
                "the seat's turn",
                || step(&engine),
                || heard.load(Ordering::SeqCst) == 1,
            );
            seen.fetch_add(usize::from(engine.path_reads(0)), Ordering::SeqCst);
            engine.join_paths_of(run);
            assert_eq!(engine.rows_of_path_task(0), 0, "owned past its task's end");
            unsearched(|| {
                let run = begin();
                for n in 2..=3 {
                    router.send(Command::Push(KEY, b"1"));
                    until(
                        "a put of the next run",
                        || step(&engine),
                        || heard.load(Ordering::SeqCst) == n,
                    );
                }
                assert_eq!(engine.rows_of_path_task(0), 1, "CONTROL: its own task's");
                engine.end_reader_run();
                engine.join_paths_of(run);
                assert_eq!(engine.rows_of_path_task(0), 0);
                SessionDrive::close(&*engine);
            });
        });
        assert!(
            beside_the_task.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the task took faces in after the seat's turn"
        );
    }

    /// A put on a text that is no key expression, taken into the lane of a path's dispatch task, is
    /// counted once where the task hands it to nobody, and the put behind it is heard. The threads take
    /// their turns in one order, as the count is one hold's and no order parts it. The CONTROLs are the puts a subscriber hears, which count nothing, each
    /// handed by the task. Turned red by a walk of the task's that meets no row and says nothing
    /// (`Session::met_none`).
    #[cfg(all(feature = "link-dispatch", feature = "session-counts"))]
    #[test]
    fn a_put_on_a_text_that_is_no_key_is_counted_by_the_paths_dispatch_task() {
        use wz_capi_port::SessionApi;

        every_schedule(|sim| {
            wz_host_sync::model::in_one_order();
            sim.makes_ready_sets();
            let router = sim.stand_in(CatchAll::None);
            let dialled = format!("udp/{STAND_IN_AT}");
            let tasks = PathTasks {
                receive: true,
                dispatch_bytes: core::num::NonZeroUsize::new(4_096),
                ..PathTasks::NONE
            };
            let mut statements = LinkStatements::new();
            statements
                .state_path("own", &[&dialled], LinkSettings::default(), tasks)
                .expect("a path of one endpoint");
            let config = sim.config().dial(vec![dialled.clone()]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("a build with a team admits it on");
            let engine = sim.open_stating_under(config, statements, policy);
            let heard = Arc::new(AtomicUsize::new(0));
            let into = heard.clone();
            engine
                .declare_entity_on_wire(
                    "**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                            into.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            // Asleep, not standing back: the receive task's wait spins in a world, and of two threads that
            // yield to each other a third is never chosen.
            let rest = || wz_host_sync::sleep(std::time::Duration::from_millis(1));
            let step = || {
                let _ = SessionDrive::step_once(&*engine, 0);
                sim.turn();
                rest();
            };
            let dispatched = || engine.takes.dispatched.load(Ordering::SeqCst);
            let dropped = || {
                let counts = SessionApi::session_counts(&*engine);
                counts.expect("an open session").messages_dropped
            };
            let hears = |so_far: usize| {
                router.send(Command::Push(KEY, b"1"));
                until("the put", step, || heard.load(Ordering::SeqCst) == so_far);
            };
            let run = engine.start_paths_alone();
            until("the task's body", rest, || engine.path_reads(0));
            // The lane takes nothing in before its task's body runs, and a put is then handed where it
            // is read.
            let mut so_far = 0;
            while dispatched() == 0 {
                so_far += 1;
                assert!(so_far < TURNS, "the task hands no put");
                hears(so_far);
            }
            heard.store(0, Ordering::SeqCst);
            assert_eq!(dropped(), 0, "CONTROL: a put heard");
            let before = dispatched();
            sim.rewrite_next(KEY.as_bytes(), b"demo//wned/x");
            router.send(Command::Push(KEY, b"1"));
            until("the put to be counted", step, || dropped() != 0);
            assert_eq!(heard.load(Ordering::SeqCst), 0);
            hears(1);
            assert_eq!(dispatched() - before, 2, "CONTROL: both by the task");
            assert_eq!(dropped(), 1, "counted once");
            engine.end_reader_run();
            engine.join_paths_of(run);
            SessionDrive::close(&*engine);
        });
    }
}
