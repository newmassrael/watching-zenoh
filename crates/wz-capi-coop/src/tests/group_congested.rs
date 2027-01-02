// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A member whose group socket fills. Each put is written through the group's transmit state on
//! the putting thread and offered to the socket from where it was encoded; what a full socket
//! makes of it is the session's `multicast-send-hold` policy, which only a build with the hold
//! can turn on: on, the link keeps the frame and the next put offers it first and waits for the
//! socket within its own wait; off, the put waits within that wait for the socket to take the
//! frame, and is a counted drop past it. The member and its socket are the simulated world's
//! (`tests::world_group`), so a wait spends the world's clock alone and its length is read to the
//! microsecond, and what another thread or the network card does while a sender waits runs inside that wait
//! (`Sim::beside_withheld_room`). Each test runs under every seed, in both forms of the engine's
//! calls: one a read task steps (`threads`) and one whose own reads do; either way nothing reads
//! the session until a test does. The replies a program's transport has no room for run over that
//! transport, whose link asks the room of each message (`DatagramSocket::ROOM_IS_ASKED`).

#[cfg(all(
    feature = "threads",
    feature = "multicast-send-hold",
    any(
        not(wz_place_turns),
        all(feature = "queryable", feature = "udp-listen")
    )
))]
use std::cell::Cell;
#[cfg(all(
    feature = "threads",
    feature = "multicast-send-hold",
    any(
        not(wz_place_turns),
        all(feature = "queryable", feature = "udp-listen")
    )
))]
use std::rc::Rc;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FanoutError, SessionDrive, WireKey};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
#[cfg(feature = "multicast-send-hold")]
use wz_session_core::policy::MulticastSendHold;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;

use super::client_config;
use super::sim::{each_seed, SetClock, Sim, SimUdpSocket, SESSION_HOST};
use super::world_group::{open_member_under, MemberEngine, GROUP_AT};
use crate::EngineHold;

#[cfg(all(feature = "model", feature = "push", feature = "threads"))]
mod closing;
// Searched by `sim::drawn_schedules`, which is of these builds.
#[cfg(all(
    wz_lays_on_groups,
    feature = "app-transport",
    feature = "lease-beside-read",
    feature = "link-facts",
    feature = "listen",
    feature = "liveliness",
    feature = "model",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod laid;
#[cfg(all(
    feature = "push",
    feature = "listen",
    feature = "multicast-beside-unicast",
    wz_face_places,
    wz_peer_progress
))]
mod one_limit;
// Stepped by the turns of `super::group_stack::Turns`, which are of these builds.
#[cfg(all(
    feature = "app-transport",
    feature = "multicast-send-hold",
    any(
        feature = "listen",
        feature = "multicast-beside-unicast",
        feature = "threads"
    )
))]
mod owed;
#[cfg(all(
    feature = "link-facts",
    feature = "listen",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "udp-listen",
    wz_face_places,
    wz_peer_progress,
    not(feature = "multicast-send-hold")
))]
mod own_sends;
#[cfg(all(feature = "app-transport", feature = "push", wz_face_places))]
mod program_wait;
#[cfg(any(
    all(feature = "app-transport", feature = "push", wz_face_places),
    all(
        feature = "push",
        feature = "query",
        feature = "queryable",
        any(feature = "threads", feature = "link-facts"),
        feature = "udp-listen"
    )
))]
mod refused;
#[cfg(feature = "send-wait")]
mod send_wait;
#[cfg(all(
    wz_place_turns,
    feature = "threads",
    feature = "model",
    feature = "multicast-send-hold"
))]
mod turns;
#[cfg(all(
    feature = "liveliness",
    any(feature = "app-transport", feature = "multicast-send-hold")
))]
mod untold;

/// What a droppable put waits for room, at most, in microseconds.
const DROP_WAIT: u64 = 20_000;
/// What a blocking put waits for room, at most, in microseconds.
const CLOSE_WAIT: u64 = 300_000;
/// How long the socket stays full under a put that waits for it, in microseconds: past a droppable
/// put's own wait, and within a blocking one's.
const FULL_FOR: u64 = 5 * DROP_WAIT;
/// What the looks a wait for room is made of may add to it, in microseconds.
const LOOKS: u64 = 2 * wz_runtime_coop::session_drive::LOOK_US;
/// The batch the group's members state (`world_group::open_member_under`).
const GROUP_BATCH: usize = 2_048;
/// A payload that fills most of a frame of its own: two do not share a datagram.
const PAYLOAD: [u8; 1_000] = [0x5a; 1_000];

/// A droppable put to a full group and a full link beside it, sent on each under the lock they share,
/// waits `wait_before_drop` in all. CONTROL: one the full link alone holds up waits as long. Turned red
/// by a wait for the link that begins as the group's ends (`Session::left_for_a_group`,
/// `Session::write_lane`).
#[cfg(all(
    wz_one_send_place,
    feature = "push",
    feature = "listen",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_droppable_put_has_one_wait_for_a_full_group_and_a_full_link() {
    /// More puts than a link keeps of its own before one waits.
    const MOST: usize = 4_096;
    let one_wait = DROP_WAIT..=DROP_WAIT + LOOKS;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let to = SocketAddr::new(SESSION_HOST, 7447);
        let listens = |config: &mut crate::tests::Stated| {
            config.lease_ms = 60_000;
            config.tx_queue.expiry_keeps_session = true;
            config.set_listen(vec![format!("tcp/{to}")]);
        };
        let member = filling_member_of(&sim, listens, |_| {});
        let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        let catch_all = crate::tests::CatchAll::None;
        let whatami = wz_session_core::WhatAmI::Client;
        let peer = sim.dialler().tcp(host, to, 0xc1, whatami, catch_all);
        sim.reads_until(&member, "the peer's link", || {
            peer.established() && member.faces_up() == 1
        });
        sim.withhold_room(sim.dialled_from(host, to).expect("the peer dialled"));
        // A wait nothing ends spends the world's clock, as a host's does.
        sim.spend_idle_waits();
        let waited_us = || answer_with(&sim, &member, CongestionControl::Drop).1;
        let alone = (0..MOST).map(|_| waited_us()).find(|&us| us != 0);
        assert!(
            alone.is_some_and(|us| one_wait.contains(&us)),
            "CONTROL: {alone:?}"
        );
        sim.fill_group_for(GROUP_AT, FULL_FOR);
        let both = waited_us();
        assert!(one_wait.contains(&both), "held {both} us (seed {seed:#x})");
        SessionDrive::close(&*member);
    });
}

/// What `Session::group_congestion_drops` answers once `drops` messages were dropped: nothing in a
/// build whose links count none.
pub(super) fn counted(drops: usize) -> Option<usize> {
    cfg!(feature = "transport-stats").then_some(drops)
}

/// A member of the world of `seed` with the two waits above, whose beacons are a minute apart, so
/// none leaves in a test but those of its opening, which are over, its policies changed by `select`.
fn open_filling(
    seed: u64,
    select: impl FnOnce(&mut SessionPolicy),
) -> (Sim, EngineHold<MemberEngine>) {
    open_filling_with(seed, |_| {}, select)
}

/// [`open_filling`], its config changed by `tune` before the open.
fn open_filling_with(
    seed: u64,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
) -> (Sim, EngineHold<MemberEngine>) {
    let sim = Sim::new(seed);
    let member = filling_member_of(&sim, tune, select);
    (sim, member)
}

/// The member [`open_filling_with`] opens, of the world `sim`.
fn filling_member_of(
    sim: &Sim,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
) -> EngineHold<MemberEngine> {
    let member = open_member_under(
        sim,
        SESSION_HOST,
        1,
        |config| {
            config.tx_queue = TxQueueConf {
                wait_before_drop_us: DROP_WAIT,
                wait_before_close_us: CLOSE_WAIT,
                no_progress_us: None,
                ..client_config().tx_queue
            };
            config.groups[0].profile.lease_ms = 180_000;
            config.groups[0].profile.join_interval_ms = 60_000;
            tune(config);
        },
        select,
    );
    sim.opening_passes(|| SessionDrive::step_once(&*member, 0).expect("the session steps"));
    member
}

/// The queries of a member that one whose own socket has no room cannot answer each end once the socket
/// has room again, that member asking for tokens among them, and whether the session tells its
/// declarations in turns or in one: each answer refused is counted lost once, and no end is. The CONTROLs
/// are that each answer was refused and that none ended meanwhile. Turned red by ends owed that are sent
/// into the datagram of an answer to those asks and let go of as sent, though it was refused
/// (`GroupTx::together`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "interest-answer",
    feature = "liveliness",
    feature = "link-facts",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "udp-listen",
    wz_owes_answers
))]
#[test]
fn every_query_a_member_of_a_full_socket_could_not_answer_ends_once_it_has_room() {
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_capi_port::{
        GetOf, GetOrder, ListenerAsk, LivelinessSink, PeerLists, QblId, QueryRow, QueryableSink,
        ReplyCallback,
    };
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyFrom};
    use wz_session_core::replay_pacing::ReplayPacing;
    use wz_session_core::reply_sink::ReplyRef;

    const ASKED: usize = 20;
    const ASKS_AT: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 200));
    const KEY: &str = "demo/group/asked";
    let lost = |of: &MemberEngine| {
        wz_capi_port::SessionApi::session_link_counts(of).messages_lost_this_life
    };
    each_seed(|seed| {
        for (full_ms, paced) in [(100, false), (3_000, false), (3_000, true)] {
            if paced && !ReplayPacing::REACHABLE {
                continue;
            }
            let case = format!("full for {full_ms} ms, paced {paced}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let member = |at, id| open_member_under(&sim, at, id, |_| {}, |_| {});
            let asked = member(SESSION_HOST, 0xa1);
            let asks = member(ASKS_AT, 0xb2);
            let _handed = [&asked, &asks].map(|member| sim.beside(member));
            let listed = || [&asked, &asks].map(|member| member.group_member_zids().len());
            sim.turns_with_time(10, "the members to list each other", || listed() == [1, 1]);
            if paced {
                asked
                    .set_replay_pacing(ReplayPacing::new(16, 20))
                    .expect("a pace");
            }
            let refused = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&refused);
            let reach = EngineHold::downgrade(&asked);
            let answers = QueryableSink::shared(
                move |query: &QueryRef<'_>, row: QueryRow, _queryable: QblId| {
                    let engine = reach.upgrade().expect("the session answering its query");
                    let answer = AnswerParts::keyed(query.keyexpr, b"answered");
                    let parts = (&answer).into();
                    let from = ReplyFrom::default();
                    if engine
                        .reply_query(row, query.keyexpr, &parts, from)
                        .is_err()
                    {
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                },
            );
            asked
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    ListenerAsk::queryable(Locality::Remote, false, false, answers),
                )
                .expect("the engine has queryables in this build");
            let get = || {
                let heard = Arc::new(());
                let into = Arc::clone(&heard);
                let mut opts = QueryOptions::get();
                opts.allowed_destination = Locality::Remote;
                opts.timeout_ms = 60_000;
                let key = WireKey::literal();
                let order = GetOrder::plain(KEY, &key, GetOf::Query(opts.ask()));
                let issued = asks.issue_get(
                    &order,
                    None,
                    ReplyCallback::shared(move |_view: &ReplyRef<'_>| {
                        let _ = &into;
                    }),
                );
                assert_eq!(issued, Ok(1), "one leg: the group");
                heard
            };
            let watch = || {
                let sink = LivelinessSink::shared(|_| {});
                asks.declare_entity_on_wire(
                    "demo/alive/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::liveliness_subscriber(true, sink),
                )
                .expect("the engine has liveliness");
            };
            let ended = |heard: &[Arc<()>]| {
                let ended = |heard: &&Arc<()>| Arc::strong_count(heard) == 1;
                heard.iter().filter(ended).count()
            };
            let for_ms = |ms: u64| {
                for _ in 0..ms / 10 {
                    sim.turns_to_rest();
                    sim.advance_ms(10);
                }
            };
            asked
                .declare_entity_on_wire(
                    "demo/alive/asked",
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            for_ms(1_000);
            let counted = lost(&asked);

            sim.fill_datagrams_of(SESSION_HOST);
            let gets: Vec<_> = (0..ASKED)
                .map(|at| {
                    let heard = get();
                    if at % 5 == 4 {
                        watch();
                    }
                    heard
                })
                .collect();
            for_ms(full_ms);
            assert_eq!(
                (refused.load(Ordering::SeqCst), ended(&gets)),
                (ASKED, 0),
                "CONTROL: {case}"
            );
            sim.drain_datagrams_of(SESSION_HOST);
            for_ms(2_000);
            assert_eq!(ended(&gets), ASKED, "{case}");
            assert_eq!(
                lost(&asked) - counted,
                ASKED as u64,
                "the answers refused and nothing else, {case}"
            );
            SessionDrive::close(&*asks);
            SessionDrive::close(&*asked);
        }
    });
}

