// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put to a group and to links beside it, any of them full: it waits for one peer that takes
//! nothing once and no longer for several, whichever of them it asks first and whether the links
//! end with its wait or stand. The group's socket refuses what it has no room for, as a host's does.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, OnceLock};

use wz_capi_port::{FanoutError, ListenerAsk, PeerLists, SessionDrive, SubscriberSink, WireKey};
#[cfg(wz_beats_wait)]
use wz_runtime_coop::ClockSource as _;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
#[cfg(wz_beats_wait)]
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{answer_on, answer_with, filling_member_of, CLOSE_WAIT, DROP_WAIT};
use crate::tests::sim::{each_seed, Dialler, Sim, StandIn, SESSION_HOST};
use crate::tests::world_group::{open_member_under, MemberEngine, GROUP_AT};
use crate::tests::{CatchAll, Stated};
use crate::EngineHold;

/// What a put may take past its wait: a look at a link.
const LOOK_US: u64 = 2_000;

/// More puts than a link keeps of its own before one waits.
const MOST: usize = 4_096;

/// A peer on each link of a member, with the end of its stream the member's session writes to.
type Peers = Vec<(StandIn, SocketAddr)>;

/// A member of `sim` beside `links` peers that dialled it, its config changed by `tune`, under the
/// policy `select` leaves.
pub(super) fn member_beside(
    sim: &Sim,
    links: u8,
    tune: impl FnOnce(&mut Stated),
    select: impl FnOnce(&mut SessionPolicy),
) -> (EngineHold<MemberEngine>, Peers) {
    member_beside_those_of(sim, &sim.dialler(), links, tune, select)
}

/// [`member_beside`], the peers begun by `dialler`.
fn member_beside_those_of(
    sim: &Sim,
    dialler: &Dialler,
    links: u8,
    tune: impl FnOnce(&mut Stated),
    select: impl FnOnce(&mut SessionPolicy),
) -> (EngineHold<MemberEngine>, Peers) {
    let to = SocketAddr::new(SESSION_HOST, 7447);
    let member = filling_member_of(
        sim,
        |config| {
            config.lease_ms = 60_000;
            config.max_faces = usize::from(links.max(1));
            config.set_listen(vec![format!("tcp/{to}")]);
            tune(config);
        },
        select,
    );
    let peers = (0..links)
        .map(|at| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3 + at));
            let peer = dialler.tcp(host, to, 0xc1 + at, WhatAmI::Client, CatchAll::None);
            sim.reads_until(&member, "the peer's link", || {
                peer.established() && member.faces_up() == usize::from(at) + 1
            });
            let at = sim.dialled_from(host, to).expect("the peer dialled");
            (peer, at)
        })
        .collect();
    // A wait nothing ends spends the world's clock, as a host's does.
    sim.spend_idle_waits();
    (member, peers)
}

/// The member, and a peer on each of its links.
pub(super) struct Scene {
    sim: Sim,
    member: EngineHold<MemberEngine>,
    peers: Peers,
}

impl Scene {
    /// A member beside `links` peers that dialled it, whose links stand past a put's wait where
    /// `keeps` says so and end with it otherwise.
    fn new(seed: u64, links: u8, keeps: bool) -> Self {
        Self::of(seed, links, |config| {
            config.tx_queue.expiry_keeps_session = keeps;
        })
    }

    /// A member beside `links` peers that dialled it, its config changed by `tune`.
    fn of(seed: u64, links: u8, tune: impl FnOnce(&mut Stated)) -> Self {
        Self::under(seed, links, tune, |_| {})
    }

    /// [`Self::of`] under the policy `select` leaves.
    fn under(
        seed: u64,
        links: u8,
        tune: impl FnOnce(&mut Stated),
        select: impl FnOnce(&mut SessionPolicy),
    ) -> Self {
        let sim = Sim::new(seed);
        let (member, peers) = member_beside(&sim, links, tune, select);
        Self { sim, member, peers }
    }

