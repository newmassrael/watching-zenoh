// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a member's session says of its own, its JOINs and its KeepAlives, while its group's socket
//! has no room: it waits for that room beside the group's input rather than offering the socket the
//! same datagram again and again, and loses no message by it. The reads of the session wait on the
//! world's clock, so a read that waits for nothing leaves the clock where it stands, and the
//! datagrams the full socket was offered are counted.

use wz_capi_port::{ListenerAsk, PeerLists, SessionApi, SubscriberSink};
use wz_session_core::multicast_params::GroupJoinRule;
use wz_session_core::policy::KeepAlivePace;
use wz_session_core::wire_const::T_MID_JOIN;
use wz_session_core::WhatAmI;

use super::*;

/// How long a member hears nothing of another before it lets go of it.
const LEASE_MS: u64 = 3_000;
/// How far apart a member's JOINs are.
const JOIN_MS: u64 = 2_500;
/// How long the group stays full after a put: more than one JOIN and one KeepAlive come due in it.
const FULL_MS: u64 = 5_000;
/// The datagrams a full socket is offered at most, by a put and by what the session owes its group in
/// the whole of [`FULL_MS`]: each kind of them finds the socket full once or twice, and a wait for its
/// room is asked instead after that.
const OFFERS: usize = 12;
/// The steps [`FULL_MS`] is read in at most: one for each time something is due, and as many again.
const STEPS: usize = 256;

/// The key of the subscriber the member declares.
const HEARD: &str = "demo/group/heard";
/// The host of the member met last.
const LATE_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 202));

/// A member of `sim` at `at` that keeps its group alive at `pace`, beside a port where it `listens`.
fn member(
    sim: &Sim,
    pace: KeepAlivePace,
    (at, id): (IpAddr, u8),
    listens: Option<SocketAddr>,
) -> EngineHold<MemberEngine> {
    open_member_under(
        sim,
        at,
        id,
        |config| {
            config.tx_queue = TxQueueConf {
                wait_before_drop_us: DROP_WAIT,
                wait_before_close_us: CLOSE_WAIT,
                no_progress_us: None,
                ..client_config().tx_queue
            };
            config.groups[0].profile.lease_ms = LEASE_MS;
            config.groups[0].profile.join_interval_ms = JOIN_MS;
            if let Some(at) = listens {
                config.lease_ms = 60_000;
                config.max_faces = 1;
                config.set_listen(vec![format!("tcp/{at}")]);
            }
        },
        |policy| {
            policy
                .select_group_join_rule(GroupJoinRule::Pico)
                .expect("a group that keeps itself alive between its JOINs");
            let _ = policy.select_keep_alive_pace(pace);
        },
    )
}

/// A member of `sim` that keeps its group alive at `pace` and holds a subscriber, a link beside its
/// group where it is `linked`, and another member it lists, the waits of both spending the world's
/// clock.
fn members(sim: &Sim, pace: KeepAlivePace, linked: bool) -> [EngineHold<MemberEngine>; 2] {
    let listens = SocketAddr::new(SESSION_HOST, 7447);
    let own = member(sim, pace, (SESSION_HOST, 0xa1), linked.then_some(listens));
    let mate = member(
        sim,
        pace,
        (IpAddr::V4(Ipv4Addr::new(192, 0, 2, 201)), 0xb2),
        None,
    );
    if linked {
        let dials = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        let peer = sim.tcp_stand_in_dialling(dials, listens, 0xc3, WhatAmI::Client);
        sim.reads_until(&own, "the link beside the group", || {
            peer.established() && own.faces_up() == 1
        });
    }
    {
        let _handed = [&own, &mate].map(|member| sim.beside(member));
        let listed = || [&own, &mate].map(|member| member.group_member_zids().len());
        sim.turns_with_time(10, "the members to list each other", || listed() == [1, 1]);
        own.declare_entity_on_wire(
            HEARD,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| {})),
        )
        .expect("the member declares the subscriber");
        sim.turns_to_rest();
        sim.opening_passes(|| sim.turns_to_rest());
    }
    sim.spend_idle_waits();
    [own, mate]
}