/// A datagram the host refuses one member of a group is lost alone: the put is answered dropped,
/// the group's link and the members it lists stand, and the next put is heard. The CONTROL is that
/// each refusal met a datagram. Turned red by a table of refused sends that reads a code it does
/// not name as the socket's end (`LossRows::lost`), whose member leaves its group and lists nobody,
/// by a refused datagram its group does not count lost (`messages_lost_this_life`), or by a put
/// told as sent whose datagram the group's link lost and not for want of room
/// (`GroupTx::dropped_put`).
/// Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "udp-listen"
))]
#[test]
fn a_datagram_the_host_refuses_a_group_is_lost_alone_and_its_members_stand() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{ListenerAsk, PeerLists, SubscriberSink};
    use wz_session_core::sink::SampleRef;

    /// EMSGSIZE, EPERM, EACCES, ENETDOWN, ENETUNREACH, EHOSTUNREACH and ECONNREFUSED, as Linux
    /// numbers them.
    const REFUSALS: [i32; 7] = [90, 1, 13, 100, 101, 113, 111];

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let member = |at, id| open_member_under(&sim, at, id, |_| {}, |_| {});
        let sender = member(SESSION_HOST, 0xa1);
        let hearer = member(super::listen::host(3), 0xb2);
        let _handed = [&sender, &hearer].map(|member| sim.beside(member));
        let listed = || [&sender, &hearer].map(|member| member.group_member_zids().len());
        sim.turns_with_time(10, "the members to list each other", || listed() == [1, 1]);
        let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let into = Arc::clone(&heard);
        hearer
            .declare_entity_on_wire(
                "demo/group/**",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the member declares the subscriber");
        sim.turns_to_rest();
        let put = |payload: &[u8]| {
            sender.publish_on_wire_all(
                "demo/group/x",
                &WireKey::literal(),
                payload,
                &PublishOptions::put().with_locality(Locality::Remote),
            )
        };
        for (told, errno) in REFUSALS.into_iter().enumerate() {
            sim.refuse_next_datagram_of(SESSION_HOST, 0, errno);
            #[cfg(feature = "call-cause")]
            wz_session_core::write_failure::forget();
            assert_eq!(
                put(b"refused"),
                Err(FanoutError::HeldConduit),
                "errno {errno}"
            );
            #[cfg(feature = "call-cause")]
            assert_eq!(
                wz_session_core::write_failure::take(),
                Some(super::listen::refused_by(
                    errno,
                    wz_session_core::link_restriction::LinkSlot::group(0)
                        .filter(|_| cfg!(feature = "link-sets"))
                        .map(wz_session_core::link_restriction::LinkSlot::get)
                )),
                "errno {errno}: told of the group that lost it"
            );
            assert!(
                !sim.owes_a_refusal(SESSION_HOST),
                "CONTROL: the put met the refusal"
            );
            sim.turns_to_rest();
            assert_eq!(listed(), [1, 1], "errno {errno}: the members stand");
            put(b"next").expect("the group's link stands");
            sim.turns_until("the put to be heard", || heard.lock().unwrap().len() > told);
        }
        assert_eq!(
            *heard.lock().unwrap(),
            vec![b"next".to_vec(); REFUSALS.len()]
        );
        #[cfg(feature = "link-facts")]
        assert_eq!(
            wz_capi_port::SessionApi::session_link_counts(&*sender).messages_lost_this_life,
            REFUSALS.len() as u64,
            "each refused put is counted lost, and no other"
        );
    });
}

/// What a group's join lost is in the count since the session opened while the join stands, as its end
/// is read and once the group is joined again, where the new join's own count starts at none. A member
/// that leaves the group moves nothing. Turned red by a join whose end is read with its count let go of
/// (`EngineState::read_group_end`), or by one counted beside the join after it.
#[cfg(all(
    feature = "session-counts",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "udp-listen"
))]
#[test]
fn what_a_group_lost_stays_in_the_count_since_the_open() {
    use wz_capi_port::{PeerLists, SessionApi};

    /// EMSGSIZE, which loses its datagram alone, and EBADF, which ends the socket, as Linux numbers
    /// them.
    const LOSES_ONE: i32 = 90;
    const ENDS: i32 = 9;
    const AGAIN_MS: u64 = 1_000;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let member = |at, id| {
            let rejoins = |config: &mut crate::tests::Stated| {
                config.limits = crate::tests::rejoined_after(AGAIN_MS as usize);
            };
            open_member_under(&sim, at, id, rejoins, |_| {})
        };
        let sender = member(SESSION_HOST, 0xa1);
        let other = member(super::listen::host(3), 0xb2);
        let _handed = [&sender, &other].map(|member| sim.beside(member));
        let listed = || [&sender, &other].map(|member| member.group_member_zids().len());
        sim.turns_with_time(10, "the members to list each other", || listed() == [1, 1]);
        let counts = || {
            let since_open = SessionApi::session_counts(&*sender).expect("the session is open");
            (
                SessionApi::session_link_counts(&*sender).messages_lost_this_life,
                since_open.messages_lost,
            )
        };
        let put = || {
            sender.publish_on_wire_all(
                "demo/group/x",
                &WireKey::literal(),
                b"lost",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
        };
        assert_eq!(counts(), (0, 0), "seed {seed:#x}");
        sim.refuse_next_datagram_of(SESSION_HOST, 0, LOSES_ONE);
        let _ = put();
        assert_eq!(counts(), (1, 1), "the join stands (seed {seed:#x})");
        SessionDrive::close(&*other);
        sim.turns_with_time(10, "the other member to leave", || listed()[0] == 0);
        assert_eq!(counts(), (1, 1), "a member left (seed {seed:#x})");
        let joins = sim.joins_of_group(GROUP_AT);
        sim.refuse_next_datagram_of(SESSION_HOST, 0, ENDS);
        let _ = put();
        let (_, at_its_end) = counts();
        assert!(at_its_end >= 1, "seed {seed:#x}");
        sim.turns_with_time(10, "the group to be joined again", || {
            assert_eq!(counts().1, at_its_end, "seed {seed:#x}");
            sim.joins_of_group(GROUP_AT) > joins && sender.has_transport()
        });
        assert_eq!(counts(), (0, at_its_end), "joined again (seed {seed:#x})");
        SessionDrive::close(&*sender);
    });
}

/// A group whose socket ends under a session that stands says in one line what its open window held,
/// answered as sent, and the close after it says nothing more. The CONTROL is that nothing is said while
/// the window holds it. Turned red by a join let go of with what it held said nowhere
/// (`Ending::end_join`), or said once more by the close.
#[cfg(all(
    feature = "link-facts",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "udp-listen"
))]
#[test]
fn a_groups_end_says_what_its_window_held() {
    use wz_capi_port::BatchStep;

    use crate::tests::warnings;

    /// EBADF, which ends the socket, as Linux numbers it.
    const ENDS: i32 = 9;
    const PUTS: usize = 3;
    each_seed(|seed| {
        warnings::keep();
        let sim = Sim::new(seed);
        let member = open_member_under(&sim, SESSION_HOST, 0xa1, |_| {}, |_| {});
        for _ in 0..8 {
            let _ = SessionDrive::step_once(&*member, 0);
        }
        assert_eq!(member.batch_all(BatchStep::Start), 1, "CONTROL: the window");
        for _ in 0..PUTS {
            let took = member.publish_on_wire_all(
                "demo/group/x",
                &WireKey::literal(),
                b"held",
                &PublishOptions::put().with_locality(Locality::Remote),
            );
            assert!(took.is_ok(), "CONTROL: seed {seed:#x}: {took:?}");
        }
        let said = || {
            let mut said = warnings::take_of_links();
            said.retain(|line| line.contains("never left"));
            said
        };
        assert_eq!(said(), Vec::<String>::new(), "CONTROL: it holds them");
        sim.refuse_next_datagram_of(SESSION_HOST, 0, ENDS);
        let _ = member.batch_all(BatchStep::Flush);
        for _ in 0..8 {
            let _ = SessionDrive::step_once(&*member, 0);
        }
        let told = said();
        let line = format!("{PUTS} messages of ");
        assert!(
            told.len() == 1 && told[0].contains(&line),
            "seed {seed:#x}: {told:?}"
        );
        SessionDrive::close(&*member);
        assert_eq!(said(), Vec::<String>::new(), "said once: seed {seed:#x}");
    });
}