    /// No link takes a byte more.
    fn fill_links(&self) {
        self.peers
            .iter()
            .for_each(|(_, at)| self.sim.withhold_room(*at));
    }

    /// How many puts the full links keep of their own.
    pub(super) fn kept(seed: u64, links: u8) -> usize {
        let scene = Self::new(seed, links, true);
        scene.fill_links();
        (0..MOST)
            .find(|_| scene.put(CongestionControl::Block).1 != 0)
            .expect("CONTROL: a full link has a put wait")
    }

    fn put(&self, congestion: CongestionControl) -> Told {
        answer_with(&self.sim, &self.member, congestion)
    }

    /// What a blocking put made `from` there is told.
    fn put_from(&self, from: From) -> Told {
        match from {
            From::Thread => {
                // The threads that step the session go on beside the wait.
                #[cfg(feature = "threads")]
                let _steps = {
                    let member = self.member.clone();
                    self.sim.beside_stepping(
                        &self.member,
                        std::rc::Rc::new(move || {
                            #[cfg(wz_path_tasks)]
                            let _ = member.path_lease_turn(0);
                            let _ = member.read_as_its_own(0);
                        }),
                    )
                };
                self.put(CongestionControl::Block)
            }
            From::Step => {
                self.member.driven_by_program();
                self.put(CongestionControl::Block)
            }
            From::Callback => {
                let told: Arc<OnceLock<Told>> = Arc::default();
                let (into, of, clock) = (told.clone(), self.member.clone(), self.sim.clock());
                let calls = move |_: &SampleRef<'_>| {
                    let _ = into.set(answer_on(&clock, &of, CongestionControl::Block));
                };
                let sink = SubscriberSink::shared(calls);
                let ask = ListenerAsk::subscriber(Locality::Any, sink);
                self.member
                    .declare_entity_on_wire(ASKED, WireKey::literal(), None, ask)
                    .expect("the session declares the subscriber");
                self.peers[0].0.push(ASKED, b"1");
                self.sim
                    .reads_until(&self.member, "the callback", || told.get().is_some());
                *told.get().expect("the callback put")
            }
        }
    }
}

/// What each token the members below declare behind what their links and groups have no room for begins with.
#[cfg(all(
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    wz_window_waits,
    not(wz_told_at_once)
))]
const TOKEN: &str = "demo/close/both";

/// A reader of the group's datagrams on a host of its own, which reads at each turn of the world: when
/// it was first told [`TOKEN`], on the world's clock.
#[cfg(all(
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    wz_window_waits,
    not(wz_told_at_once)
))]
fn group_told_at(
    sim: &Sim,
) -> (
    crate::tests::sim::Beside,
    std::rc::Rc<core::cell::Cell<Option<u64>>>,
) {
    use crate::tests::sim::SimUdpSocket;
    use wz_runtime_coop::udp_link::DatagramSocket as _;
    use wz_runtime_coop::ClockSource as _;

    let host = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 200));
    let reader =
        SimUdpSocket::bind(SocketAddr::new(host, GROUP_AT.port())).expect("a host of its own");
    reader.receive_group(GROUP_AT);
    let (reader, clock) = (core::cell::RefCell::new(reader), sim.clock());
    let told = std::rc::Rc::new(core::cell::Cell::new(None));
    let tells = std::rc::Rc::clone(&told);
    let reads = sim.beside_each_turn(move || {
        let mut buf = vec![0; usize::from(u16::MAX)];
        while let Ok(Some(got)) = reader.borrow_mut().try_recv(&mut buf) {
            let mut texts = buf[..got.len].windows(TOKEN.len());
            if tells.get().is_none() && texts.any(|text| text == TOKEN.as_bytes()) {
                tells.set(Some(clock.now_us()));
            }
        }
    });
    (reads, told)
}