/// Step `member` for `ms` of the world's clock, each step waiting for what is left of it: how many
/// steps it took, [`STEPS`] at most.
fn steps_for(sim: &Sim, member: &MemberEngine, ms: u64) -> usize {
    let clock = sim.clock();
    let until_us = clock.now_us() + ms * 1_000;
    for step in 0..STEPS {
        let left_us = until_us.saturating_sub(clock.now_us());
        if left_us == 0 {
            return step;
        }
        let most_ms = u32::try_from(left_us.div_ceil(1_000)).expect("a few seconds");
        SessionDrive::step_once(member, most_ms).expect("a session without its read task steps");
    }
    STEPS
}

fn lost(member: &MemberEngine) -> u64 {
    SessionApi::session_link_counts(member).messages_lost_this_life
}

/// How many of `datagrams` are JOINs.
fn joins(datagrams: &[Vec<u8>]) -> usize {
    let is_join =
        |datagram: &&Vec<u8>| datagram.first().map(|head| head & 0x1f) == Some(T_MID_JOIN);
    datagrams.iter().filter(is_join).count()
}

/// Whatever pace a member keeps its group alive at, and whatever a put on its full group was told, a
/// dropped one or one whose wait was spent, the session waits for the socket's room: the socket is
/// offered a number of datagrams that no time adds to, the session's reads wait, and no message is
/// counted lost but the put that was told so. Once the socket has room the member's JOIN leaves, one
/// of them and with no time passed. The CONTROLs are the put told, and that nothing left meanwhile.
/// Turned red by a step whose own JOIN or KeepAlive is offered the socket that is full yet
/// (`GroupTx::own_sends`), by a pass of the put's wait that offers it the put
/// (`Session::group_leg`), by a row due on its tick while it waits for room (`GroupPump::due_us`), or
/// by a read that waits for the group's input alone (`GroupFace::waits_apart_for_room`). Run under each
/// seed of `SEEDS`.
#[test]
fn a_full_group_is_waited_for_by_what_its_session_owes_it() {
    for pace in [KeepAlivePace::AfterLastSend, KeepAlivePace::Tick] {
        for (linked, congestion, told) in [
            (true, CongestionControl::Block, FanoutError::Expired),
            (true, CongestionControl::Drop, FanoutError::HeldConduit),
            (false, CongestionControl::Block, FanoutError::Expired),
            (false, CongestionControl::Drop, FanoutError::HeldConduit),
        ] {
            each_seed(|seed| {
                let of = format!("{pace:?}, {congestion:?}, linked {linked}, seed {seed:#x}");
                let sim = Sim::new(seed);
                let [own, mate] = members(&sim, pace, linked);
                let counted = lost(&own);
                let mut hears = group_reader();
                sim.fill_group(GROUP_AT);
                let (sent, _) = answer_with(&sim, &own, congestion);
                assert_eq!(sent, Err(told), "CONTROL: {of}");
                let steps = steps_for(&sim, &own, FULL_MS);
                let offered = sim.refused_of_group(GROUP_AT);
                let lost = lost(&own) - counted;
                let of = format!("{steps} steps, {offered} offers, {lost} lost, {of}");
                assert!(steps < STEPS, "the reads wait for nothing: {of}");
                assert!(offered <= OFFERS, "offered again and again: {of}");
                assert!(lost <= 1, "more than the put: {of}");
                steps_for(&sim, &own, FULL_MS);
                let later = sim.refused_of_group(GROUP_AT);
                assert_eq!(later, offered, "time adds to the offers: {of}");
                assert_eq!(read_all(&mut hears), Vec::<Vec<u8>>::new(), "CONTROL: {of}");

                sim.drain_group(GROUP_AT);
                let from_us = sim.clock().now_us();
                SessionDrive::step_once(&*own, 1_000).expect("the session steps");
                sim.rest(&own);
                assert_eq!(
                    sim.clock().now_us(),
                    from_us,
                    "the room ends the wait: {of}"
                );
                assert_eq!(joins(&read_all(&mut hears)), 1, "the JOIN owed, once: {of}");
                SessionDrive::close(&*mate);
                SessionDrive::close(&*own);
            });
        }
    }
}