/// A flush and a stop of a group's window whose datagram the host refuses answer as the put in it alone
/// does: written where the host had no room for one send, and not written where it lost the datagram,
/// what the window held being counted lost once and told by that answer alone. The CONTROLs are the put
/// alone, and that each refusal met a datagram. Turned red by a group whose window answers nothing of
/// what its link lost (`GroupTx::batch`).
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "session-counts",
    feature = "udp-listen",
    any(feature = "threads", feature = "link-facts")
))]
#[test]
fn a_groups_window_the_host_refuses_answers_as_the_put_in_it() {
    use wz_capi_port::{BatchStep, SessionApi};
    use CongestionControl::{Block, Drop};

    /// ENETUNREACH, EPERM and EMSGSIZE, as Linux numbers them, which lose the datagram, and EAGAIN and
    /// ENOBUFS, which say the socket has no room now.
    const REFUSALS: [(i32, bool); 5] = [
        (101, false),
        (1, false),
        (90, false),
        (11, true),
        (105, true),
    ];

    each_seed(|seed| {
        let (sim, member) = open_filling(seed, |_| {});
        for _ in 0..8 {
            let _ = SessionDrive::step_once(&*member, 0);
        }
        let lost = || SessionApi::session_counts(&*member).map_or(0, |counts| counts.messages_lost);
        let refused = |errno| sim.refuse_next_datagram_of(SESSION_HOST, 0, errno);
        for (errno, left) in REFUSALS {
            for congestion in [Drop, Block] {
                for step in [BatchStep::Flush, BatchStep::Stop] {
                    let case = format!("errno {errno}, {congestion:?}, {step:?}, seed {seed:#x}");
                    refused(errno);
                    let (alone, _) = answer_with(&sim, &member, congestion);
                    assert_eq!(alone.is_ok(), left, "CONTROL: {alone:?}, {case}");
                    assert_eq!(member.batch_all(BatchStep::Start), 1, "CONTROL: {case}");
                    let put = answer_with(&sim, &member, congestion);
                    assert_eq!(put, (Ok(0), 0), "CONTROL: the window holds it, {case}");
                    let before = lost();
                    refused(errno);
                    assert_eq!(member.batch_step(step).written, left, "{case}");
                    assert!(!sim.owes_a_refusal(SESSION_HOST), "CONTROL: {case}");
                    assert_eq!(lost() - before, u64::from(!left), "{case}");
                    let stopped = member.batch_step(BatchStep::Stop);
                    assert!(stopped.written, "told once, {case}");
                    let (next, _) = answer_with(&sim, &member, congestion);
                    assert_eq!(next, Ok(0), "told once, {case}");
                    assert_eq!(lost() - before, u64::from(!left), "{case}");
                }
            }
        }
        SessionDrive::close(&*member);
    });
}

/// A member whose puts the host refuses one after another, for longer than its lease and each well
/// inside it, stays in its group: its KeepAlives go on beside them, as nothing of a refused put reaches
/// the line, and the first put the host takes is heard. However it paces its keep-alives. The CONTROLs
/// are that each put met its refusal and was told so, and that the members knew each other before. Turned
/// red by a frame its link did not take that counts as the line speaking (`TransportTx::told`,
/// `TxRoute::emit`).
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "udp-listen",
    any(feature = "threads", feature = "link-facts")
))]
#[test]
fn a_member_whose_puts_the_host_refuses_keeps_its_place_in_the_group() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{ListenerAsk, PeerLists, SubscriberSink};
    use wz_session_core::policy::KeepAlivePace;
    use wz_session_core::sink::SampleRef;

    const KEY: &str = "demo/group/full";
    const LEASE_MS: u64 = 1_000;
    const APART_MS: u64 = LEASE_MS / 5;
    /// EPERM, as Linux numbers it: a filter of the host's, which takes the next datagram or not.
    const FILTERED: i32 = 1;
    #[cfg(feature = "keep-alive-after-send")]
    const PACES: &[KeepAlivePace] = &[KeepAlivePace::Tick, KeepAlivePace::AfterLastSend];
    #[cfg(not(feature = "keep-alive-after-send"))]
    const PACES: &[KeepAlivePace] = &[KeepAlivePace::Tick];
    each_seed(|seed| {
        for &pace in PACES {
            let case = format!("{pace:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let member = filling_member_of(
                &sim,
                |config| config.groups[0].profile.lease_ms = LEASE_MS,
                |policy| {
                    policy
                        .select_keep_alive_pace(pace)
                        .expect("a build carrying the pace admits it");
                },
            );
            let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
            let other = open_member_under(&sim, at, 0xb2, |_| {}, |_| {});
            let turned = [&other, &member].map(|session| sim.beside(session));
            let heard: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().push(sample.payload.to_vec());
            });
            other
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("the subscriber is declared");
            let listed = || [&other, &member].map(|member| member.group_member_zids().len());
            let pass = |ms: u64| {
                for _ in 0..ms / 10 {
                    sim.advance_ms(10);
                    sim.turns_to_rest();
                }
            };
            sim.turns_with_time(10, "the members to list each other", || listed() == [1, 1]);
            // Past the JOINs a session says again soon after it begins.
            pass(3 * LEASE_MS);
            assert_eq!(listed(), [1, 1], "CONTROL: {case}");
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop);
            let put = |value: &[u8]| {
                member.publish_on_wire_all(KEY, &WireKey::literal(), value, &options)
            };
            for nth in 0..3 * LEASE_MS / APART_MS {
                sim.refuse_next_datagram_of(SESSION_HOST, 0, FILTERED);
                assert!(put(b"refused").is_err(), "CONTROL: put {nth}, {case}");
                assert!(!sim.owes_a_refusal(SESSION_HOST), "CONTROL: {nth}, {case}");
                pass(APART_MS);
                assert_eq!(listed(), [1, 1], "after put {nth}, {case}");
            }
            assert_eq!(put(b"taken"), Ok(0), "{case}");
            sim.turns_to_rest();
            assert_eq!(*heard.lock().unwrap(), [b"taken".to_vec()], "{case}");
            drop(turned);
            SessionDrive::close(&*other);
            SessionDrive::close(&*member);
        }
    });
}

/// A member whose program steps its session no more and sends its KeepAlives itself stays in its group for
/// as long, as its members hear them. The CONTROL is the same member sending none, which the other lets go
/// of at its lease. Turned red by a program's KeepAlive that reaches the session's links alone
/// (`Session::send_keep_alive`).
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "udp-listen",
    any(feature = "threads", feature = "link-facts")
))]
#[test]
fn a_member_its_program_alone_keeps_alive_stays_in_its_group() {
    use wz_capi_port::PeerLists;

    const LEASE_MS: u64 = 1_000;
    each_seed(|seed| {
        for keeps in [true, false] {
            let sim = Sim::new(seed);
            let lease = |config: &mut crate::tests::Stated| {
                config.groups[0].profile.lease_ms = LEASE_MS;
            };
            let member = filling_member_of(&sim, lease, |_| {});
            let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
            let other = open_member_under(&sim, at, 0xb2, |_| {}, |_| {});
            let turned = sim.beside(&other);
            let stepped = sim.beside(&member);
            let knows = |member: &MemberEngine| member.group_member_zids().len() == 1;
            sim.turns_with_time(10, "the members to list each other", || {
                knows(&other) && knows(&member)
            });
            drop(stepped);
            for _ in 0..3 * LEASE_MS / 100 {
                if keeps {
                    assert_eq!(SessionDrive::send_keep_alive(&*member), Ok(()));
                }
                sim.advance_ms(100);
                sim.turns_to_rest();
            }
            assert_eq!(knows(&other), keeps, "it sends its own: {keeps}");
            drop(turned);
            SessionDrive::close(&*other);
            SessionDrive::close(&*member);
        }
    });
}

/// The end of a group's window speaks for every put the window took: where the socket has room again
/// within a blocking put's wait they leave in one datagram and the end is written, and where it has none
/// the end is not written once that wait is over, each of them counted lost once. The CONTROLs are that
/// each put was answered as sent at once, and that the group goes on after. Turned red by a put that
/// leaves its wait with the link that lent its frame (`SessionLinkActions::send_message`): the hand-over
/// of the batch then waits as long ahead of the wait its flush makes.
#[cfg(all(feature = "push", feature = "session-counts"))]
#[test]
fn a_groups_window_of_blocking_puts_leaves_whole_or_is_told_lost() {
    use wz_capi_port::{BatchStep, SessionApi};
    const PUTS: u64 = 6;
    let blocking = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block);
    each_seed(|seed| {
        for (full_us, waits_us, left) in [
            (FULL_FOR, FULL_FOR, true),
            (2 * CLOSE_WAIT, CLOSE_WAIT, false),
        ] {
            for step in [BatchStep::Flush, BatchStep::Stop] {
                let case = format!("full for {full_us} us, {step:?}, seed {seed:#x}");
                let (sim, member) = open_filling(seed, |_| {});
                for _ in 0..8 {
                    let _ = SessionDrive::step_once(&*member, 0);
                }
                let put = || {
                    let key = WireKey::literal();
                    member.publish_on_wire_all("demo/group/full", &key, b"held", &blocking)
                };
                let lost = || {
                    SessionApi::session_counts(&*member).map_or(0, |counts| counts.messages_lost)
                };
                assert_eq!(member.batch_all(BatchStep::Start), 1, "CONTROL: {case}");
                let (before, sent) = (lost(), sim.sent_to_group(GROUP_AT));
                let clock = sim.clock();
                let started = clock.now_us();
                sim.fill_group_for(GROUP_AT, full_us);
                for _ in 0..PUTS {
                    assert_eq!(put(), Ok(0), "CONTROL: the window holds it, {case}");
                }
                assert_eq!(clock.now_us(), started, "CONTROL: {case}");

                let written = member.batch_door(step);
                let took_us = clock.now_us() - started;
                assert_eq!(written, Ok(left), "after {took_us} us, {case}");
                assert!(
                    (waits_us..waits_us + LOOKS).contains(&took_us),
                    "{took_us} us, {case}"
                );
                let went = sim.sent_to_group(GROUP_AT) - sent;
                assert_eq!(went, usize::from(left), "{case}");
                assert_eq!(lost() - before, if left { 0 } else { PUTS }, "{case}");

                sim.drain_group(GROUP_AT);
                assert!(
                    member.batch_step(BatchStep::Stop).written,
                    "told once, {case}"
                );
                assert_eq!(put(), Ok(0), "CONTROL: {case}");
                assert_eq!(lost() - before, if left { 0 } else { PUTS }, "{case}");
                SessionDrive::close(&*member);
            }
        }
    });
}