/// Declare tokens on `member`, whose group is full, until its full link keeps no more of them and the session
/// owes it one: how many.
#[cfg(all(
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    wz_window_waits,
    not(wz_told_at_once)
))]
fn tokens_until_owed(member: &MemberEngine) -> usize {
    (1..=MOST)
        .find(|nth| {
            member
                .declare_entity_on_wire(
                    &format!("{TOKEN}/{nth}"),
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("the token is declared");
            member.links_owe()
        })
        .expect("CONTROL: a full link is owed what it has no room for")
}

/// How many tokens `peer` was told.
#[cfg(all(
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    wz_window_waits,
    not(wz_told_at_once)
))]
fn tokens_told(peer: &StandIn) -> usize {
    peer.seen(|seen| {
        let changes = seen.entity_changes.iter();
        changes.filter(|(change, _)| *change == "token").count()
    })
}

/// A close owed a token by its group and by its link, neither of which has room, sleeps for both: each is
/// told the token as its own room comes, the group first and the link a second after it, and the close
/// looks at them, and asks for their room, a few times in all. The CONTROLs are that neither was told ahead of
/// the close, and that the close waited for the later. Turned red by a rest that names the one and leaves
/// out the other, or that is a look where it names both (`Session::rest_for_room`).
#[cfg(all(
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    wz_window_waits,
    not(wz_told_at_once)
))]
#[test]
fn a_close_sleeps_for_the_room_of_its_group_and_of_its_link_at_once() {
    use wz_runtime_coop::ClockSource as _;

    const GROUP_FULL_US: u64 = 500_000;
    const LINK_FULL_US: u64 = 1_500_000;
    /// What the group is heard to be told in past its room: its reader is turned as the next wait ends,
    /// which the lease of the link's peer bounds.
    const TELLS_US: u64 = 10_000_000 / 64;
    const MOST_LOOKS: usize = 64;
    each_seed(|seed| {
        let kept = Scene::kept(seed, 1);
        let scene = Scene::new(seed, 1, true);
        let (peer, at) = &scene.peers[0];
        scene.fill_links();
        for _ in 0..kept {
            let (told, _) = scene.put(CongestionControl::Block);
            assert!(told.is_ok(), "CONTROL: {seed:#x}: {told:?}");
        }
        let (_reads, group_told) = group_told_at(&scene.sim);
        scene.sim.fill_group_for(GROUP_AT, GROUP_FULL_US);
        let tokens = tokens_until_owed(&scene.member);
        assert_eq!(
            (group_told.get(), tokens_told(peer)),
            (None, 0),
            "CONTROL: {seed:#x}"
        );

        let clock = scene.sim.clock();
        let from_us = clock.now_us();
        scene.sim.room_again_at(*at, from_us + LINK_FULL_US);
        let looked = || {
            scene
                .member
                .takes
                .last_looks
                .load(core::sync::atomic::Ordering::Relaxed)
        };
        let before = looked();
        let _ = scene.sim.take_asked_waits();
        SessionDrive::close(&*scene.member);
        let asked = scene.sim.take_asked_waits().len();
        let took_us = clock.now_us() - from_us;
        scene.sim.turns_to_rest();
        let of = format!("seed {seed:#x}, closed in {took_us} us");
        assert!(took_us >= LINK_FULL_US, "CONTROL: {of}");
        let group_us = group_told.get().map(|at_us| at_us - from_us);
        assert!(
            group_us.is_some_and(|us| us <= GROUP_FULL_US + TELLS_US),
            "{of}: the group told at {group_us:?}"
        );
        assert_eq!(tokens_told(peer), tokens, "{of}");
        let looks = looked() - before;
        assert!(looks <= MOST_LOOKS, "{of}: {looks} looks");
        assert!(asked <= MOST_LOOKS, "{of}: {asked} waits asked");
    });
}