/// A put that may have been let go of by the group's members goes behind the JOIN they wait for: where
/// the socket takes a datagram of the put's length and none of the JOIN's, the put is told there was no
/// room, once its wait is spent, rather than sent to members that would drop it and answered as sent;
/// a dropped one is counted, and one refused past its wait is its caller's. Once the socket has room the next put leaves right behind one JOIN. The CONTROLs
/// are the two lengths, and that the socket was offered the JOIN. Turned red by a send that offers its
/// message behind a JOIN the socket refused (`GroupTx::send_on_link`). Run under each seed of `SEEDS`.
#[test]
fn a_put_waits_behind_the_join_its_members_wait_for() {
    /// The bytes of the longest datagram the socket takes: the put's fits and the JOIN's does not.
    const FITS: usize = 12;
    for (congestion, told, drops) in [
        (CongestionControl::Block, FanoutError::Expired, 0),
        (CongestionControl::Drop, FanoutError::HeldConduit, 1),
    ] {
        each_seed(|seed| {
            let of = format!("{congestion:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let [own, mate] = members(&sim, KeepAlivePace::AfterLastSend, false);
            let put = || {
                own.publish_on_wire_all(
                    "k",
                    &WireKey::literal(),
                    &[7],
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(congestion),
                )
            };
            // No thread runs the member past its lease.
            sim.clock().advance_ms(2 * LEASE_MS);
            let counted = lost(&own);
            let mut hears = group_reader();
            sim.fill_group_refusing(GROUP_AT, FITS, u64::MAX);
            let from_us = sim.clock().now_us();
            let sent = put();
            let of = format!("{of}, {} us", sim.clock().now_us() - from_us);
            let of = format!("{of}, {} offers", sim.refused_of_group(GROUP_AT));
            let of = format!(
                "{of}, {} lost, {:?}",
                lost(&own) - counted,
                read_all(&mut hears)
            );
            assert_eq!(sent, Err(told), "{of}");
            assert_eq!(lost(&own) - counted, drops, "{of}");
            assert_ne!(sim.refused_of_group(GROUP_AT), 0, "CONTROL: {of}");
            assert_eq!(read_all(&mut hears), Vec::<Vec<u8>>::new(), "{of}");

            sim.drain_group(GROUP_AT);
            assert!(put().is_ok(), "a group that has room takes it: {of}");
            let heard = read_all(&mut hears);
            assert_eq!(heard.len(), 2, "the JOIN and the put: {of}");
            assert_eq!(joins(&heard[..1]), 1, "the JOIN ahead: {of}");
            let [join, value] = [0, 1].map(|at| heard[at].len());
            assert!(
                value <= FITS && FITS < join,
                "CONTROL: {value}, {join}, {of}"
            );
            SessionDrive::close(&*mate);
            SessionDrive::close(&*own);
        });
    }
}

/// While its group is full a member lets go of another it heard nothing of for a lease, at that lease
/// and not once the socket has room. The CONTROL is that it lists the other half a lease before. Turned
/// red by a wait for the room that leaves the lease out of the row's due. Run under each seed of
/// `SEEDS`.
#[test]
fn a_full_group_holds_no_lease_of_its_members_open() {
    for pace in [KeepAlivePace::AfterLastSend, KeepAlivePace::Tick] {
        each_seed(|seed| {
            let of = format!("{pace:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let [own, mate] = members(&sim, pace, true);
            sim.fill_group(GROUP_AT);
            steps_for(&sim, &own, LEASE_MS / 2);
            assert_eq!(own.group_member_zids().len(), 1, "CONTROL: {of}");
            let steps = steps_for(&sim, &own, LEASE_MS / 2 + JOIN_MS);
            assert!(steps < STEPS, "the reads wait for nothing: {of}");
            assert_eq!(own.group_member_zids().len(), 0, "{of}");
            SessionDrive::close(&*mate);
            SessionDrive::close(&*own);
        });
    }
}

/// A member met while the socket is full is owed a JOIN and the answers to what it asks, and none of
/// them is offered the full socket again and again, by the reads beside a put that waits for its room
/// or after it: the datagrams it refused are a number no time adds to, and none of them is a message
/// lost but the put told so. Its room come, the JOIN leaves first, one of them, and the member hears of
/// the subscriber behind it. The CONTROLs are that the member is listed, and what the put is told.
/// Turned red by a send that wakes the read for a JOIN the socket refused while the read waits for its
/// room (`GroupTx::arm_for_room`), by a step that says the answers owed meanwhile
/// (`Session::pay_group`), or by a pass of the put that offers the JOIN ahead of itself
/// (`Session::group_leg`). Run under each seed of `SEEDS`.
#[test]
fn a_member_met_beside_a_full_group_is_told_once_its_room_comes() {
    for pace in [KeepAlivePace::AfterLastSend, KeepAlivePace::Tick] {
        for (congestion, told) in [
            (CongestionControl::Block, FanoutError::Expired),
            (CongestionControl::Drop, FanoutError::HeldConduit),
        ] {
            each_seed(|seed| {
                let of = format!("{pace:?}, {congestion:?}, seed {seed:#x}");
                let sim = Sim::new(seed);
                let [own, mate] = members(&sim, pace, true);
                let late = member(&sim, pace, (LATE_HOST, 0xc4), None);
                let counted = lost(&own);
                let mut hears = group_reader();
                sim.fill_group_refusing(GROUP_AT, 0, u64::MAX);
                let late_steps = sim.beside(&late);
                steps_for(&sim, &own, 100);
                assert_eq!(own.group_member_zids().len(), 2, "CONTROL: {of}");
                {
                    let beside = own.clone();
                    let _steps = sim.beside_stepping(
                        &own,
                        std::rc::Rc::new(move || {
                            #[cfg(wz_own_lease_tests)]
                            let _ = beside.own_lease_turn();
                            let _ = beside.read_as_its_own(0);
                        }),
                    );
                    let (sent, _) = answer_with(&sim, &own, congestion);
                    assert_eq!(sent, Err(told), "CONTROL: {of}");
                }
                let steps = steps_for(&sim, &own, FULL_MS);
                let offered = sim.refused_of_group(GROUP_AT);
                let lost = lost(&own) - counted;
                let of = format!("{steps} steps, {offered} offers, {lost} lost, {of}");
                assert!(steps < STEPS, "the reads wait for nothing: {of}");
                assert!(offered <= OFFERS, "offered again and again: {of}");
                assert!(lost <= 1, "more than the put: {of}");
                steps_for(&sim, &own, FULL_MS);
                let later = sim.refused_of_group(GROUP_AT);
                assert_eq!(later, offered, "time adds to the offers: {of}");

                drop(late_steps);
                let _ = read_all(&mut hears);
                sim.drain_group(GROUP_AT);
                SessionDrive::step_once(&*own, 1_000).expect("the session steps");
                sim.rest(&own);
                let mut heard = read_all(&mut hears);
                assert_eq!(joins(&heard), 1, "the JOIN owed, once: {of}");
                assert_eq!(joins(&heard[..1]), 1, "ahead of the rest: {of}");
                steps_for(&sim, &own, JOIN_MS / 2);
                heard.extend(read_all(&mut hears));
                let says_key = |datagram: &Vec<u8>| {
                    (datagram.windows(HEARD.len())).any(|bytes| bytes == HEARD.as_bytes())
                };
                assert!(heard.iter().any(says_key), "the subscriber told: {of}");
                SessionDrive::close(&*late);
                SessionDrive::close(&*mate);
                SessionDrive::close(&*own);
            });
        }
    }
}