/// A window of a group whose socket is full waits as a link's does: a put that may be dropped is
/// dropped alone behind the batch of one that may not, and the stop waits until the socket has room, and
/// every put answered as sent leaves. Turned red by a group's batch given up at its socket's first
/// refusal, or by a message whose wait is shorter than those it holds were promised.
#[cfg(feature = "push")]
#[test]
fn a_groups_window_waits_for_the_room_of_what_it_holds() {
    use wz_capi_port::BatchStep;
    const PUTS: usize = 4;
    each_seed(|seed| {
        let (sim, member) = open_filling(seed, |_| {});
        for _ in 0..8 {
            let _ = SessionDrive::step_once(&*member, 0);
        }
        assert_eq!(member.batch_all(BatchStep::Start), 1, "CONTROL: the window");
        let before = member.group_congestion_drops();
        sim.fill_group_for(GROUP_AT, FULL_FOR);
        assert_eq!(
            answer_with(&sim, &member, CongestionControl::Block),
            (Ok(0), 0),
            "CONTROL: the window holds it, seed {seed:#x}"
        );
        let answers: Vec<_> = (0..PUTS)
            .map(|_| answer_with(&sim, &member, CongestionControl::Drop))
            .collect();
        let refused = answers.iter().filter(|(told, _)| told.is_err()).count();
        assert!(refused > 0, "CONTROL: {answers:?}, seed {seed:#x}");
        for (told, took_us) in &answers {
            assert!(
                *told == Ok(0) || *told == Err(FanoutError::HeldConduit),
                "{answers:?}, seed {seed:#x}"
            );
            assert!(*took_us < DROP_WAIT + LOOKS, "{answers:?}, seed {seed:#x}");
        }
        let drops = member.group_congestion_drops();
        assert_eq!(
            drops,
            before.map(|before| before + refused),
            "only the puts refused, {answers:?}, seed {seed:#x}"
        );
        let stepped = member.batch_step(BatchStep::Stop);
        assert_eq!(stepped.took, 1, "the group's window, seed {seed:#x}");
        assert_eq!(member.group_congestion_drops(), drops, "seed {seed:#x}");
        SessionDrive::close(&*member);
    });
}

/// [`open_filling`] under the policy on, whose group holds what its full socket refuses.
#[cfg(feature = "multicast-send-hold")]
fn open_holding(seed: u64) -> (Sim, EngineHold<MemberEngine>) {
    let sim = Sim::new(seed);
    let member = hold_member_of(&sim);
    (sim, member)
}

/// The member [`open_holding`] opens, of the world `sim`.
#[cfg(feature = "multicast-send-hold")]
fn hold_member_of(sim: &Sim) -> EngineHold<MemberEngine> {
    filling_member_of(
        sim,
        |_| {},
        |policy| {
            policy
                .select_multicast_send_hold(MulticastSendHold::On)
                .expect("a build carrying multicast-send-hold admits it on");
        },
    )
}

/// Put [`PAYLOAD`] on the group with `congestion`, which its socket or the driver takes, and how
/// long the put took on the world's clock, in microseconds.
fn put_with(sim: &Sim, engine: &MemberEngine, congestion: CongestionControl) -> u64 {
    let (sent, took) = answer_with(sim, engine, congestion);
    assert_eq!(sent, Ok(0), "a put the group took is answered as sent");
    took
}

/// [`put_with`] of a put its full group drops, told its caller as pico's queue tells a drop: a
/// droppable one as a congestion drop, a blocking one as its wait spent, the group open.
#[cfg(feature = "multicast-send-hold")]
fn dropped_with(sim: &Sim, engine: &MemberEngine, congestion: CongestionControl) -> u64 {
    let (sent, took) = answer_with(sim, engine, congestion);
    let told = if matches!(congestion, CongestionControl::Drop) {
        FanoutError::HeldConduit
    } else {
        FanoutError::Expired
    };
    assert_eq!(sent, Err(told), "a put the group dropped is told");
    took
}

/// What a put of [`PAYLOAD`] with `congestion` answers, and how long it took on the world's clock,
/// in microseconds.
fn answer_with(
    sim: &Sim,
    engine: &MemberEngine,
    congestion: CongestionControl,
) -> (Result<usize, FanoutError>, u64) {
    answer_on(&sim.clock(), engine, congestion)
}

/// [`answer_with`] on the clock `clock` alone, as a callback holds it.
fn answer_on(
    clock: &SetClock,
    engine: &MemberEngine,
    congestion: CongestionControl,
) -> (Result<usize, FanoutError>, u64) {
    let started = clock.now_us();
    let sent = engine.publish_on_wire_all(
        "demo/group/full",
        &WireKey::literal(),
        &PAYLOAD,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    );
    (sent, clock.now_us() - started)
}

/// A socket of a host of its own that receives what is sent to the group from here on.
fn group_reader() -> SimUdpSocket {
    let host = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 200));
    let reader =
        SimUdpSocket::bind(SocketAddr::new(host, GROUP_AT.port())).expect("a host of its own");
    reader.receive_group(GROUP_AT);
    reader
}

/// Every datagram `reader` holds, in the order the group's sockets sent them.
fn read_all(reader: &mut SimUdpSocket) -> Vec<Vec<u8>> {
    let mut buf = vec![0; usize::from(u16::MAX)];
    let mut read = Vec::new();
    while let Ok(Some(got)) = reader.try_recv(&mut buf) {
        read.push(buf[..got.len].to_vec());
    }
    read
}

/// Read `member` until `done`, the clock moved 5 ms between two reads, for at most a second of it.
#[cfg(feature = "multicast-send-hold")]
fn read_until(sim: &Sim, member: &MemberEngine, what: &str, done: impl Fn() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        SessionDrive::read(member, false).expect("the session reads");
        sim.advance_ms(5);
    }
    assert!(done(), "{what} did not come within a second");
}

/// The report of a put a full group drops names the group as one that dropped it, whether the put may
/// be dropped or not and whether or not the session's queue tells its caller; the put before it, whose
/// frame the driver holds, is named as taken. The CONTROL is the answer beside the report. Turned red by
/// a drop its caller is not told of noted as taken (`GroupsSent::dropped_where`).
#[cfg(all(feature = "multicast-send-hold", wz_write_reports))]
#[test]
fn a_put_a_full_group_drops_is_named_dropped_in_its_report() {
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::session_init_params::HeldDrop;
    for held_drop in [HeldDrop::DropAtOnce, HeldDrop::WaitForRoom] {
        for (congestion, told) in [
            (CongestionControl::Drop, FanoutError::HeldConduit),
            (CongestionControl::Block, FanoutError::Expired),
        ] {
            each_seed(|seed| {
                let case = format!("{held_drop:?}, {congestion:?}, seed {seed:#x}");
                let (sim, member) = open_filling_with(
                    seed,
                    |config| config.tx_queue.held_drop = held_drop,
                    |policy| {
                        policy
                            .select_multicast_send_hold(MulticastSendHold::On)
                            .expect("a build carrying multicast-send-hold admits it on");
                    },
                );
                // Each look of a wait takes its time of the clock, as a host's does.
                sim.spend_idle_waits();
                sim.fill_group(GROUP_AT);
                let put = || {
                    let report = crate::tests::Reported::with_room(2);
                    let sent = member.publish_on_wire_all(
                        "demo/group/full",
                        &WireKey::literal(),
                        &PAYLOAD,
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(congestion)
                            .with_link_report(&report),
                    );
                    let noted: Vec<_> = report.entries().iter().map(|entry| entry.2).collect();
                    (sent, noted)
                };
                assert_eq!(put(), (Ok(0), vec![LinkOutcome::Sent]), "{case}");
                let answer = if held_drop.tells() { Err(told) } else { Ok(0) };
                assert_eq!(put(), (answer, vec![LinkOutcome::Dropped]), "{case}");
                sim.drain_group(GROUP_AT);
                SessionDrive::close(&*member);
            });
        }
    }
}

/// On a full socket the first put's frame is held in the driver's slot and the put returns, no
/// drop and no wait; the droppable put after it offers the held frame first, waits its
/// `wait_before_drop` for the socket, all of it and no more, and is dropped, told and counted. So is
/// the one behind it, which waits as long only where nothing marks a link that was waited for in vain
/// (`Session::is_behind`). Once the socket takes datagrams again, the group's step, moved by the session's read, offers the held
/// frame and it leaves. Turned red, in either form, by a held frame counted as a drop, a droppable
/// put dropped uncounted or before its wait, or a held frame the group's step never offers again,
/// and by a session that holds nothing under the policy on.
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_droppable_put_behind_a_held_frame_is_dropped_within_its_wait_and_counted() {
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        // Each look of a wait takes its time of the clock, as a host's does.
        sim.spend_idle_waits();
        sim.fill_group(GROUP_AT);

        let took = put_with(&sim, &member, CongestionControl::Drop);
        assert_eq!(took, 0, "the put whose frame is held waits for nothing");
        assert_eq!(
            member.group_congestion_drops(),
            counted(0),
            "a frame the driver holds is no drop"
        );

        for dropped in 1..=2 {
            let took = dropped_with(&sim, &member, CongestionControl::Drop);
            assert_eq!(
                member.group_congestion_drops(),
                counted(dropped),
                "a droppable put behind the held frame is dropped and counted"
            );
            let marked = cfg!(all(wz_drop_marks, wz_face_places)) && dropped > 1;
            assert_eq!(
                took,
                if marked { 0 } else { DROP_WAIT },
                "{dropped}: a socket that rests is waited for once"
            );
        }
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            member.transport_stats().tx.n_dropped,
            2,
            "the group's drops are the transport's, as the tokio group counts them"
        );

        let before = sim.sent_to_group(GROUP_AT);
        sim.drain_group(GROUP_AT);
        read_until(&sim, &member, "the held frame", || {
            sim.sent_to_group(GROUP_AT) > before
        });
        assert_eq!(
            sim.sent_to_group(GROUP_AT),
            before + 1,
            "the held frame alone"
        );
        assert_eq!(
            member.group_congestion_drops(),
            counted(2),
            "the held frame leaves as it was sent, not as a drop"
        );
        SessionDrive::close(&*member);
    });
}

/// A frame a full group's link holds is offered again as the socket has room: the session's reads ask
/// for no more waits meanwhile however long it is full, and the frame leaves once, as the room comes.
/// The CONTROL is the put, held and not sent. Turned red by a held frame whose read looks at the
/// socket again each millisecond (`StreamFlow::paced_due_us`, `GroupPump::due_us`).
#[cfg(all(feature = "multicast-send-hold", wz_rooms_named))]
#[test]
fn a_held_frame_waits_for_the_groups_room_and_not_for_the_clock() {
    /// The waits of the room that came, and one in each bound of a read's wait of the time it is full.
    const MOST_WAITS: usize = 10;
    each_seed(|seed| {
        for full_us in [FULL_FOR, 2 * FULL_FOR] {
            let case = format!("seed {seed:#x}, full for {full_us} us");
            let (sim, member) = open_holding(seed);
            sim.spend_idle_waits();
            let before = sim.sent_to_group(GROUP_AT);
            let from_us = sim.clock().now_us();
            sim.fill_group_for(GROUP_AT, full_us);
            put_with(&sim, &member, CongestionControl::Block);
            assert_eq!(sim.sent_to_group(GROUP_AT), before, "CONTROL {case}: held");
            let _ = sim.take_waits();
            // The time passes in the reads' own waits alone.
            while sim.sent_to_group(GROUP_AT) == before
                && sim.clock().now_us() < from_us + 2 * full_us
            {
                SessionDrive::read(&*member, false).expect("the session reads");
            }
            let asked = sim.take_waits();
            let took_us = sim.clock().now_us() - from_us;
            assert!(
                (full_us..full_us + DROP_WAIT).contains(&took_us),
                "{case}: sent after {took_us} us"
            );
            assert!(
                asked.len() <= MOST_WAITS,
                "{case}: waits asked for {asked:?} us"
            );
            SessionDrive::close(&*member);
        }
    });
}