/// A close hears the peer of a link fall silent while it waits for its group's room too: a peer that
/// says once that it lives, long before the group takes what it is owed, is waited for the lease it said
/// from there, and not from the end of the group's wait. The CONTROLs are that the group was told its
/// token, and that the close waited for the link past that. Turned red by a rest no silence bounds while a group
/// waits (`Session::look_at_owed`).
#[cfg(all(
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    wz_window_waits,
    wz_peer_progress,
    not(wz_told_at_once)
))]
#[test]
fn a_close_hears_its_link_fall_silent_while_its_group_waits() {
    use wz_runtime_coop::ClockSource as _;

    const LEASE_MS: u64 = 4_000;
    const SPEAKS_AT_US: u64 = 100_000;
    const GROUP_FULL_US: u64 = 3_000_000;
    /// The part of the lease between two looks at the peer, which hears of it and then of its silence, and
    /// the looks the close ends in.
    const LATE_US: u64 = LEASE_MS * 1_000 / 64 * 2 + 30_000;
    let seed = wz_host_test_support::seeds::SEEDS[0];
    let kept = Scene::kept(seed, 1);
    let sim = Sim::new(seed);
    let (member, peers) = member_beside_those_of(
        &sim,
        &sim.dialler().leasing(LEASE_MS),
        1,
        |config| config.tx_queue.expiry_keeps_session = true,
        |_| {},
    );
    let scene = Scene { sim, member, peers };
    let (peer, at) = &scene.peers[0];
    scene.fill_links();
    // Its own KeepAlives would say that it lives.
    peer.freeze();
    for _ in 0..kept {
        let (told, _) = scene.put(CongestionControl::Block);
        assert!(told.is_ok(), "CONTROL: {told:?}");
    }
    let (_reads, group_told) = group_told_at(&scene.sim);
    scene.sim.fill_group_for(GROUP_AT, GROUP_FULL_US);
    let _ = tokens_until_owed(&scene.member);
    let clock = scene.sim.clock();
    let from_us = clock.now_us();
    let (at, spoke) = (*at, core::cell::Cell::new(false));
    let _speaks = scene.sim.beside_each_turn(move || {
        if clock.now_us() >= from_us + SPEAKS_AT_US && !spoke.replace(true) {
            crate::tests::sim::speak_beside(at);
        }
    });
    SessionDrive::close(&*scene.member);
    let took_us = scene.sim.clock().now_us() - from_us;
    let group_us = group_told.get().map(|at_us| at_us - from_us);
    assert!(group_us.is_some(), "CONTROL: closed in {took_us} us");
    assert!(
        took_us > LEASE_MS * 1_000,
        "CONTROL: closed in {took_us} us, the group told at {group_us:?}"
    );
    let most_us = SPEAKS_AT_US + LEASE_MS * 1_000 + LATE_US;
    assert!(took_us <= most_us, "closed in {took_us} us, past {most_us}");
}

/// A put held by a full link alone sleeps for that link's room, in a session that joins a group which
/// takes the put as in one that joins none. Turned red by a look each millisecond wherever the
/// session joins a group.
#[test]
fn a_put_held_by_a_link_alone_sleeps_for_its_room_beside_a_group() {
    each_seed(|seed| {
        let kept = Scene::kept(seed, 1);
        let scene = Scene::new(seed, 1, true);
        scene.fill_links();
        for _ in 0..kept {
            assert_eq!(scene.put(CongestionControl::Block).1, 0, "seed {seed:#x}");
        }
        let _ = scene.sim.take_asked_waits();
        let (sent, took) = scene.put(CongestionControl::Block);
        assert!(took >= CLOSE_WAIT, "seed {seed:#x}: {took} us, {sent:?}");
        let waits = scene.sim.take_asked_waits();
        let most = MemberEngine::most_waits(CLOSE_WAIT);
        assert!(waits.len() as u64 <= most, "seed {seed:#x}: {waits:?}");
        SessionDrive::close(&*scene.member);
    });
}

