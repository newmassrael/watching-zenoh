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
const OFFERS: usize = 8;
/// The steps [`FULL_MS`] is read in at most: one for each time something is due, and as many again.
const STEPS: usize = 256;

/// A member of `sim` that keeps its group alive at `pace` and holds a subscriber, and another it
/// lists, the waits of both spending the world's clock.
fn members(sim: &Sim, pace: KeepAlivePace, linked: bool) -> [EngineHold<MemberEngine>; 2] {
    let listens = SocketAddr::new(SESSION_HOST, 7447);
    let member = |at, id| {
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
                if at == SESSION_HOST && linked {
                    config.lease_ms = 60_000;
                    config.max_faces = 1;
                    config.set_listen(vec![format!("tcp/{listens}")]);
                }
            },
            |policy| {
                policy
                    .select_group_join_rule(GroupJoinRule::Pico)
                    .expect("a group that keeps itself alive between its JOINs");
                let _ = policy.select_keep_alive_pace(pace);
            },
        )
    };
    let own = member(SESSION_HOST, 0xa1);
    let mate = member(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 201)), 0xb2);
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
            "demo/group/heard",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| {})),
        )
        .expect("the member declares the subscriber");
        sim.turns_to_rest();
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
/// Turned red by a KeepAlive refused whose next due is a time past (`drive::end_group_tick`), by a row
/// whose refused JOIN is due again at the next step (`GroupPump::due_us`), by a wait for the group's
/// input alone (`GroupFace::waits`), or by a frame of the session's own counted as messages lost. Run
/// under each seed of `SEEDS`.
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
                let refused = sim.refused_of_group(GROUP_AT);
                let steps = steps_for(&sim, &own, FULL_MS);
                let offered = sim.refused_of_group(GROUP_AT) - refused;
                let lost = lost(&own) - counted;
                let of = format!("{steps} steps, {offered} offers, {lost} lost, {of}");
                assert!(steps < STEPS, "the reads wait for nothing: {of}");
                assert!(offered <= OFFERS, "offered again and again: {of}");
                assert!(lost <= 1, "more than the put: {of}");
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