/// A put that waits behind the frame a full group's link holds wakes as the socket has room, offers the
/// held frame first and leaves behind it: it asks for no more waits however long the socket is full.
/// The CONTROLs are the first put, held and not sent, and both on the group after. Turned red by a put
/// whose wait names no room of a group that holds (`Session::names_group`).
#[cfg(all(feature = "multicast-send-hold", wz_rooms_named))]
#[test]
fn a_put_behind_a_held_frame_waits_for_the_groups_room_and_not_for_the_clock() {
    /// A few for the room that came and for the turn of the put.
    const MOST_WAITS: usize = 10;
    each_seed(|seed| {
        for full_us in [FULL_FOR, 2 * FULL_FOR] {
            let case = format!("seed {seed:#x}, full for {full_us} us");
            let (sim, member) = open_holding(seed);
            sim.spend_idle_waits();
            let before = sim.sent_to_group(GROUP_AT);
            sim.fill_group_for(GROUP_AT, full_us);
            put_with(&sim, &member, CongestionControl::Block);
            assert_eq!(sim.sent_to_group(GROUP_AT), before, "CONTROL {case}: held");
            let _ = sim.take_waits();
            let took_us = put_with(&sim, &member, CongestionControl::Block);
            let asked = sim.take_waits();
            assert!(
                (full_us..full_us + DROP_WAIT).contains(&took_us),
                "{case}: taken after {took_us} us"
            );
            assert_eq!(
                sim.sent_to_group(GROUP_AT),
                before + 2,
                "CONTROL {case}: both"
            );
            assert!(
                asked.len() <= MOST_WAITS,
                "{case}: waits asked for {asked:?} us"
            );
            SessionDrive::close(&*member);
        }
    });
}

/// Droppable gets that each leave by their own deadline spend one wait for the room of a full group
/// between them: each waits what the one before it left of it, and once it is over the next get and the
/// next droppable put are dropped at once. Turned red by a group's wait each get counts from its own
/// begin (`Session::ask_left_us`).
#[cfg(all(
    feature = "multicast-send-hold",
    feature = "query",
    wz_drop_marks,
    wz_face_places,
    wz_request_waits
))]
#[test]
fn droppable_gets_that_leave_by_their_deadlines_wait_for_a_full_group_once() {
    use wz_capi_port::{GetOf, GetOrder, Refusal, ReplyCallback};
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    /// Within one wait, and longer than half of it.
    const SHORT_MS: u32 = 15;
    let short_us = u64::from(SHORT_MS) * 1_000;
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        // Each look of a wait takes its time of the clock, as a host's does.
        sim.spend_idle_waits();
        // One that hears the gets: a group that holds no member is asked nothing.
        let host = std::net::IpAddr::from([10, 0, 0, 9]);
        let hearer = open_member_under(
            &sim,
            host,
            0xb2,
            |_| {},
            |policy| {
                policy
                    .select_multicast_send_hold(MulticastSendHold::On)
                    .expect("a build carrying multicast-send-hold admits it on");
            },
        );
        let _handed = [&member, &hearer].map(|member| sim.beside(member));
        sim.turns_to_rest();
        sim.fill_group(GROUP_AT);
        let took = put_with(&sim, &member, CongestionControl::Drop);
        assert_eq!(took, 0, "CONTROL: the group's link holds the put's frame");
        for (get, due_us) in [short_us, DROP_WAIT - short_us, 0].into_iter().enumerate() {
            let mut opts = QueryOptions::get().with_congestion_control(CongestionControl::Drop);
            opts.timeout_ms = SHORT_MS;
            opts.allowed_destination = Locality::Remote;
            let from_us = sim.clock().now_us();
            let issued = member.issue_get(
                &GetOrder::plain(
                    "demo/group/asked",
                    &WireKey::literal(),
                    GetOf::Query(opts.ask()),
                ),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            assert_eq!(
                issued,
                Err(Refusal::Unavailable),
                "seed {seed:#x}: get {get}"
            );
            let took_us = sim.clock().now_us() - from_us;
            // The rest is counted in whole milliseconds, and looked at once in one.
            assert!(
                took_us.abs_diff(due_us) <= 1_000 && (due_us != 0 || took_us == 0),
                "seed {seed:#x}: get {get} held for {took_us} us of {due_us}"
            );
        }
        let took = dropped_with(&sim, &member, CongestionControl::Drop);
        assert_eq!(took, 0, "seed {seed:#x}: a put at once too");
        SessionDrive::close(&*member);
    });
}

/// A long get that ends by its own deadline while its group's socket has no room leaves nothing on the
/// group's link, whether the socket took none of the request or its first fragments: once it has room
/// the next get is written at once. The CONTROLs are that the get waited to its deadline and what the
/// socket took of it. Turned red by a chain the group's link keeps for a get that comes back no more
/// (`GroupTx::asks_no_more` in `Session::issue_order`).
#[cfg(all(feature = "query", wz_request_waits))]
#[test]
fn a_long_get_that_ends_on_a_full_group_holds_no_message_after_it() {
    use wz_capi_port::{GetOf, GetOrder, Refusal, ReplyCallback};
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    /// Within a blocking message's wait for room.
    const SHORT_MS: u32 = 15;
    for fits in [0, 2] {
        each_seed(|seed| {
            let case = format!("seed {seed:#x}, room for {fits}");
            let (sim, member) = open_filling(seed, |_| {});
            // One that hears the gets: a group that holds no member is asked nothing.
            let host = IpAddr::from([10, 0, 0, 9]);
            let hearer = open_member_under(&sim, host, 0xb2, |_| {}, |_| {});
            let _handed = [&member, &hearer].map(|member| sim.beside(member));
            sim.turns_to_rest();
            sim.spend_idle_waits();
            let get = |bytes: usize, timeout_ms: u32| -> Result<usize, Refusal> {
                let mut opts = QueryOptions::get()
                    .with_payload(vec![b'l'; bytes])
                    .with_congestion_control(CongestionControl::Block);
                opts.timeout_ms = timeout_ms;
                opts.allowed_destination = Locality::Remote;
                member.issue_get(
                    &GetOrder::plain(
                        "demo/group/asked",
                        &WireKey::literal(),
                        GetOf::Query(opts.ask()),
                    ),
                    None,
                    ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                )
            };
            sim.fill_group_behind(GROUP_AT, fits, u64::MAX);
            let before = sim.sent_to_group(GROUP_AT);
            let from_us = sim.clock().now_us();
            let _ = get(12_000, SHORT_MS);
            let took_us = sim.clock().now_us() - from_us;
            assert!(
                (u64::from(SHORT_MS) * 1_000..CLOSE_WAIT).contains(&took_us),
                "CONTROL: {case}: it waited to its deadline, {took_us} us"
            );
            let took = sim.sent_to_group(GROUP_AT);
            assert_eq!(took, before + fits, "CONTROL: {case}");
            assert!(
                !member.keeps_chain_of(&|sender| sender != 0),
                "{case}: the group's link keeps the request's chain for the get that ended"
            );
            sim.drain_group(GROUP_AT);
            let from_us = sim.clock().now_us();
            assert_eq!(get(64, 60_000), Ok(1), "{case}: the next get");
            assert_eq!(sim.clock().now_us(), from_us, "{case}: at once");
            assert_eq!(sim.sent_to_group(GROUP_AT), took + 1, "{case}: whole");
            SessionDrive::close(&*member);
        });
    }
}

/// A put dropped behind a held frame spends no sequence number, so a member reads no gap where it
/// was dropped: the held frame and the put after two dropped ones leave numbered one after the
/// other. The CONTROL is the two drops, each told its caller. Turned red by a place that numbers a
/// message before the held frame left it room (`SendPlace::push_riding`).
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_put_dropped_behind_a_held_frame_spends_no_sequence_number() {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};

    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        // Each look of a wait takes its time of the clock, as a host's does.
        sim.spend_idle_waits();
        let mut reader = group_reader();
        sim.fill_group(GROUP_AT);
        put_with(&sim, &member, CongestionControl::Drop);
        for _ in 0..2 {
            dropped_with(&sim, &member, CongestionControl::Drop);
        }

        let before = sim.sent_to_group(GROUP_AT);
        sim.drain_group(GROUP_AT);
        read_until(&sim, &member, "the held frame", || {
            sim.sent_to_group(GROUP_AT) > before
        });
        put_with(&sim, &member, CongestionControl::Drop);

        let numbers: Vec<_> = read_all(&mut reader)
            .iter()
            .filter_map(|datagram| match parse_inbound(datagram) {
                Ok(InboundFrame::Frame { sn, .. }) => Some(sn),
                _ => None,
            })
            .collect();
        assert_eq!(
            numbers.len(),
            2,
            "the held put and the one after the drops: {numbers:?}"
        );
        assert_eq!(
            numbers[1],
            numbers[0] + 1,
            "no number was spent on the two dropped between them"
        );
        SessionDrive::close(&*member);
    });
}

/// Under the policy off, in every build, a put on a full socket waits until the socket takes its
/// frame, droppable or not, where that comes within its class's wait: nothing is held and nothing
/// is dropped. The socket has room again at half that wait. Turned red by a send that returns
/// before the socket took the frame, or one that drops it.
#[test]
fn without_the_hold_a_put_on_a_full_socket_waits_until_the_socket_takes_it() {
    for (congestion, full_us) in [
        (CongestionControl::Drop, DROP_WAIT / 2),
        (CongestionControl::Block, CLOSE_WAIT / 2),
    ] {
        each_seed(|seed| {
            let (sim, member) = open_filling(seed, |_| {});
            // Each look of a wait takes its time of the clock, as a host's does.
            sim.spend_idle_waits();
            sim.fill_group_for(GROUP_AT, full_us);
            let before = sim.sent_to_group(GROUP_AT);

            let took = put_with(&sim, &member, congestion);
            assert!(
                (full_us..full_us + LOOKS).contains(&took),
                "the put returned as the socket had room, in {took} us: {congestion:?}"
            );
            assert_eq!(
                sim.sent_to_group(GROUP_AT),
                before + 1,
                "the frame left once the socket took datagrams"
            );
            assert_eq!(
                member.group_congestion_drops(),
                counted(0),
                "a put that waited for the socket is no drop"
            );
            SessionDrive::close(&*member);
        });
    }
}