/// A heartbeat of a member whose group has no room is not told as sent, though the link beside it took
/// it: no job owes a group its word, so the period alone says it again, to both, and the link is told
/// nothing between the two. Turned red by a full group counted as a link its job owes
/// (`Session::beat_fell_short`), which ends the put with what the links took.
#[cfg(wz_beats_wait)]
#[test]
fn a_heartbeat_a_full_group_did_not_take_is_not_told_as_sent() {
    const PERIOD_MS: u64 = 60;
    each_seed(|seed| {
        let scene = Scene::new(seed, 1, true);
        let (sim, peer) = (&scene.sim, &scene.peers[0].0);
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (slot, session) = (told.clone(), EngineHold::downgrade(&scene.member));
        let clock = sim.clock();
        scene
            .member
            .start_ticker(
                PERIOD_MS,
                wz_capi_port::Tick::shared(move || {
                    let member = session.upgrade().expect("the session of its job");
                    let mut beat = PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Block);
                    beat.restates = true;
                    let began = clock.now_us();
                    let sent =
                        member.publish_on_wire_all(ASKED, &WireKey::literal(), b"beat", &beat);
                    let run = (began, sent.map(|_| ()), clock.now_us());
                    slot.lock().unwrap().push(run);
                    true
                }),
            )
            .expect("the engine runs periodic jobs");
        sim.fill_group(GROUP_AT);
        let runs = |count| {
            sim.advance_ms(PERIOD_MS + 1);
            sim.reads_until(&scene.member, "the beat", || {
                told.lock().unwrap().len() == count && peer.seen(|s| s.pushes) == count
            });
        };
        runs(1);
        let first = told.lock().unwrap()[0].1;
        assert!(
            matches!(first, Err(FanoutError::NoRoom | FanoutError::TookInPart)),
            "seed {seed:#x}: {first:?}"
        );
        sim.drain_group(GROUP_AT);
        runs(2);
        let told = told.lock().unwrap();
        let ((_, _, ended), (began, second, _)) = (told[0], told[1]);
        assert_eq!(second, Ok(()), "seed {seed:#x}");
        assert!(
            began >= ended + PERIOD_MS * 1_000,
            "seed {seed:#x}: at {began} after {ended}"
        );
        SessionDrive::close(&*scene.member);
    });
}

/// The key whose value has a callback put.
const ASKED: &str = "demo/limit/asked";

/// What a put answered, and how long it held its caller, in microseconds.
type Told = (Result<usize, FanoutError>, u64);

/// Where a put is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum From {
    /// A thread of the program's, the session stepped beside it where it has threads.
    Thread,
    /// The thread that steps a session its program drives.
    Step,
    /// A callback of the session's read.
    Callback,
}

/// How long the group's socket is full, in microseconds: past every wait of a put, which so ends
/// however long it goes on.
const FULL_US: u64 = 60_000_000;