/// Under the policy off, a put on a socket that takes nothing for as long as it is asked ends with
/// its class's wait, of one frame or of a chain, told as a drop is and counted one; the group
/// stands and takes the next put once its socket has room. Turned red by a send that waits in its
/// socket, which never returns here, and by one whose wait another than its class's bounds.
#[test]
fn without_the_hold_a_put_on_a_socket_that_takes_nothing_ends_with_its_own_wait() {
    let long = PAYLOAD.repeat(12);
    for (congestion, wait_us, told) in [
        (CongestionControl::Drop, DROP_WAIT, FanoutError::HeldConduit),
        (CongestionControl::Block, CLOSE_WAIT, FanoutError::Expired),
    ] {
        for payload in [&PAYLOAD[..], &long] {
            each_seed(|seed| {
                let (sim, member) = open_filling(seed, |_| {});
                sim.spend_idle_waits();
                sim.fill_group(GROUP_AT);
                let before = sim.sent_to_group(GROUP_AT);
                let clock = sim.clock();
                let began_us = clock.now_us();
                let sent = member.publish_on_wire_all(
                    "demo/group/full",
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(congestion),
                );
                let took_us = clock.now_us() - began_us;
                let of = format!("{congestion:?} of {} bytes", payload.len());
                assert_eq!(sent, Err(told), "{of}");
                assert!(
                    (wait_us..wait_us + LOOKS).contains(&took_us),
                    "{of} waited {took_us} us"
                );
                assert_eq!(sim.sent_to_group(GROUP_AT), before, "CONTROL: {of}");
                assert_eq!(member.group_congestion_drops(), counted(1), "{of}");
                assert!(
                    !SessionDrive::is_closed(&*member),
                    "{of}: the session is open"
                );

                sim.drain_group(GROUP_AT);
                put_with(&sim, &member, CongestionControl::Block);
                assert_eq!(sim.sent_to_group(GROUP_AT), before + 1, "{of}: the next");
                SessionDrive::close(&*member);
            });
        }
    }
}

/// Under the policy off, a blocking put of a chain on a full socket waits for the socket rather than
/// cutting the chain: once it has room, within the put's wait, the whole chain leaves inside the
/// put, one sequence number after another, with no drop marker, and nothing is counted dropped,
/// whether the queue credits a chain its fragments or not. Every fragment is of the reliable
/// channel and fits the group's batch. Turned red by a chain cut where the socket refused its first
/// fragment, or by a fragment cut past the batch.
#[test]
fn without_the_hold_a_chain_on_a_full_socket_waits_for_it_and_leaves_whole() {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};

    /// A payload of several more fragments than one batch of the group.
    const LARGE: [u8; 12_000] = [0x6c; 12_000];

    for credits in [false, true] {
        each_seed(|seed| {
            let (sim, member) = open_filling_with(
                seed,
                |config| config.tx_queue.fragment_credit = credits,
                |_| {},
            );
            let mut reader = group_reader();
            sim.spend_idle_waits();
            sim.fill_group_for(GROUP_AT, FULL_FOR);

            let started = sim.clock().now_us();
            let sent = member.publish_on_wire_all(
                "demo/group/large",
                &WireKey::literal(),
                &LARGE,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            assert_eq!(sent, Ok(0), "the put is taken");
            let took = sim.clock().now_us() - started;
            assert!(
                (FULL_FOR..FULL_FOR + LOOKS).contains(&took),
                "the put returned as the socket had room, in {took} us"
            );
            assert_eq!(
                member.group_congestion_drops(),
                counted(0),
                "a chain that waited for the socket is no drop"
            );

            let mut fragments = Vec::new();
            for datagram in read_all(&mut reader) {
                match parse_inbound(&datagram) {
                    Ok(InboundFrame::Fragment {
                        reliable,
                        sn,
                        more,
                        markers,
                        ..
                    }) => {
                        assert!(reliable, "a put's chain is of the reliable channel");
                        assert!(
                            datagram.len() <= GROUP_BATCH,
                            "a fragment of {} bytes, past the group's batch",
                            datagram.len()
                        );
                        fragments.push((sn, more, markers.dropped));
                    }
                    Ok(InboundFrame::Frame { .. }) => panic!("a chain leaves in no frame"),
                    _ => {}
                }
            }
            let (last, run) = fragments.split_last().expect("the chain was sent");
            assert!(
                !last.1 && !last.2 && run.iter().all(|(_, more, dropped)| *more && !*dropped),
                "the chain ends with its last fragment, and none is the drop marker: {fragments:?}"
            );
            assert!(
                fragments.len() > LARGE.len() / GROUP_BATCH,
                "the chain was sent whole: {fragments:?}"
            );
            assert!(
                fragments.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1),
                "one sequence number after another: {fragments:?}"
            );
            SessionDrive::close(&*member);
        });
    }
}

/// A put that states an admission retry, on a session that holds no link beside its group, is the
/// group's one write, made on the first pass, and pauses for nothing, in every form that keeps the
/// session's links under one send place. CONTROL: a put that states none is sent. Turned red by a
/// retry that offers the put to the links alone, or that sends the group the put again
/// (`Session::retry_on_links`).
#[cfg(all(feature = "admission-retry", feature = "listen"))]
#[test]
fn a_put_that_states_a_retry_is_sent_to_its_group_once_and_pauses_for_nothing() {
    use std::sync::atomic::Ordering;
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::policy::PublisherAdmissionRetry;

    each_seed(|seed| {
        let (sim, member) = open_filling(seed, |policy| {
            policy
                .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                .expect("a build carrying admission-retry admits it on");
        });
        put_with(&sim, &member, CongestionControl::Drop);
        let sent = || sim.sent_to_group(GROUP_AT);
        let pauses = || member.takes.retry_pauses.load(Ordering::Relaxed);
        assert!(sent() > 0, "CONTROL: a put that states no retry is sent");

        let (before, paused) = (sent(), pauses());
        let answer = member.publish_on_wire_all(
            "demo/group/retried",
            &WireKey::literal(),
            b"once",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block)
                .with_admission_retry(AdmissionRetry::new(3, 1_000).expect("a further pass")),
        );
        assert_eq!(answer, Ok(0), "the group took the retried put");
        assert_eq!(sent(), before + 1, "in one datagram");
        assert_eq!(pauses(), paused, "and no pass followed the first");
        SessionDrive::close(&*member);
    });
}

/// The group socket of a program's stack, which takes every datagram until it is full, and then
/// none, answering would-block.
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
#[derive(Default)]
struct ProgramSocket {
    full: std::sync::atomic::AtomicBool,
    /// What the program calls once, from inside the next send it is asked.
    inside: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The group's link, once it was joined.
    #[cfg(feature = "liveliness")]
    link: std::sync::Mutex<Option<wz_session_core::app_link_table::LinkHandle>>,
    /// What it took, in order.
    #[cfg(feature = "liveliness")]
    took: std::sync::Mutex<Vec<Vec<u8>>>,
}

/// The links of a session over a program's stack, whose entropy is the world's.
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
type ProgramLinks = crate::tests::AppLinks<super::sim::SeededEntropy>;

/// A member of the world `sim` whose group a program's stack carries, the socket it carries it by
/// and its transport: holding what the full socket refuses where the build has the hold and `holds` turns it on.
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
fn open_on_program_socket(sim: &Sim, holds: bool) -> OnProgramSocket {
    open_on_program_socket_under(sim, holds, |_, _| {})
}

/// A member, the socket its group's stack sends by and that stack's transport.
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
type OnProgramSocket = (
    std::sync::Arc<ProgramSocket>,
    wz_session_core::app_transport::TransportHold,
    EngineHold<crate::Session<ProgramLinks, super::sim::SetClock>>,
);

/// [`open_on_program_socket`], its limits and its policies changed by `select`.
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
fn open_on_program_socket_under(
    sim: &Sim,
    holds: bool,
    select: impl FnOnce(&mut wz_session_core::limits::SessionLimits, &mut SessionPolicy),
) -> OnProgramSocket {
    open_on_program_socket_stating(sim, holds, |_| {}, select)
}

/// [`open_on_program_socket_under`], its config changed by `state` first.
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
fn open_on_program_socket_stating(
    sim: &Sim,
    holds: bool,
    state: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut wz_session_core::limits::SessionLimits, &mut SessionPolicy),
) -> OnProgramSocket {
    let config = super::group_stack::member_config(1, super::group_stack::GROUP);
    open_on_program_socket_from(sim, holds, config, state, select)
}

/// [`open_on_program_socket_under`], of a member of `config`, changed by `state` first.
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
fn open_on_program_socket_from(
    sim: &Sim,
    holds: bool,
    mut config: crate::tests::Stated,
    state: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut wz_session_core::limits::SessionLimits, &mut SessionPolicy),
) -> OnProgramSocket {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use super::group_stack::GROUP;
    use crate::tests::app_links;
    use wz_session_core::app_link_table::{
        AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
    };
    use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport};

    struct Filling(Arc<ProgramSocket>);

    impl AppPort for Filling {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            if kind == AppLinkKind::Group && locator == GROUP {
                #[cfg(feature = "liveliness")]
                {
                    *self.0.link.lock().unwrap() = Some(link);
                }
                #[cfg(not(feature = "liveliness"))]
                let _ = link;
                ProgramOpen::Up
            } else {
                ProgramOpen::Refused
            }
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            // Taken before it is made: a send made inside the call finds nothing to call.
            let inside = self.0.inside.lock().unwrap().take();
            if let Some(call) = inside {
                call();
            }
            if self.0.full.load(Ordering::SeqCst) {
                return ProgramSend::WouldBlock;
            }
            #[cfg(feature = "liveliness")]
            self.0.took.lock().unwrap().push(bytes.to_vec());
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, _link: LinkHandle) {}
    }

    let socket = Arc::<ProgramSocket>::default();
    let transport =
        AppTransport::over_port(AppLinkTable::new(), Filling(Arc::clone(&socket)), None);
    config.groups[0].profile.join_interval_ms = 60_000;
    state(&mut config);
    let mut policy = crate::engine::resolve_policy(&config);
    #[cfg(feature = "multicast-send-hold")]
    policy
        .select_multicast_send_hold(MulticastSendHold::from(holds))
        .expect("a build carrying multicast-send-hold admits it on");
    #[cfg(not(feature = "multicast-send-hold"))]
    assert!(!holds, "a build with no hold holds nothing");
    select(&mut config.limits, &mut policy);
    let links: ProgramLinks = app_links(SessionTransport::new(transport.clone(), &config.limits));
    let member = crate::Session::<_, super::sim::SetClock>::open_stated_under(
        links,
        sim.clock(),
        sim.entropy(),
        config,
        policy,
    )
    .expect("the member joins");
    sim.opening_passes(|| SessionDrive::step_once(&*member, 0).expect("the session steps"));
    (socket, transport, member)
}

/// A put the program makes inside its own stack's send of a datagram of the group is refused at
/// once, whichever its congestion control: the send it is made inside of holds the group's place,
/// so a wait for it would be for the calling thread itself. The put it was made inside of is sent.
/// CONTROL: the same put made once the send returned is sent. Turned red, or hung, by a put that
/// takes the group's place before it asks whether it is made inside a call of the session's into
/// the program (`Session::is_in_program_call`).
#[cfg(all(
    feature = "app-transport",
    any(feature = "transport-stats", feature = "liveliness")
))]
#[test]
fn a_put_made_inside_the_programs_own_send_of_a_group_is_refused_at_once() {
    use std::sync::{Arc, Mutex};

    for congestion in [CongestionControl::Block, CongestionControl::Drop] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (socket, _transport, member) = open_on_program_socket(&sim, false);
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion);
            let put = move |engine: &crate::Session<ProgramLinks, super::sim::SetClock>| {
                engine.publish_on_wire_all(
                    "demo/group/inside",
                    &WireKey::literal(),
                    b"inside",
                    &options,
                )
            };
            let said = Arc::new(Mutex::new(None));
            let into = Arc::clone(&said);
            let session = EngineHold::downgrade(&member);
            let clock = sim.clock();
            let inside = put.clone();
            *socket.inside.lock().unwrap() = Some(Box::new(move || {
                let engine = session.upgrade().expect("the session that sends");
                let from = clock.now_us();
                let sent = inside(&engine);
                *into.lock().unwrap() = Some((sent, clock.now_us() - from));
            }));
            assert_eq!(put(&member), Ok(0), "the put it was made inside of");
            assert_eq!(
                said.lock().unwrap().take(),
                Some((Err(FanoutError::NoRoom), 0)),
                "a put made inside the send, and how long it took ({congestion:?})"
            );
            assert_eq!(put(&member), Ok(0), "CONTROL: once the send returned");
            SessionDrive::close(&*member);
        });
    }
}

/// The replies written to a group under its row's send place are offered at once, with no wait
/// for the socket, which a sender of the group may wait on with that place held: on a full socket
/// each is dropped and charged to the transport's drops, as the tokio engine's group charges every
/// message it drops, but the first, whose frame the driver holds where the build has the hold and
/// the policy turns it on. No read runs, so the held frame does not leave. Nothing gives the
/// program's socket room again, so a reply that waited for it would never return. Turned red by a
/// reply dropped uncounted or counted twice, or a hold the policy did not ask.
#[cfg(all(feature = "app-transport", feature = "transport-stats"))]
#[test]
fn replies_the_full_socket_has_no_room_for_are_the_transports_drops() {
    use std::sync::atomic::Ordering;
    use wz_session_core::owned_send::OwnedSend;

    const REPLIES: usize = 3;

    let reply = || {
        let push = wz_session_core::push_build::build_push_literal_with_meta(
            "demo/group/reply",
            b"r",
            &wz_session_core::metadata::PushMetadata::default(),
        )
        .expect("a push of a short key");
        OwnedSend::publication(push, true, wz_session_core::qos::Priority::DEFAULT)
    };
    let on_a_full_socket = |seed, holds: bool| {
        let sim = Sim::new(seed);
        let (socket, _transport, member) = open_on_program_socket(&sim, holds);
        member.stage_group_replies(1, reply);
        assert_eq!(
            member.transport_stats().tx.n_dropped,
            0,
            "CONTROL: a socket with room takes a reply"
        );
        socket.full.store(true, Ordering::SeqCst);
        member.stage_group_replies(REPLIES, reply);
        assert_eq!(
            member.transport_stats().tx.n_dropped,
            REPLIES - usize::from(holds),
            "each reply the socket had no room for is the transport's drop (holding: {holds})"
        );
        SessionDrive::close(&*member);
    };
    each_seed(|seed| {
        on_a_full_socket(seed, false);
        if cfg!(feature = "multicast-send-hold") {
            on_a_full_socket(seed, true);
        }
    });
}

/// The place of a session's one group in its table of faces, the first past the dial role's.
#[cfg(all(wz_behind_waiters, wz_held_waits, feature = "multicast-send-hold"))]
const GROUP_PLACE: usize = 1;

/// A droppable put behind another's wait asks the group's socket for room as it asks a link's: the
/// session's waits for room hold the group's, which answers none while the socket is full and room
/// once it takes datagrams again.
#[cfg(all(wz_behind_waiters, wz_held_waits, feature = "multicast-send-hold"))]
#[test]
fn a_held_session_asks_the_group_socket_for_room() {
    let takes = |member: &MemberEngine| member.rooms().takes_within(GROUP_PLACE, 1_000, member);
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        assert!(takes(&member), "CONTROL: a socket with room");
        sim.fill_group(GROUP_AT);
        // The put offers the socket its frame, which it refuses and the driver holds.
        put_with(&sim, &member, CongestionControl::Drop);
        assert!(!takes(&member), "the group's socket takes none");
        sim.drain_group(GROUP_AT);
        assert!(takes(&member), "it takes datagrams again");
        SessionDrive::close(&*member);
    });
}

/// A group lost while a wait for its room holds its socket is joined again once the wait let go of it,
/// and not in the wait, however long the session waits there past the join it owes. The CONTROL is the
/// group lost inside the wait. Turned red by a join placed over the socket the wait still names
/// (`DirectIo::dial` asking no `LinkHeld::is_free`), or by one given up for good.
#[cfg(all(
    wz_behind_waiters,
    wz_held_waits,
    wz_waits_beside,
    feature = "multicast-send-hold",
    feature = "query",
    feature = "queryable",
    feature = "udp-listen"
))]
#[test]
fn a_group_lost_in_a_wait_for_its_room_is_joined_again_after_the_wait() {
    /// EBADF, which ends the socket, as Linux numbers it.
    const ENDS: i32 = 9;
    const AGAIN_MS: u64 = 100;
    const FULL_US: u64 = 50_000;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let member = filling_member_of(
            &sim,
            |config| config.limits = crate::tests::rejoined_after(AGAIN_MS as usize),
            |policy| {
                policy
                    .select_multicast_send_hold(MulticastSendHold::On)
                    .expect("a build carrying multicast-send-hold admits it on");
            },
        );
        sim.fill_group_for(GROUP_AT, FULL_US);
        // The driver holds this put's frame, which the socket has no room for.
        put_with(&sim, &member, CongestionControl::Drop);
        sim.refuse_next_datagram_of(SESSION_HOST, 0, ENDS);
        let lost = Rc::new(Cell::new(None));
        sim.beside_withheld_room({
            let (beside, clock, lost) = (member.clone(), sim.clock(), Rc::clone(&lost));
            move || {
                clock.advance_ms(FULL_US / 1_000 + 1);
                let _ = answer_on(&clock, &beside, CongestionControl::Drop);
                for _ in 0..4 * AGAIN_MS / 10 {
                    let _ = SessionDrive::read(&*beside, false);
                    clock.advance_ms(10);
                }
                lost.set(Some(answer_on(&clock, &beside, CongestionControl::Drop).0));
            }
        });
        let _ = (member.rooms()).takes_within(GROUP_PLACE, 1_000_000, &*member);
        assert_eq!(
            lost.take(),
            Some(Err(FanoutError::LinkLost)),
            "the group lost in the wait and joined no more there (seed {seed:#x})"
        );
        let _turned = sim.beside(&member);
        sim.turns_with_time(10, "the group to be joined again", || {
            answer_on(&sim.clock(), &member, CongestionControl::Drop).0 == Ok(0)
        });
        SessionDrive::close(&*member);
    });
}

/// The socket a blocking put waits on for its full group's room is closed by no other thread while the
/// wait names it: the session closes beside the wait and lets the group go, and the socket goes as the
/// wait lets go of it. The CONTROL is that the session closed inside the wait. Turned red by a wait that
/// names the group's socket and holds nothing of it (`Session::sleep_on_what_is_named`), or by one that
/// leaves the link in its row (`Session::let_go_link`).
// Where the put waits with the session's send lock held, a close of another thread waits for that lock.
#[cfg(all(wz_behind_waiters, not(wz_lock_held_in_room_wait)))]
#[test]
fn a_full_groups_socket_is_open_until_the_put_that_waits_for_it_lets_go_of_it() {
    each_seed(|seed| {
        let (sim, member) = open_filling(seed, |_| {});
        sim.fill_group(GROUP_AT);
        let sent = sim.sent_to_group(GROUP_AT);
        let closed = std::rc::Rc::new(std::cell::Cell::new(false));
        sim.beside_withheld_room({
            let (beside, closed) = (member.clone(), std::rc::Rc::clone(&closed));
            move || {
                SessionDrive::close(&*beside);
                closed.set(true);
            }
        });
        let (told, _) = answer_with(&sim, &member, CongestionControl::Block);
        assert!(told.is_err(), "CONTROL: no room for it, seed {seed:#x}");
        assert!(closed.get(), "CONTROL: the put waits, seed {seed:#x}");
        assert_eq!(sim.sent_to_group(GROUP_AT), sent, "CONTROL, seed {seed:#x}");
        assert_eq!(
            super::sim::names_closed(),
            0,
            "a name closed in a wait, seed {seed:#x}"
        );
        assert_eq!(
            sim.receivers_of_group(GROUP_AT),
            0,
            "the group is left after the wait, seed {seed:#x}"
        );
    });
}