/// A blocking put is held for `wait_before_close` and no longer, whatever the session does beside its
/// wait: its JOINs and KeepAlives, due sooner than the wait ends or later, refused by the full socket or
/// taken by one that has room for no more than they are. One made where nothing waits, on the thread
/// that steps the session or in a callback of its read, is refused at once. Turned red by anything but
/// bytes of the program's the full one took that begins its rest anew.
#[test]
fn no_step_of_the_session_holds_a_blocking_put_past_its_limit() {
    const SEED: u64 = 0x5eed_0001;
    let kept = Scene::kept(SEED, 1);
    let mut red = Vec::new();
    for limit_us in [500_000, 1_000_000, 2_000_000, 4_000_000, 5_000_000] {
        for (join_ms, lease_ms) in [(250, 60_000), (2_500, 10_000), (60_000, 180_000)] {
            for (group, link) in [
                (Some(0), false),
                (Some(JOIN_FITS), false),
                (None, true),
                (Some(0), true),
                (Some(JOIN_FITS), true),
            ] {
                for from in [From::Thread, From::Step, From::Callback] {
                    let scene = Scene::of(SEED, 1, |config| {
                        config.tx_queue.wait_before_close_us = limit_us;
                        config.tx_queue.expiry_keeps_session = true;
                        config.groups[0].profile.join_interval_ms = join_ms;
                        config.groups[0].profile.lease_ms = lease_ms;
                    });
                    let mate = open_member_under(
                        &scene.sim,
                        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)),
                        0xb7,
                        |config| {
                            config.groups[0].profile.join_interval_ms = join_ms;
                            config.groups[0].profile.lease_ms = lease_ms;
                        },
                        |_| {},
                    );
                    let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
                    mate.declare_entity_on_wire(
                        "demo/group/full",
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(Locality::Any, sink),
                    )
                    .expect("the mate declares its subscriber");
                    let _mate = scene.sim.beside(&mate);
                    scene
                        .sim
                        .reads_until(&scene.member, "the mate to be a member", || {
                            scene.member.group_member_zids().len() == 1
                        });
                    // In any other build no reply of a callback waits, whoever reads.
                    #[cfg(wz_replies_wait)]
                    scene.sim.reads_for_itself(true);
                    if link {
                        scene.fill_links();
                        for _ in 0..kept {
                            assert_eq!(scene.put(CongestionControl::Block), (Ok(0), 0));
                        }
                    }
                    if let Some(fits) = group {
                        scene.sim.fill_group_refusing(GROUP_AT, fits, FULL_US);
                    }
                    let before = scene.sim.sent_to_group(GROUP_AT);
                    let (sent, took) = scene.put_from(from);
                    let joined = scene.sim.sent_to_group(GROUP_AT) - before;
                    let joins = cfg!(feature = "threads") && join_ms * 1_000 < limit_us;
                    if from == From::Thread && group == Some(JOIN_FITS) && joins {
                        assert_ne!(joined, 0, "CONTROL: a JOIN left in the put's wait");
                    }
                    // A build without the program's transport drives a stepped session over the
                    // host's links, whose sends wait as a thread's do (`Session::program_drives`).
                    let waits = from == From::Thread
                        || (from == From::Step && !cfg!(feature = "app-transport"));
                    let due = if waits { limit_us } else { 0 };
                    if sent.is_ok() || !(due..=due + LOOK_US).contains(&took) {
                        red.push(format!(
                            "{limit_us} us, a JOIN each {join_ms} ms of {lease_ms}, group {group:?}, \
                             link {link}, {from:?}: {took} us, {sent:?}"
                        ));
                    }
                    SessionDrive::close(&*scene.member);
                }
            }
        }
    }
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The bytes a full group's socket still takes in one datagram: a JOIN, and no put of the scene.
const JOIN_FITS: usize = 512;

/// A blocking put waits `wait_before_close` in all for peers that take nothing: for the group, for a
/// link, and for the group beside one link or three of them, whether the links end with the wait or
/// stand past it. Turned red by a wait for a link that begins as the group's ends, or by one made
/// for the group again once the links ended.
#[test]
fn a_blocking_put_waits_for_a_full_group_and_full_links_together() {
    each_seed(|seed| {
        for (group_full, links) in [(true, 0), (false, 1), (true, 1), (true, 3)] {
            let kept = if links == 0 {
                0
            } else {
                Scene::kept(seed, links)
            };
            for keeps in [true, false] {
                let case = format!("seed {seed:#x}, group {group_full}, {links} links, {keeps}");
                let scene = Scene::new(seed, links, keeps);
                scene.fill_links();
                for _ in 0..kept {
                    assert_eq!(scene.put(CongestionControl::Block), (Ok(0), 0), "{case}");
                }
                if group_full {
                    scene.sim.fill_group_refusing(GROUP_AT, 0, FULL_US);
                }
                let (sent, took) = scene.put(CongestionControl::Block);
                // One link that ended as the put waited leaves the put to the group, which takes it.
                let taken = !group_full && !keeps;
                assert_eq!(sent.is_err(), !taken, "CONTROL: {case}: {sent:?}");
                assert!(
                    (CLOSE_WAIT..=CLOSE_WAIT + LOOK_US).contains(&took),
                    "{case}: held {took} us, {sent:?}"
                );
                SessionDrive::close(&*scene.member);
            }
        }
    });
}