/// The socket a close waits on for its full group's room is closed by no other close while the wait names
/// it: a second close of the session, made by another thread, ends beside the wait, and the socket goes
/// as the wait lets go of it. The CONTROL is that the second close ran inside the wait. Turned red by a
/// close that names the group's socket and holds nothing of it (`Session::rest_for_room`).
#[cfg(all(wz_behind_waiters, feature = "liveliness"))]
#[test]
fn a_full_groups_socket_is_open_until_the_close_that_waits_for_it_lets_go_of_it() {
    each_seed(|seed| {
        let (sim, member) = open_filling(seed, |_| {});
        sim.waits_block();
        sim.spend_idle_waits();
        sim.fill_group(GROUP_AT);
        member
            .declare_entity_on_wire(
                "demo/group/token",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the token is declared");
        let closed = std::rc::Rc::new(std::cell::Cell::new(false));
        sim.beside_withheld_room({
            let (beside, closed) = (member.clone(), std::rc::Rc::clone(&closed));
            move || {
                SessionDrive::close(&*beside);
                closed.set(true);
            }
        });
        SessionDrive::close(&*member);
        assert!(closed.get(), "CONTROL: the close waits, seed {seed:#x}");
        assert_eq!(
            super::sim::names_closed(),
            0,
            "a name closed in a wait, seed {seed:#x}"
        );
        assert_eq!(
            sim.receivers_of_group(GROUP_AT),
            0,
            "the group is left after the wait, seed {seed:#x}"
        );
    });
}

/// Under the pico profile a droppable put that finds the session held, here by a blocking put
/// waiting for room on the full group, is dropped at once and its caller is told, as pico's
/// put fails when its held transmit lock drops the message: the group's leg reports the held
/// session as a link's does. The droppable put is made inside the blocking put's wait, which then
/// waits its whole `wait_before_close`.
// The session is held by a put of another thread, which only a session of several threads has,
// waiting behind a held frame, which only the hold makes. In a build whose droppable put waits for its
// turn (`wz_place_turns`) the blocking put holds nothing as it waits, and the droppable one waits
// behind it: `turns`.
#[cfg(all(
    feature = "threads",
    feature = "multicast-send-hold",
    not(wz_place_turns)
))]
#[test]
fn under_the_pico_profile_a_put_behind_a_held_group_session_is_told() {
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        sim.fill_group(GROUP_AT);
        // The driver holds this put's frame, which the blocking put below waits behind.
        put_with(&sim, &member, CongestionControl::Drop);
        let told = Rc::new(Cell::new(None));
        sim.beside_withheld_room({
            let (member, clock, told) = (member.clone(), sim.clock(), Rc::clone(&told));
            move || {
                let started = clock.now_us();
                let dropped = member.publish_on_wire_all(
                    "demo/group/full",
                    &WireKey::literal(),
                    b"behind",
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Drop),
                );
                told.set(Some((dropped, clock.now_us() - started)));
            }
        });
        let waited = dropped_with(&sim, &member, CongestionControl::Block);
        assert_eq!(
            told.take(),
            Some((Err(wz_capi_port::FanoutError::HeldConduit), 0)),
            "told at once, while the blocking put holds the session"
        );
        assert_eq!(waited, CLOSE_WAIT, "the blocking put's own wait");
        SessionDrive::close(&*member);
    });
}

/// A blocking put behind a held frame waits its whole `wait_before_close` for the socket, and
/// is then dropped and counted, as the tokio engine's group drops it: a multicast transport
/// closes nothing on a congestion drop. The group is still joined, and once the socket takes
/// datagrams again the next put offers the held frame first and then leaves itself. Turned red
/// by a blocking put that returns before its wait, one dropped uncounted, a drop that leaves the
/// group, or a held frame the next put does not offer.
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_blocking_put_on_a_full_group_waits_its_close_wait_and_closes_nothing() {
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        // Each look of a wait takes its time of the clock, as a host's does.
        sim.spend_idle_waits();
        sim.fill_group(GROUP_AT);
        put_with(&sim, &member, CongestionControl::Drop);
        assert_eq!(
            member.group_congestion_drops(),
            counted(0),
            "CONTROL: the first frame is held, not dropped"
        );

        let took = dropped_with(&sim, &member, CongestionControl::Block);
        assert_eq!(took, CLOSE_WAIT, "a blocking put waits its whole wait");
        assert_eq!(member.group_congestion_drops(), counted(1));
        assert!(!SessionDrive::is_closed(&*member), "the session is open");
        assert_eq!(
            sim.receivers_of_group(GROUP_AT),
            1,
            "the group was not left"
        );

        let before = sim.sent_to_group(GROUP_AT);
        sim.drain_group(GROUP_AT);
        put_with(&sim, &member, CongestionControl::Block);
        assert_eq!(
            sim.sent_to_group(GROUP_AT),
            before + 2,
            "the held frame, then the put's own"
        );
        SessionDrive::close(&*member);
    });
}

/// A put its full group drops is told the drop, and never that a link was lost: a droppable one as
/// a congestion drop and a blocking one as its wait spent, whether it fills one frame or several,
/// and whether the session listens for peers beside its group or is on the group alone. The CONTROL
/// is that the group stands after each and takes the next put once its socket has room.
#[cfg(all(feature = "multicast-send-hold", feature = "listen"))]
#[test]
fn a_put_a_full_group_drops_is_told_the_drop_and_no_lost_link() {
    let long = PAYLOAD.repeat(24);
    // A session holds links beside its group only in a build that joins one beside them.
    for listens in [false, cfg!(feature = "multicast-beside-unicast")] {
        for payload in [&PAYLOAD[..], &long] {
            each_seed(|seed| {
                let (sim, member) = open_filling_with(
                    seed,
                    |config| {
                        if listens {
                            config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]);
                        }
                    },
                    |policy| {
                        policy
                            .select_multicast_send_hold(MulticastSendHold::On)
                            .expect("a build carrying multicast-send-hold admits it on");
                    },
                );
                // Each look of a wait takes its time of the clock, as a host's does.
                sim.spend_idle_waits();
                sim.fill_group(GROUP_AT);
                // The driver holds this put's frame, which the puts below wait behind.
                put_with(&sim, &member, CongestionControl::Drop);
                for (congestion, told) in [
                    (CongestionControl::Drop, FanoutError::HeldConduit),
                    (CongestionControl::Block, FanoutError::Expired),
                ] {
                    let sent = member.publish_on_wire_all(
                        "demo/group/full",
                        &WireKey::literal(),
                        payload,
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(congestion),
                    );
                    assert_eq!(
                        sent,
                        Err(told),
                        "{} bytes, listens: {listens}, {congestion:?}",
                        payload.len()
                    );
                }
                sim.drain_group(GROUP_AT);
                put_with(&sim, &member, CongestionControl::Block);
                SessionDrive::close(&*member);
            });
        }
    }
}

/// A session's no-progress window reaches its group: a blocking put behind a held frame, nothing of
/// it leaving, ends at the window and not at the whole wait, dropped and counted, and the group
/// stands. The CONTROL is the same put of a session that states no window, which waits its whole
/// wait. Turned red by a group's wait for room that reads the whole wait alone.
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_blocking_put_on_a_full_group_ends_at_the_sessions_no_progress_window() {
    const WINDOW: u64 = CLOSE_WAIT / 3;
    for (window, waits) in [(None, CLOSE_WAIT), (Some(WINDOW), WINDOW)] {
        each_seed(|seed| {
            let (sim, member) = open_filling_with(
                seed,
                |config| config.tx_queue.no_progress_us = window,
                |policy| {
                    policy
                        .select_multicast_send_hold(MulticastSendHold::On)
                        .expect("a build carrying multicast-send-hold admits it on");
                },
            );
            // Each look of a wait takes its time of the clock, as a host's does.
            sim.spend_idle_waits();
            sim.fill_group(GROUP_AT);
            put_with(&sim, &member, CongestionControl::Drop);

            let took = dropped_with(&sim, &member, CongestionControl::Block);
            assert_eq!(took, waits, "a session whose window is {window:?}");
            assert_eq!(member.group_congestion_drops(), counted(1));
            assert!(!SessionDrive::is_closed(&*member), "the session is open");
            SessionDrive::close(&*member);
        });
    }
}

/// Under the policy on, a declaration the group is told, whose frame the full socket refused,
/// marks the group's row due at once, in either form of the engine's calls, so the read offers the
/// frame again on the group's tick and not at the next beacon a minute away. CONTROL: the socket
/// takes nothing while it is full. Turned red by a tell that leaves its group's row due as it was
/// (`GroupTx::send`).
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_declaration_the_full_socket_refused_marks_the_groups_row_due_at_once() {
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        let row_due = || member.group_row_due_us().expect("the group's row");
        let at_the_beacon = row_due();
        sim.fill_group(GROUP_AT);
        let sent = sim.sent_to_group(GROUP_AT);
        let declared = member.declare_entity_on_wire(
            "demo/group/told",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                wz_capi_port::SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {}),
            ),
        );
        assert!(declared.is_ok(), "the subscriber is declared: {declared:?}");
        assert_eq!(
            sim.sent_to_group(GROUP_AT),
            sent,
            "CONTROL: the socket takes nothing while it is full"
        );
        let marked = row_due();
        assert!(
            marked.saturating_add(30_000_000) < at_the_beacon,
            "the row is due at once, not at the beacon: {marked} against {at_the_beacon}"
        );
        SessionDrive::close(&*member);
    });
}

/// Under the policy on, a step of the group's session made while the row's send place is held reads
/// nothing of the frame the link keeps, which that holder may be moving: the row is left due on the
/// group's tick. The holder's own thread makes the step, which tries the place and waits for none. CONTROL: the step after the hold reads the frame's own due, the link's
/// tick away. Turned red by a walk's tail that reads the due of the frame kept with the place not
/// held (`Session::group_kept_due`), or by one that leaves the frame out where it is held.
#[cfg(all(
    feature = "multicast-send-hold",
    feature = "app-transport",
    feature = "threads",
    not(wz_one_lock)
))]
#[test]
fn a_step_beside_a_holder_of_the_groups_place_reads_no_due_of_the_frame_kept() {
    let tick_us = u64::from(crate::engine::GROUP_TICK_MS) * 1_000;
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        let engine: &MemberEngine = &member;
        let clock = sim.clock();
        let left_us = || {
            let due_us = engine.group_row_due_us().expect("the group's row");
            due_us.saturating_sub(clock.now_us())
        };
        sim.fill_group(GROUP_AT);
        put_with(&sim, engine, CongestionControl::Drop);
        let beside = engine
            .holding_the_group_place(|| {
                SessionDrive::read(engine, false).expect("the session reads");
                left_us()
            })
            .expect("the group's row holds its send part");
        assert_eq!(beside, tick_us, "due on the group's tick");
        SessionDrive::read(engine, false).expect("the session reads");
        let own = left_us();
        assert!(
            (1..tick_us).contains(&own),
            "CONTROL: the frame's own due, {own} us on"
        );
        SessionDrive::close(engine);
    });
}

/// Under the policy on, over a stack whose waits name no room of the group's, a step of the group's
/// session that offers its held frame to a socket still
/// full leaves the group's row due on the group's tick, armed by the tail of the step's walk, not
/// at the next beacon a minute away. CONTROL: the socket takes nothing before the read or at it.
/// Turned red by a walk's tail that arms the row at the session's own due alone
/// (`GroupPump::due_us` leaving the held frame out), or by one that arms nothing
/// (`Session::group_step`).
#[cfg(all(feature = "multicast-send-hold", not(wz_held_waits)))]
#[test]
fn a_step_that_leaves_its_frame_held_keeps_the_groups_row_due_on_its_tick() {
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        let row_due = || member.group_row_due_us().expect("the group's row");
        let at_the_beacon = row_due();
        sim.fill_group(GROUP_AT);
        let sent = sim.sent_to_group(GROUP_AT);
        put_with(&sim, &member, CongestionControl::Drop);
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!(
            sim.sent_to_group(GROUP_AT),
            sent,
            "CONTROL: the socket takes nothing while it is full"
        );
        let after = row_due();
        assert!(
            after.saturating_add(30_000_000) < at_the_beacon,
            "the row is due on the group's tick after the step, not at the beacon: {after} against \
             {at_the_beacon}"
        );
        SessionDrive::close(&*member);
    });
}