/// [`a_blocking_put_waits_for_a_full_group_and_full_links_together`] of a put that may be dropped,
/// which waits `wait_before_drop` in all. Turned red by a wait for a link that begins as the group's
/// ends.
#[test]
fn a_droppable_put_waits_for_a_full_group_and_full_links_together() {
    each_seed(|seed| {
        for (group_full, links) in [(true, 0), (false, 1), (true, 1), (true, 3)] {
            let case = format!("seed {seed:#x}, group {group_full}, {links} links");
            let kept = if links == 0 {
                0
            } else {
                Scene::kept(seed, links)
            };
            let scene = Scene::new(seed, links, true);
            scene.fill_links();
            for _ in 0..kept {
                assert_eq!(scene.put(CongestionControl::Block), (Ok(0), 0), "{case}");
            }
            if group_full {
                scene.sim.fill_group_refusing(GROUP_AT, 0, FULL_US);
            }
            let (sent, took) = scene.put(CongestionControl::Drop);
            assert!(
                (DROP_WAIT..=DROP_WAIT + LOOK_US).contains(&took),
                "{case}: held {took} us, {sent:?}"
            );
            SessionDrive::close(&*scene.member);
        }
    });
}

/// A droppable put the group had no room for is told dropped whatever `peer-drop-told` says, as
/// zenoh-pico's is, whose send on a group answers its transmit lock or its one socket
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_z_transport_tx_send_n_msg(&zn->_tp._transport._multicast._common, z_msg, reliability, cong_ctrl, NULL);`),
/// unless a link beside the group took it; and one the group took is sent though a link had no room.
/// A put with links alone, which the policy answers, is
/// `drop_waits::the_puts_of_a_session_whose_one_peer_stopped_answer_as_its_policy_says`'s.
#[cfg(wz_peer_puts_go_on)]
#[test]
fn a_put_the_group_drops_is_told_whatever_the_policy_of_a_peers_drops_says() {
    let dropped = Err(FanoutError::HeldConduit);
    each_seed(|seed| {
        for told in [false, true] {
            // Whether the group is full, how many links stand beside it and whether they are.
            for (group_full, links, links_full, due) in [
                (true, 0, false, dropped),
                (true, 1, false, Ok(0)),
                (true, 1, true, if told { dropped } else { Ok(0) }),
                (false, 1, true, Ok(0)),
            ] {
                let case = format!(
                    "seed {seed:#x}, told {told}, group {group_full}, {links} links, {links_full}"
                );
                let kept = if links_full {
                    Scene::kept(seed, links)
                } else {
                    0
                };
                let scene = Scene::under(
                    seed,
                    links,
                    |config| config.tx_queue.expiry_keeps_session = true,
                    |policy| {
                        policy
                            .select_peer_drop_told(told.into())
                            .expect("the test build's domain holds both values");
                    },
                );
                if links_full {
                    scene.fill_links();
                }
                for _ in 0..kept {
                    assert_eq!(scene.put(CongestionControl::Block), (Ok(0), 0), "{case}");
                }
                if group_full {
                    scene.sim.fill_group_refusing(GROUP_AT, 0, FULL_US);
                }
                let (sent, took) = scene.put(CongestionControl::Drop);
                assert_eq!(sent, due, "{case}: held {took} us");
                assert!(
                    (DROP_WAIT..=DROP_WAIT + LOOK_US).contains(&took),
                    "CONTROL: {case}: held {took} us, {sent:?}"
                );
                SessionDrive::close(&*scene.member);
            }
        }
    });
}
