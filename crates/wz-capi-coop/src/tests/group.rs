// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions that join one multicast group over a transport the program supplies, and nothing
//! else: no link, no socket. The program's stack here is an in-memory group: each member's
//! datagram is handed to every other member with the address the sender is known by, as a group
//! socket hands it in. The members learn each other only from the JOINs their sessions beacon, a
//! put crosses the group, and a session that closes tells the group it leaves and lets its stack
//! leave the group.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{
    BatchStep, FanoutError, FilterPlane, PeerLists, SessionDrive, SubscriberSink, WireKey,
};
use wz_host_test_support::stall::until;
use wz_runtime_coop::group_transport::UDP_GROUP_DATAGRAM;
use wz_runtime_posix::host;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::group_said::subscribe;
use super::group_stack::{
    member_config, open_member, profile, source, Engine, Network, Turns, WorldMember, GROUP,
};
use super::sim::{each_seed, OPENING_MS};
use super::DoorPut;
use crate::tests::{app_links, AppLinks};
#[cfg(any(
    feature = "listen",
    all(feature = "multicast-send-hold", feature = "tx-fragment-credit")
))]
use crate::CoopConfig;
use crate::EngineHold;
use crate::{OpenError, Session};

/// [`GROUP`]'s address on `port`: a group of the session's beside [`GROUP`] on a port of its
/// own, which a session over this stack, which tells no group's datagrams apart, may join. Only a
/// build that joins a group beside its links joins two.
#[cfg(feature = "multicast-beside-unicast")]
fn group_on(port: u16) -> String {
    format!("udp/239.7.7.7:{port}#iface=lan7")
}

/// A pico group that sends nothing between its JOINs keeps itself alive with a KeepAlive at the
/// end of each keep-alive tick it was quiet in, a third of its lease, and a zenoh group sends its
/// JOINs alone. CONTROL: each sent its first JOIN and no other while the test waited. Turned red
/// by a group step that ends no keep-alive tick (`GroupStep::alive_tick`), a step's own sends that
/// leave the tick's end out (`RowSends::write_own`), or a wait that is not woken at the tick's end
/// (`GroupStep::sends_due_ms`). Run under each seed of `SEEDS`, every member stepped by the test's
/// turns.
#[test]
fn a_quiet_pico_group_keeps_alive_between_its_joins_and_a_zenoh_group_does_not() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        use wz_session_core::multicast_params::GroupJoinRule;
        use wz_session_core::policy::SessionPolicy;
        use wz_session_core::wire_const::T_MID_KEEP_ALIVE;

        // The group's rule is its snapshot's, and a rule the build's domain leaves out opens no group.
        let quiet = |member: u8, join_rule: GroupJoinRule| {
            let mut policy = SessionPolicy::defaults();
            policy.select_group_join_rule(join_rule).ok()?;
            let network = Arc::new(Network::default());
            let mut config = member_config(member, GROUP);
            config.groups[0].profile.lease_ms = 1_500;
            config.groups[0].profile.join_interval_ms = 600_000;
            let engine = turns
                .open_under(&network, member, config, policy)
                .expect("the member joins");
            turns.for_ms(OPENING_MS);
            assert_eq!(network.beacons_of(member), OPENING_JOINS, "CONTROL");
            Some((network, engine))
        };
        let keep_alives = |network: &Network, member: u8| {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(from, datagram)| {
                    *from == member && datagram.as_slice() == [T_MID_KEEP_ALIVE]
                })
                .count()
        };
        let pico = quiet(1, GroupJoinRule::Pico);
        let zenoh = quiet(2, GroupJoinRule::Zenoh);
        if let Some((pico_network, _)) = &pico {
            let before = keep_alives(pico_network, 1);
            turns.until("two KeepAlives of the quiet pico group", || {
                keep_alives(pico_network, 1) >= before + 2
            });
            assert_eq!(
                pico_network.beacons_of(1),
                OPENING_JOINS,
                "CONTROL: the JOINs of the open alone"
            );
        }
        if let Some((zenoh_network, _)) = &zenoh {
            // Two of the ticks it would have kept.
            turns.for_ms(1_000);
            assert_eq!(
                keep_alives(zenoh_network, 2),
                0,
                "a zenoh group keeps no tick"
            );
            assert_eq!(
                zenoh_network.beacons_of(2),
                OPENING_JOINS,
                "CONTROL: the JOINs of the open alone"
            );
        }
        assert!(
            pico.is_some() || zenoh.is_some(),
            "the build's domain holds a rule"
        );
        for (_, engine) in pico.iter().chain(zenoh.iter()) {
            SessionDrive::close(&**engine);
        }
    });
}

/// A member heard behind a callback longer than its lease is a member still: the datagrams a step
/// reads behind the callback are stamped when they are read, so the step after, with nothing of the
/// member to read, finds its lease running from then. The member itself is not stepped meanwhile.
/// CONTROL: it is let go of a lease later. Turned red by a step that stamps each of its datagrams
/// with the time it began at (`GroupWalk::read_one`).
#[cfg(wz_keeps_between)]
#[test]
fn a_member_heard_behind_a_long_callback_stays_a_member() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let (first, second) =
            two_world_members(&turns, &network, |member| member_config(member, GROUP));
        members_know_each_other(&turns, &first, &second);
        let past_ms = profile().lease_ms + 2_000;
        let heard = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (into, clock) = (Arc::clone(&heard), turns.clock());
        second
            .declare_entity_on_wire(
                "demo/group/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if into.fetch_add(1, Ordering::SeqCst) == 0 {
                            clock.advance_ms(past_ms);
                        }
                    }),
                ),
            )
            .expect("a session with ids left declares");
        turns.for_ms(100);
        for value in [b"one", b"two"] {
            world_put(&first, "demo/group/a", value);
        }
        let step = || SessionDrive::step_once(&*second, 0).expect("an open session steps");
        while heard.load(Ordering::SeqCst) < 2 {
            step();
        }
        for _ in 0..3 {
            step();
        }
        assert_eq!(
            second.group_member_zids(),
            [vec![1u8; 4]],
            "the member was heard after the callback (seed {seed:#x})"
        );
        turns.clock().advance_ms(past_ms);
        for _ in 0..3 {
            step();
        }
        assert!(
            second.group_member_zids().is_empty(),
            "CONTROL: the silent member is let go of"
        );
    });
}

/// Two members learn each other from their JOINs alone, each by its zid, as a member of the group
/// and not a peer of a link; a put crosses the group; a close tells the group the member leaves,
/// which the other hears before any lease runs out, and lets its stack leave the group. CONTROL:
/// each session asked its stack to join the group and dialled nothing. Turned red by a member
/// listed off a link's peer, a put the group does not carry, or a close that leaves the group
/// unsaid. Run under each seed of `SEEDS`, both members stepped by the test's turns.
#[test]
fn two_members_learn_each_other_by_their_joins_and_a_put_crosses_the_group() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let (first, second) =
            two_world_members(&turns, &network, |member| member_config(member, GROUP));
        assert_eq!(
            network.joined.lock().unwrap().len(),
            2,
            "CONTROL: each session asked its stack to join the group, and dialled nothing"
        );
        members_know_each_other(&turns, &first, &second);
        assert!(first.peer_identities().is_empty() && second.peer_identities().is_empty());

        let heard = subscribe(&second, "demo/group/**");
        world_put(&first, "demo/group/a", b"over-the-group");
        turns.until("the second member to hear the put", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|payload| payload == b"over-the-group")
        });

        SessionDrive::close(&*second);
        assert_eq!(
            network.leaves.load(Ordering::SeqCst),
            1,
            "the closed session's stack left the group"
        );
        // Well inside the lease of ten seconds: the first hears the Close.
        turns.for_ms(100);
        assert!(
            first.group_member_zids().is_empty(),
            "the first member lost the second by its Close"
        );
        SessionDrive::close(&*first);
        assert_eq!(network.leaves.load(Ordering::SeqCst), 2);
    });
}

/// A close lets go of every link of the session's table of faces: the group's link goes with its
/// group, which its owner lets go of (its stack leaves the group), and no place of the table holds
/// a link or a dial after, as the close's let-go of each face leaves none (`links_held`).
/// CONTROL: the members learned each other, so the group stood and left nothing before the close.
/// Turned red by a close that leaves a place holding a link, or a group whose stack it does not
/// let leave. Run under each seed of `SEEDS`, both members stepped by the test's turns.
#[test]
fn a_close_leaves_no_link_in_the_table_and_its_group_left() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let (first, second) =
            two_world_members(&turns, &network, |member| member_config(member, GROUP));
        members_know_each_other(&turns, &first, &second);
        assert_eq!(
            network.leaves.load(Ordering::SeqCst),
            0,
            "CONTROL: no stack left the group before the close"
        );
        SessionDrive::close(&*first);
        assert_eq!(first.links_held(), 0, "the closed session holds no link");
        assert_eq!(network.leaves.load(Ordering::SeqCst), 1);
        SessionDrive::close(&*second);
        assert_eq!(second.links_held(), 0);
        assert_eq!(network.leaves.load(Ordering::SeqCst), 2);
    });
}

/// A member let go of with no close asked leaves its group once: its last holder closes the
/// session, and the engine's drop after it ends nothing a second time. CONTROL: the group stood
/// until then. Turned red by a last holder that drops the engine unclosed
/// (`RetiresFirst::retire_children`), or by a drop that leaves the group again.
#[test]
fn a_member_let_go_of_unclosed_leaves_its_group_once() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    assert_eq!(
        network.leaves.load(Ordering::SeqCst),
        0,
        "CONTROL: the group stands while the session is held"
    );
    drop(member);
    assert_eq!(network.leaves.load(Ordering::SeqCst), 1);
    assert!(network.joined.lock().unwrap().is_empty());
}

/// A close that finds the reader's seat taken leaves the group to that reader; where the reader
/// stands up with no step of the group made, the group goes once, at the latest with the engine.
/// The reader's sitting is one turn of the test's own thread. CONTROL: the close left the group.
/// Turned red by a group let go of twice, or by the engine's drop letting go of the rows before the
/// group (`Session::let_groups_go`), whose session writes its due in one of them.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn a_group_its_close_could_not_leave_goes_with_the_engine() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let left_by_the_close = member.sit_as_reader(|| {
        SessionDrive::close(&*member);
        network.leaves.load(Ordering::SeqCst)
    });
    assert_eq!(
        left_by_the_close, 0,
        "CONTROL: the close found the seat taken and left the group to the reader"
    );
    drop(member);
    assert_eq!(network.leaves.load(Ordering::SeqCst), 1);
    assert!(network.joined.lock().unwrap().is_empty());
}

/// A put longer than the group's batch crosses the group as a chain of fragments, which the other
/// member reassembles and hears whole, before the put that follows it. The put writes the chain in
/// one call, which may be more than the other member's link queues before it is read, so that
/// member's stack keeps what the link refuses and hands it in once told the link was read down.
/// CONTROL: the put after the chain is heard. Turned red by a chain the other member drops, or hands
/// out in part, or by a link that refused a datagram and never says it was read down. Run under each
/// seed of `SEEDS`, every member stepped by the test's turns.
#[test]
fn a_put_longer_than_the_batch_crosses_the_group_whole() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        /// A payload whose put is a chain of fragments, which the second's reassembly holds.
        const CHAIN: [u8; 3_000] = [0x63; 3_000];
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, member_config(2, GROUP))
            .expect("the second joins");
        members_know_each_other(&turns, &first, &second);
        let heard = subscribe(&second, "demo/group/**");
        network.keeps.store(true, Ordering::SeqCst);

        world_put(&first, "demo/group/chain", &CHAIN);
        world_put(&first, "demo/group/small", b"after-the-chain");
        turns.until(
            "CONTROL: the second to hear the put after the chain",
            || {
                heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|payload| payload == b"after-the-chain")
            },
        );
        assert!(
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|payload| *payload == CHAIN),
            "the second heard the whole chain"
        );
        assert!(
            network.kept.lock().unwrap().is_empty(),
            "all its stack kept was handed in"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A lost group the stack does not join again at once is joined again at its row's due: once the
/// look at the group's life hears the refusal, the row holds the time of the next join, which a
/// read's wait reads as it reads every face's (`Session::rows_due_us`). CONTROL: the group waits
/// to be joined again. Turned red by a join again whose time lies in the row's life alone, the row
/// due at no time (`Session::look` not arming the life's wake). Run under each seed of `SEEDS`,
/// every member stepped by the test's turns.
#[test]
fn a_lost_group_is_joined_again_at_its_rows_due() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let config = member_config(1, GROUP).under(crate::tests::rejoined_after(60_000));
        let member = turns.open(&network, 1, config).expect("the member joins");
        turns.until("the beacon of the open", || network.beacons_of(1) >= 1);
        network.cut_off(1);
        turns.until("the lost group to wait to be joined again", || {
            member
                .group_row_and_rejoin_due_us()
                .is_some_and(|(_, rejoin)| rejoin.is_some())
        });
        let (row, rejoin) = member
            .group_row_and_rejoin_due_us()
            .expect("the group's row");
        let rejoin = rejoin.expect("CONTROL: the group waits to be joined again");
        assert!(
            row.abs_diff(rejoin) <= 1_000,
            "the row's due is the join again: the row's {row} us, the join again's {rejoin} us"
        );
        SessionDrive::close(&*member);
    });
}

/// The JOINs a session says as it opens: the first, and those close behind it.
const OPENING_JOINS: usize = 1 + wz_session_core::multicast_dispatch::JOINS_BEGUN as usize;

/// A JOIN asked of the session between two beacons is sent at once, and the cadence goes on from
/// it: a member whose beacon is due every minute sends those of its opening, none more while
/// nothing asks, and one when the session is asked for it. A session that closed asks no
/// group. Run under each seed of `SEEDS`, every member stepped by the test's turns.
#[test]
fn a_join_asked_between_two_beacons_is_sent_at_once() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
        let member = turns.open(&network, 1, config).expect("the member joins");
        turns.for_ms(OPENING_MS);
        assert_eq!(network.beacons_of(1), OPENING_JOINS);
        turns.for_ms(300);
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS,
            "no beacon is due within a minute"
        );

        assert_eq!(
            member.send_join_on_groups(),
            Ok(1),
            "the one group is asked"
        );
        turns.turn();
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS + 1,
            "the JOIN asked for left at the next step"
        );
        turns.for_ms(300);
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS + 1,
            "and the cadence runs from it"
        );

        SessionDrive::close(&*member);
        assert_eq!(
            member.send_join_on_groups(),
            Err(wz_capi_port::Refusal::Closed),
            "a closed session asks no group, and says why"
        );
    });
}

/// A KeepAlive a program sends its session's links reaches the group it joined too, in the call and with
/// no step of the session, as zenoh-pico's `zp_send_keep_alive` writes one on its multicast transport. A
/// session that closed sends none, and says so. The CONTROLs are that none left ahead of the call and that
/// no JOIN left for it. Turned red by a send that walks the links alone (`Session::send_keep_alive`), or by
/// one left to a step. Run under each seed of `SEEDS`.
#[test]
fn a_keep_alive_a_program_sends_reaches_its_group_in_the_call() {
    use wz_session_core::wire_const::T_MID_KEEP_ALIVE;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
        let member = turns.open(&network, 1, config).expect("the member joins");
        turns.for_ms(OPENING_MS);
        let kept = || {
            let datagrams = network.datagrams.lock().unwrap();
            (datagrams.iter())
                .filter(|(_, datagram)| datagram.as_slice() == [T_MID_KEEP_ALIVE])
                .count()
        };
        assert_eq!(kept(), 0, "CONTROL: none is due yet");
        for sent in 1..=2 {
            assert_eq!(SessionDrive::send_keep_alive(&*member), Ok(()));
            assert_eq!(kept(), sent, "one for each call");
        }
        assert_eq!(network.beacons_of(1), OPENING_JOINS, "CONTROL: no JOIN");

        SessionDrive::close(&*member);
        assert!(SessionDrive::send_keep_alive(&*member).is_err());
        assert_eq!(kept(), 2, "none from a closed session");
    });
}

/// The open returns once each group it joins has sent its first JOIN, as zenoh-pico's open of a
/// group writes its JOIN before it returns: a group joined as it is asked, and one the stack
/// refuses first and joins at the open's next try, have each sent it as the open returns, with no
/// read of the session after. The CONTROL is a stack that refuses for longer than the open's
/// retry, which fails the open by the group's row. Turned red by an open that returns with a
/// group's join still to be tried again (`Groups::groups_open`), or joined with its first JOIN
/// left to a later read (`Session::group_turn`).
#[test]
fn an_open_returns_once_its_groups_first_join_left() {
    use wz_session_core::link_life::OpenRetry;
    let config = |retry_ms| {
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
        config.persistence.listen = OpenRetry::For { ms: retry_ms };
        config
    };
    for refusals in [0, 1] {
        let network = Arc::new(Network::default());
        network.refusals.store(refusals, Ordering::SeqCst);
        let member = open_member(&network, 1, config(10_000)).expect("the member joins");
        assert_eq!(network.joins_of(1), 1, "{refusals}: the stack joined once");
        assert_eq!(
            network.refusals.load(Ordering::SeqCst),
            0,
            "CONTROL: {refusals}: each refusal was met"
        );
        assert_eq!(
            network.beacons_of(1),
            1,
            "{refusals}: the first JOIN left before the open returned"
        );
        SessionDrive::close(&*member);
    }
    let network = Arc::new(Network::default());
    network.refusals.store(usize::MAX, Ordering::SeqCst);
    match open_member(&network, 1, config(150)) {
        Err(OpenError::Group(why)) => {
            assert_eq!(why.endpoint, crate::EndpointAt::Group(0), "{why}");
        }
        Err(other) => panic!("CONTROL: refused as {other:?}"),
        Ok(_) => panic!("CONTROL: opened"),
    }
}

#[test]
fn a_group_the_stack_does_not_join_fails_the_open_by_name() {
    let network = Arc::new(Network::default());
    // A datagram listen names no group, and is refused before the stack is asked; a group the
    // stack refuses to join is refused when it answers.
    for endpoint in ["udp/192.0.2.9:7447", "udp/239.9.9.9:7447#iface=lan9"] {
        match open_member(&network, 1, member_config(1, endpoint)) {
            Err(OpenError::Group(why)) => {
                assert_eq!(why.endpoint, crate::EndpointAt::Group(0), "{why}");
                assert_eq!(
                    member_config(1, endpoint).endpoint_text(why.endpoint),
                    endpoint,
                    "the group's text is read from its row of the config"
                );
            }
            Err(other) => panic!("{endpoint}: refused as {other:?}"),
            Ok(_) => panic!("{endpoint}: opened"),
        }
    }
    assert!(
        network.joined.lock().unwrap().is_empty(),
        "no member joined a group"
    );
}

/// A group the stack does not join is judged as a port the open could not listen on, in a session
/// the library drives as in one the program drives: where the open requires it (the default) it
/// fails the open by its row, and where it does not, beside a group the stack joins, the open goes
/// on without it. The CONTROL is the other group, joined and beaconed on. Turned red by a refusal
/// that fails the open whatever the persistence (`LinkPlan::rest_unreached` not asked for a
/// group). Run under each seed of `SEEDS`, every member stepped by the test's turns.
#[cfg(feature = "multicast-beside-unicast")]
#[test]
fn a_group_the_stack_does_not_join_is_passed_over_where_the_open_goes_on_without_it() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        // On a port of its own: a group on [`GROUP`]'s port is refused before the stack is asked.
        let refused = "udp/239.9.9.9:7449#iface=lan9";
        let config = |listen_required| {
            let mut config = member_config(1, GROUP);
            let mut other = config.groups[0].clone();
            other.endpoint = refused.to_owned();
            config.groups.push(other);
            config.persistence.listen_required = listen_required;
            config
        };
        let network = Arc::new(Network::default());
        match turns.open(&network, 1, config(true)) {
            Err(OpenError::Group(why)) => {
                assert_eq!(why.endpoint, crate::EndpointAt::Group(1), "{why}");
            }
            Err(other) => panic!("refused as {other:?}"),
            Ok(_) => panic!("opened"),
        }

        let network = Arc::new(Network::default());
        let member = turns
            .open(&network, 1, config(false))
            .expect("the open goes on without it");
        assert_eq!(network.joins_of(1), 1, "CONTROL: the group the stack joins");
        turns.until("the beacon of the open", || network.beacons_of(1) == 1);
        SessionDrive::close(&*member);
    });
}

/// An endpoint that names no group a session joins is refused by the reading of it, by its
/// reason, before the stack is asked: no multicast address, an extra group of the other family. The CONTROL is [`GROUP`], which is joined. Turned red by a
/// join that asks the stack before it reads the endpoint, or reads it under another reason.
#[test]
fn a_group_endpoint_read_as_no_group_is_refused_by_its_reason() {
    use crate::Refusal;
    use wz_session_core::group_locator::GroupLocatorError;

    let network = Arc::new(Network::default());
    for (endpoint, why) in [
        (
            "udp/192.0.2.9:7447#iface=lan7",
            GroupLocatorError::NotAGroup,
        ),
        (
            "udp/239.7.7.7:7447#iface=lan7;join=ff02::1",
            GroupLocatorError::BadValue("join"),
        ),
    ] {
        match open_member(&network, 1, member_config(1, endpoint)) {
            Err(OpenError::Group(refused)) => {
                assert_eq!(refused.why, Refusal::GroupEndpoint(why), "{endpoint}")
            }
            Err(other) => panic!("{endpoint}: refused as {other:?}"),
            Ok(_) => panic!("{endpoint}: opened"),
        }
    }
    assert!(
        network.joins.lock().unwrap().is_empty(),
        "the stack was not asked"
    );
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("CONTROL: the group");
    assert_eq!(network.joins_of(1), 1, "the stack was asked once");
    SessionDrive::close(&*member);
}

/// [`GROUP`] with a key every rule reads after it, `len` bytes in all. A group's socket is opened
/// with no `tout`.
fn padded(len: usize) -> String {
    format!("{GROUP};tout={}", "1".repeat(len - GROUP.len() - 6))
}

/// A group whose endpoint is one byte past `MAX_GROUP_ENDPOINT_LEN` is refused by that name before
/// the stack is asked to join it: a member's link is reported by the endpoint in a row of that
/// length, and this engine holds no row on the heap. The CONTROL is an endpoint of the bound, which
/// is joined. Turned red by a join that asks the stack before it reads the endpoint.
#[test]
fn a_group_endpoint_past_its_row_is_refused_before_the_stack_is_asked() {
    use crate::Refusal;
    use wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN;
    use wz_session_core::group_locator::GroupLocatorError;

    let network = Arc::new(Network::default());
    let past = padded(MAX_GROUP_ENDPOINT_LEN + 1);
    assert_eq!(past.len(), MAX_GROUP_ENDPOINT_LEN + 1);
    match open_member(&network, 1, member_config(1, &past)) {
        Err(OpenError::Group(why)) => assert_eq!(
            why.why,
            Refusal::GroupEndpoint(GroupLocatorError::TooLong),
            "{why}"
        ),
        Err(other) => panic!("refused as {other:?}"),
        Ok(_) => panic!("opened"),
    }
    assert!(
        network.joins.lock().unwrap().is_empty(),
        "the stack was not asked"
    );

    let at_bound = padded(MAX_GROUP_ENDPOINT_LEN);
    assert_eq!(at_bound.len(), MAX_GROUP_ENDPOINT_LEN);
    let member =
        open_member(&network, 1, member_config(1, &at_bound)).expect("an endpoint of the bound");
    assert_eq!(network.joins_of(1), 1, "the stack was asked once");
    SessionDrive::close(&*member);
}

/// Walking the faces of a session whose group was joined by the longest endpoint it takes
/// allocates nothing: the other member's row is written in place and counts the endpoint the group
/// holds, whole. Turned red by a walk that builds a member's snapshot, which allocates, or a row
/// that copies the group's endpoint past its bound. Run under each seed of `SEEDS`, every member
/// stepped by the test's turns.
#[cfg(feature = "connectivity")]
#[test]
fn walking_a_groups_members_a_row_at_a_time_allocates_nothing() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        use wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN;

        let network = Arc::new(Network::default());
        let endpoint = padded(MAX_GROUP_ENDPOINT_LEN);
        let first = turns
            .open(&network, 1, member_config(1, &endpoint))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, member_config(2, &endpoint))
            .expect("the second joins");
        members_know_each_other(&turns, &first, &second);

        let mut rows = 0;
        let allocations = super::redial_heap::counted(|| {
            while let Some(row) = wz_capi_port::SessionApi::face_link_at(&*first, rows) {
                core::hint::black_box(&row);
                rows += 1;
            }
        });
        assert_eq!(rows, 1, "the other member, one link");
        assert_eq!(allocations, 0, "the walk allocates nothing");
        let (row, texts) =
            wz_capi_port::SessionApi::face_link_at(&*first, 0).expect("the member's row");
        assert_eq!(row.group_endpoint(&texts), Some(endpoint.as_str()));
        assert!(row.is_multicast);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A member of a group reports the messages its group's link lost in the join's life, a count the
/// session keeps (the test's network loses none), and no frames, which the group's link counts for
/// no member, nor a count over every life, as no face of its own holds the group's joins; the
/// session counts the group's link once beside the walk of its rows. Turned red by a member read
/// as the port's unstated facts, or an engine that answers the port's provided counts, which keep
/// none, or a member that reports its group's join as a face's every life. Run under each seed of
/// `SEEDS`, both members stepped by the test's turns.
#[cfg(feature = "link-facts")]
#[test]
fn lost_messages_of_a_group_member_are_its_group_links() {
    use wz_capi_port::{LinkRole, SessionApi};

    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let (first, second) =
            two_world_members(&turns, &network, |member| member_config(member, GROUP));
        members_know_each_other(&turns, &first, &second);

        let (row, _, facts) = SessionApi::face_link_facts_at(&*first, 0).expect("the member's row");
        assert!(row.is_multicast, "CONTROL: the row is the member's");
        assert_eq!(facts.role, LinkRole::Group);
        assert_eq!(
            facts.frames_lost_this_life, None,
            "no member's frames are counted"
        );
        assert_eq!(
            facts.messages_lost_this_life,
            Some(0),
            "the group's link's count, kept and nothing lost"
        );
        assert_eq!(
            facts.messages_lost_every_life, None,
            "no member's count over every life"
        );
        assert_eq!(
            SessionApi::session_link_counts(&*first),
            wz_capi_port::SessionLinkCounts::default(),
            "the group's link is no unicast link, and lost none"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
        assert_eq!(
            SessionApi::session_link_counts(&*first),
            wz_capi_port::SessionLinkCounts::default(),
            "a closed session counts nothing"
        );
    });
}

/// A session told to join a group past its task cells is refused for want of a task cell, as its
/// spawn would be, whether a face set is left for the group or not: `max_faces` of none leaves
/// none past the groups the cells hold, one leaves a set and the spawn refuses. The CONTROL is the
/// session told to join as many groups as the cells hold, which opens.
#[cfg(feature = "multicast-beside-unicast")]
#[test]
fn a_group_past_the_task_cells_is_refused_for_want_of_a_task() {
    use wz_runtime_core::error::SpawnRefusal;
    use wz_session_core::caps::MAX_TASKS;

    let network = Arc::new(Network::default());
    let told = |groups: usize, max_faces: usize| {
        let mut config = member_config(1, GROUP);
        let join = config.groups[0].clone();
        // Each on a port of its own, as this stack tells no group's datagrams apart.
        config.groups = (0..groups)
            .map(|at| {
                let mut on_its_port = join.clone();
                on_its_port.endpoint = group_on(7447 + u16::try_from(at).expect("a port"));
                on_its_port
            })
            .collect();
        config.max_faces = max_faces;
        config
    };
    let held = open_member(&network, 1, told(MAX_TASKS, 0)).expect("CONTROL: the cells hold them");
    SessionDrive::close(&*held);
    for max_faces in [0, 1] {
        assert_eq!(
            open_member(&network, 2, told(MAX_TASKS + 1, max_faces)).err(),
            Some(OpenError::NoTask(SpawnRefusal::NoTaskCell)),
            "max_faces {max_faces}"
        );
    }
}

/// A group on the port of an earlier group of the session, over the program's transport, which
/// tells no group's datagrams apart, refuses the open by the later group's row before the program
/// is asked to join any: the program's stack would hand each group's link the other's datagrams.
/// So it does where the open requires none of its listen locators and tries them behind itself,
/// and nothing is waited for, as the earlier group holds the port for as long as the session is
/// open. Port 0, which asks for a port of its own, is never shared. The CONTROL is the same groups
/// each on a port of its own, which the session joins. Turned red by a pair the open does not
/// judge (`Groups::shares_a_port`), one that names another row, one judged by what the open
/// requires, or one the open waits out its retry for.
#[cfg(feature = "multicast-beside-unicast")]
#[test]
fn a_group_on_an_earlier_groups_port_is_refused_where_the_links_tell_them_apart_by_nothing() {
    use crate::{EndpointAt, Refusal};
    use wz_session_core::link_life::OpenRetry;
    use wz_session_core::transport_refusal::LinkOpenError;

    let with = |second: &str, third: &str| {
        let mut config = member_config(1, GROUP);
        for endpoint in [second, third] {
            let mut other = config.groups[0].clone();
            other.endpoint = endpoint.to_owned();
            config.groups.push(other);
        }
        config.persistence.listen_required = true;
        config
    };
    let required = wz_session_core::policy::SessionPolicy::defaults();
    #[cfg(feature = "listen-in-background")]
    let opens = {
        let mut behind = required;
        behind
            .select_listen_in_background(wz_session_core::policy::ListenInBackground::On)
            .expect("a build carrying listen-in-background admits it");
        [(true, required), (false, behind)]
    };
    #[cfg(not(feature = "listen-in-background"))]
    let opens = [(true, required)];
    // [`GROUP`] under another endpoint, by a key every rule reads, written the same again, and
    // another group on its port.
    let beside = GROUP.replacen("udp/239.7.7.7:", "udp/239.7.7.8:", 1);
    assert_ne!(beside, GROUP);
    for shares in [format!("{GROUP};tout=2"), GROUP.to_owned(), beside] {
        for (listen_required, policy) in &opens {
            let network = Arc::new(Network::default());
            let mut retried = with(&group_on(7448), &shares);
            retried.persistence.listen = OpenRetry::For { ms: 10_000 };
            retried.persistence.listen_required = *listen_required;
            let turns = Turns::new(0x5eed_9207);
            let started = turns.now_us();
            match turns.open_under(&network, 1, retried, *policy) {
                Err(OpenError::Group(refused)) => {
                    assert_eq!(refused.endpoint, EndpointAt::Group(2), "{refused}");
                    assert_eq!(refused.why, Refusal::Link(LinkOpenError::GroupPortShared));
                }
                Err(other) => panic!("{shares}: refused as {other:?}"),
                Ok(_) => panic!("{shares}: opened, required {listen_required}"),
            }
            assert_eq!(
                turns.now_us(),
                started,
                "the open waited for no try of its listen again"
            );
            assert_eq!(network.joins_of(1), 0, "{shares}: no group was joined");
        }
    }
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, with(&group_on(7448), &group_on(0)))
        .expect("CONTROL: each on a port of its own, and port 0");
    assert_eq!(network.joins_of(1), 3, "CONTROL: the stack joined each");
    SessionDrive::close(&*member);
}

/// A group whose endpoint names none, and one the program's transport joins no group for (it names
/// no interface), are left out of a session that goes on without them, each told in the log by its
/// text and why, once, and joined at no later turn; the group beside them stands. Turned red by a
/// group passed over untold, one tried again behind the open, or a session ended for one.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "listen-in-background",
    feature = "push"
))]
#[test]
fn a_group_no_try_joins_is_told_once_and_left_out() {
    use super::warnings;
    use wz_session_core::link_life::OpenRetry;
    use wz_session_core::policy::{ListenInBackground, SessionPolicy};

    let (none, unnamed) = ("udp/10.7.7.7:7449#iface=lan7", "udp/239.7.7.7:7450");
    let mut config = member_config(1, GROUP);
    for endpoint in [none, unnamed] {
        let mut other = config.groups[0].clone();
        other.endpoint = endpoint.to_owned();
        config.groups.push(other);
    }
    config.persistence.listen_required = false;
    config.persistence.listen = OpenRetry::Endless;
    let mut policy = SessionPolicy::defaults();
    policy
        .select_listen_in_background(ListenInBackground::On)
        .expect("a build carrying listen-in-background admits it");
    let told_of_groups = || {
        let mut told = warnings::take();
        told.retain(|line| line.starts_with("group "));
        told
    };
    warnings::keep();
    drop(warnings::take());
    let network = Arc::new(Network::default());
    let turns = Turns::new(0x5eed_9208);
    let member = turns
        .open_under(&network, 1, config, policy)
        .expect("the session goes on without them");
    let line = |endpoint: &str, why: &str| {
        format!("group {endpoint}: the session does not join it: {why}; not tried again")
    };
    let mut told = told_of_groups();
    told.sort();
    assert_eq!(
        told,
        [line(none, "not_a_group"), line(unnamed, "link_unsupported")]
    );
    turns.for_ms(10_000);
    assert_eq!(told_of_groups(), Vec::<String>::new(), "told once");
    assert_eq!(network.joins_of(1), 1, "the group beside them stands");
    #[cfg(feature = "call-cause")]
    for (row, tries, up) in [(0, 1, true), (1, 1, false), (2, 1, false)] {
        use wz_session_core::link::LinkCauseKind;
        let slot = wz_session_core::link_restriction::LinkSlot::group(row).expect("a slot");
        let facts = member
            .endpoint_facts(slot)
            .expect("the session is open")
            .expect("a group of the config's");
        assert_eq!((facts.tries, facts.up), (tries, up), "group {row}");
        if !up {
            assert_eq!(facts.cause.kind, LinkCauseKind::Endpoint, "group {row}");
        }
    }
    SessionDrive::close(&*member);
}

/// Put `payload` on `keyexpr` from `engine`, for its peers alone.
fn put(engine: &Engine, keyexpr: &str, payload: &[u8]) {
    offer(engine, keyexpr, payload).expect("a put the group carries");
}

/// Put `payload` on `keyexpr` from `engine`, whose read task runs, for its peers alone, once it is
/// sent ([`sent_beside_the_reads`]).
fn put_beside_the_reads(engine: &Engine, keyexpr: &str, payload: &[u8]) {
    sent_beside_the_reads(|| offer(engine, keyexpr, payload));
}

/// One put of `payload` on `keyexpr` from `engine`, for its peers alone, and what it came to.
fn offer(engine: &Engine, keyexpr: &str, payload: &[u8]) -> Result<usize, FanoutError> {
    engine.publish_on_wire_all(
        keyexpr,
        &WireKey::literal(),
        payload,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
}

/// Make `put`, a droppable put of a member whose read task runs, until it is sent: one that finds
/// the group's conduit held by a step of the task, which sends the member's beacon and its answers
/// to the group, is dropped and told so
/// (`group_congested::under_the_pico_profile_a_put_behind_a_held_group_session_is_told`), and its
/// caller puts again, as zenoh-pico's does after its put failed.
fn sent_beside_the_reads(mut put: impl FnMut() -> Result<usize, FanoutError>) {
    until("the put to be sent", || match put() {
        Ok(_) => true,
        Err(FanoutError::HeldConduit) => false,
        Err(other) => panic!("a put the group carries: {other:?}"),
    });
}

/// What a member sends on the group is counted in its transport counters as its stack takes it:
/// each datagram's bytes, its beacon and the put's frame a transport message each; and the put,
/// one network message of the user space's puts by its payload, as it enters the group's queue. No
/// read task runs, so everything is written on this thread, and the stack's record and the
/// counters are read at one point.
#[cfg(all(feature = "transport-stats", feature = "query"))]
#[test]
fn what_a_member_sends_on_the_group_is_counted_in_its_transport_stats() {
    use wz_session_core::stats::{DirectionReport, StatMedium, StatMessage, StatSpace};
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let before = member.transport_stats().tx;
    put(&member, "demo/group/sent", b"counted");
    let sent: Vec<Vec<u8>> = network
        .datagrams
        .lock()
        .unwrap()
        .iter()
        .filter(|(from, _)| *from == 1)
        .map(|(_, datagram)| datagram.clone())
        .collect();
    assert!(
        sent.iter()
            .any(|datagram| datagram.windows(7).any(|at| at == b"counted")),
        "CONTROL: the put left on the group"
    );
    let counted = member.transport_stats().tx;
    assert_eq!(
        counted.bytes,
        sent.iter().map(Vec::len).sum::<usize>(),
        "each datagram's bytes"
    );
    assert_eq!(counted.t_msgs, sent.len(), "a transport message each");
    assert_eq!(
        counted.n_msgs_on(StatMedium::Net),
        before.n_msgs_on(StatMedium::Net) + 1,
        "the put, one network message"
    );
    let puts = |report: &DirectionReport| report.payload_of(StatMessage::Put, StatSpace::User);
    assert_eq!(
        (puts(&counted).msgs, puts(&counted).pl_bytes),
        (
            puts(&before).msgs + 1,
            puts(&before).pl_bytes + b"counted".len()
        ),
        "counted by its class"
    );
    SessionDrive::close(&*member);
}

/// A member whose stack loses its group link lets the group go, and joins it again a redial period
/// later with a session of its own: the stack is asked to join a second time, the members learn
/// each other again by their JOINs, and a put crosses the group again. A member that redials
/// nothing would not join again, so the session here redials every 100 ms. Run under each seed of
/// `SEEDS`, every member stepped by the test's turns.
#[test]
fn a_member_whose_group_link_is_lost_joins_the_group_again() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let redialling =
            |member: u8| member_config(member, GROUP).under(crate::tests::rejoined_after(100));
        let first = turns
            .open(&network, 1, redialling(1))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, redialling(2))
            .expect("the second joins");
        members_know_each_other(&turns, &first, &second);
        assert_eq!(network.joins_of(2), 1);

        network.cut(2);
        turns.until(
            "the second member's stack to be asked to join again",
            || network.joins_of(2) == 2,
        );
        members_know_each_other(&turns, &first, &second);
        let heard = subscribe(&second, "demo/group/**");
        world_put(&first, "demo/group/b", b"after-the-loss");
        turns.until("a put to cross the group joined again", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|payload| payload == b"after-the-loss")
        });
        assert_eq!(network.joins_of(2), 2, "joined again once, and only once");
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A put on a group whose link was lost answers the loss (`FanoutError::LinkLost`) until the group
/// is joined again: on a member waiting a minute to join it again, and on one whose wait outlasts
/// the test, as zenoh-pico's put answers a send its multicast link failed. The CONTROL is each
/// member's put before the loss, which the group takes. Turned red by a group whose session ended
/// passed over by the put (`Session::group_row_held` skipping it, or `GroupTx::publish` answering
/// a lost link as sent), which tells a program its puts leave while none does. Run under each seed
/// of `SEEDS`, every member stepped by the test's turns.
#[test]
fn a_put_on_a_group_whose_link_was_lost_answers_the_loss() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let config = |member: u8, rejoin_ms: usize| {
            member_config(member, GROUP).under(crate::tests::rejoined_after(rejoin_ms))
        };
        let waiting = turns
            .open(&network, 1, config(1, 60_000))
            .expect("the first joins");
        let passing = turns
            .open(&network, 2, config(2, u32::MAX as usize))
            .expect("the second joins");
        members_know_each_other(&turns, &waiting, &passing);
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        let put = |member: &EngineHold<WorldMember>| {
            member.publish_on_wire_all("demo/group/lost", &WireKey::literal(), b"v", &remote)
        };
        assert!(put(&waiting).is_ok(), "CONTROL: the first's group takes it");
        assert!(
            put(&passing).is_ok(),
            "CONTROL: the second's group takes it"
        );

        network.cut_off(1);
        network.cut_off(2);
        turns.until("the first's put to answer its lost link", || {
            put(&waiting) == Err(wz_capi_port::FanoutError::LinkLost)
        });
        turns.until("the second's put to answer its lost link", || {
            put(&passing) == Err(wz_capi_port::FanoutError::LinkLost)
        });
        assert_eq!(network.joins_of(1), 1, "the first waits on its redial");
        assert_eq!(
            put(&waiting),
            Err(wz_capi_port::FanoutError::LinkLost),
            "told on every put until joined again"
        );
        SessionDrive::close(&*passing);
        SessionDrive::close(&*waiting);
    });
}

/// A put on a session whose one group was lost is answered as its `send-without-link` says: sent
/// under `accept`, and handed to the session's own subscriber, and the loss under `refuse`, handed
/// to nobody. The put that meets the loss, before any step has read it, is answered as those once the
/// steps let go of the group are. CONTROL: under either the put before the loss is sent on the group,
/// and none after it is. Turned red by a group that tells its loss whatever the session states, on
/// the link that was lost (`GroupTx::publish`) or on the row that keeps none
/// (`Session::lost_group`). Run under each seed of `SEEDS`.
#[test]
fn a_put_on_a_lost_group_is_answered_as_the_session_states() {
    use wz_session_core::policy::SendWithoutLink;

    /// The puts after the loss, a turn after each.
    const AFTER: usize = 4;

    for (unsent, told) in [
        (SendWithoutLink::Accept, Ok(())),
        (SendWithoutLink::Refuse, Err(FanoutError::LinkLost)),
    ] {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(1, GROUP);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_send_without_link(unsent)
                .expect("the test build's domain holds every value");
            #[cfg(feature = "local-subscriber")]
            policy
                .select_local_subscriber(wz_session_core::policy::LocalSubscriber::On)
                .expect("a build carrying local-subscriber admits it on");
            let member = turns
                .open_under(&network, 1, config, policy)
                .expect("the member joins");
            #[cfg(feature = "local-subscriber")]
            let heard = subscribe(&member, "demo/group/**");
            turns.until("the group to be up", || network.beacons_of(1) > 0);
            let sent = || network.datagrams.lock().unwrap().len();
            let put = || {
                let put = PublishOptions::put();
                member
                    .publish_on_wire_all("demo/group/lost", &WireKey::literal(), b"v", &put)
                    .map(|_| ())
            };
            let before = sent();
            assert_eq!(put(), Ok(()), "CONTROL: {unsent:?}");
            assert_eq!(sent(), before + 1, "CONTROL: the group took the put");
            network.cut_off(1);
            let at_the_cut = sent();
            for turn in 0..AFTER {
                assert_eq!(put(), told, "{unsent:?}, after {turn} turns");
                turns.turn();
            }
            assert_eq!(sent(), at_the_cut, "CONTROL: nothing left");
            #[cfg(feature = "local-subscriber")]
            assert_eq!(
                heard.lock().unwrap().len(),
                1 + if told.is_ok() { AFTER } else { 0 },
                "{unsent:?}: the session's own subscriber"
            );
            SessionDrive::close(&*member);
        });
    }
}

/// A put made once a lost group is joined again and before the new join's first JOIN leaves, which a
/// full stack holds back, is answered as one on the lost group is: as sent under `accept` and as the
/// loss under `refuse`. The put behind the JOIN is sent. CONTROL: nothing leaves until the stack has
/// room. Turned red by a group joined again that answers as one never joined
/// (`GroupTx::publish`), whose put is told as sent and counted nowhere. Run under each seed of
/// `SEEDS`.
#[test]
fn a_put_before_the_first_join_of_a_group_joined_again_is_answered_as_a_lost_groups() {
    use wz_session_core::policy::SendWithoutLink;

    /// The puts of the join whose JOIN is held back, a turn after each.
    const AFTER: usize = 4;

    for (unsent, told) in [
        (SendWithoutLink::Accept, Ok(())),
        (SendWithoutLink::Refuse, Err(FanoutError::LinkLost)),
    ] {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(1, GROUP).under(crate::tests::rejoined_after(100));
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_send_without_link(unsent)
                .expect("the test build's domain holds every value");
            let member = turns
                .open_under(&network, 1, config, policy)
                .expect("the member joins");
            turns.until("the group to be up", || network.beacons_of(1) > 0);
            let sent = || network.datagrams.lock().unwrap().len();
            let put = || {
                let put = PublishOptions::put().with_locality(Locality::Remote);
                member
                    .publish_on_wire_all("demo/group/again", &WireKey::literal(), b"v", &put)
                    .map(|_| ())
            };
            assert_eq!(put(), Ok(()), "CONTROL: {unsent:?}");
            network.full.lock().unwrap().push(1);
            network.cut(1);
            let at_the_cut = sent();
            turns.until("the group to be joined again", || network.joins_of(1) > 1);
            for turn in 0..AFTER {
                assert_eq!(put(), told, "{unsent:?}, after {turn} turns");
                turns.turn();
            }
            assert_eq!(network.joins_of(1), 2, "CONTROL: in the one join");
            assert_eq!(sent(), at_the_cut, "CONTROL: nothing left");
            let beacons = network.beacons_of(1);
            network.full.lock().unwrap().clear();
            network.writable(1);
            turns.until("the JOIN to leave", || network.beacons_of(1) > beacons);
            let before = sent();
            assert_eq!(put(), Ok(()), "{unsent:?}: behind the JOIN");
            assert!(sent() > before, "{unsent:?}: the group took the put");
            SessionDrive::close(&*member);
        });
    }
}

/// A read that sleeps beside a group whose send socket has ended.
#[cfg(all(
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "std",
    feature = "threads"
))]
mod ended_send_socket {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::super::sim::{Sim, SESSION_HOST};
    use super::super::world_group::{open_member_under, MemberEngine, GROUP_AT};
    use super::*;
    use wz_runtime_coop::ClockSource as _;

    /// A member of the world's group whose next send of its own is a minute away, its first JOIN
    /// sent.
    fn quiet_member(sim: &Sim) -> EngineHold<MemberEngine> {
        let member = open_member_under(
            sim,
            SESSION_HOST,
            1,
            |config| {
                config.groups[0].profile.lease_ms = 180_000;
                config.groups[0].profile.join_interval_ms = 60_000;
                config.idle_wait_ms = 5_000;
            },
            |_| {},
        );
        sim.turns_to_rest();
        assert!(sim.sent_to_group(GROUP_AT) > 0, "CONTROL: the JOIN left");
        assert_eq!(sim.joins_of_group(GROUP_AT), 1, "CONTROL: joined once");
        member
    }

    /// A put that meets the end of its group's send socket wakes the read that waits, which ends
    /// the group and joins it again with no time passed, the first try after a loss being made at
    /// once: nothing comes in by a socket that only sends, so no wait would say so. The put is made
    /// inside the read's first wait at rest (`Sim::read_task_at_each_rest`). The CONTROL is that the put answers the loss. Turned red by
    /// a send that finds its group's link lost and leaves the row as it was
    /// (`GroupTx::arm_if_lost`), whose reader sleeps to the group's next JOIN or KeepAlive. Run
    /// under each seed of `SEEDS`.
    #[test]
    fn a_put_that_meets_the_end_of_its_groups_socket_wakes_the_read_that_waits() {
        each_seed(|seed| {
            let sim = Rc::new(Sim::new(seed));
            let member = quiet_member(&sim);
            sim.lose_writes_to(GROUP_AT);
            let found = Rc::new(Cell::new(None));
            let (putting, net, clock, out) =
                (member.clone(), sim.clone(), sim.clock(), found.clone());
            let mut put_us = 0;
            sim.read_task_at_each_rest(&member, move |rest| {
                if rest == 0 {
                    put_us = clock.now_us();
                    assert_eq!(
                        putting.publish_on_wire_all(
                            "demo/group/ended",
                            &WireKey::literal(),
                            b"v",
                            &PublishOptions::put().with_locality(Locality::Remote),
                        ),
                        Err(wz_capi_port::FanoutError::LinkLost),
                        "CONTROL: the put met the end of the group's socket"
                    );
                    return true;
                }
                // The next rest: of the same wait where the put did not end it.
                out.set(Some((
                    net.joins_of_group(GROUP_AT),
                    clock.now_us() - put_us,
                )));
                false
            });
            assert_eq!(
                found.get(),
                Some((2, 0)),
                "the group's joins by the read's next rest, and how long after the put it came \
                 (seed {seed:#x})"
            );
        });
    }
}

/// A group's endpoint is read once, at the open, into the plan its row holds, and every join of it
/// is opened from that plan: the session's config counts the group and names none, and the row's
/// plan holds the endpoint as written, a member joined again is joined by the stack with the
/// endpoint as written (the stack refuses any other), and its member's link is reported by that
/// endpoint. Turned red by a join again opened from another reading than the row's plan, by an
/// open that leaves the row's plan without the endpoint's text, or by a report read from another
/// copy. Run under each seed of `SEEDS`, every member stepped by the test's turns.
#[test]
fn a_group_is_joined_again_from_the_plan_its_open_read() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let redialling =
            |member: u8| member_config(member, GROUP).under(crate::tests::rejoined_after(100));
        let first = turns
            .open(&network, 1, redialling(1))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, redialling(2))
            .expect("the second joins");
        assert_eq!(
            second.group_endpoints(),
            vec![String::from(GROUP)],
            "the row's plan is the one copy of the endpoint, as written"
        );
        members_know_each_other(&turns, &first, &second);
        assert_eq!(network.joins_of(2), 1, "CONTROL: joined once at the open");

        network.cut(2);
        turns.until("the second member's stack to be joined again", || {
            network.joins_of(2) == 2
        });
        members_know_each_other(&turns, &first, &second);
        #[cfg(feature = "connectivity")]
        {
            let reported: Vec<Option<String>> = wz_capi_port::SessionApi::face_snapshots(&*second)
                .iter()
                .flat_map(|face| face.links.iter())
                .map(|link| {
                    link.group
                        .as_ref()
                        .map(|group| String::from(group.endpoint.as_str()))
                })
                .collect();
            assert!(
                !reported.is_empty()
                    && reported.iter().all(|group| group.as_deref() == Some(GROUP)),
                "each member's link is reported by the endpoint as written: {reported:?}"
            );
        }
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A put on an empty key is refused on the groups as a face's leg refuses it, whatever face
/// the session has up: here none. The CONTROL is the put on a key, which the group takes. Turned
/// red by a put on the groups that sends a key the session's tables name nothing by
/// (`Session::put_on_faces` without its refusal of an empty key).
#[test]
fn a_put_on_an_empty_key_is_refused_on_the_groups_leg() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    assert!(
        member
            .publish_on_wire_all("demo/group/a", &WireKey::literal(), b"keyed", &remote)
            .is_ok(),
        "CONTROL: a key the group takes"
    );
    assert_eq!(
        member.publish_on_wire_all("", &WireKey::literal(), b"no-key", &remote),
        Err(wz_capi_port::FanoutError::ExceedsCapacity),
        "an empty key is refused on the groups"
    );
    SessionDrive::close(&*member);
}

/// A put of an encoding whose schema is past the protocol's `u8` length is refused on the groups,
/// whose writer refuses it as it writes it, and told to its caller. The CONTROL is the same put
/// with a schema of that length. Turned red by a put on a group that answers one its writer refused
/// as sent (`GroupTx::write_put`).
#[test]
fn a_put_past_a_fields_bound_is_refused_on_the_groups_leg() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let put_with = |schema: usize| {
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_encoding(wz_session_core::sample::EncodingHint {
                packed_id: 7,
                schema: Some(vec![b's'; schema]),
            });
        member.publish_on_wire_all("demo/group/a", &WireKey::literal(), b"value", &options)
    };
    assert!(put_with(255).is_ok(), "CONTROL: a schema the wire carries");
    assert_eq!(
        put_with(256),
        Err(wz_capi_port::FanoutError::ExceedsCapacity),
        "a schema past its bound is refused on the groups"
    );
    SessionDrive::close(&*member);
}

/// A put of a member that dials nothing, whose dial role's face rests from the open, tries no
/// face's send place: the face holds no link that is up, and the put goes to the group by the
/// groups alone. Turned red by a walk of the faces that tries a face at rest
/// (`Session::on_face_legs` without its look at the row's `FaceMarks::rests`).
#[cfg(wz_face_places)]
#[test]
fn a_members_put_tries_no_send_place_of_a_face_at_rest() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let tried = member.takes.place_tries.load(Ordering::Relaxed);
    put(&member, "demo/group/a", b"to-the-group");
    assert_eq!(
        member.takes.place_tries.load(Ordering::Relaxed),
        tried,
        "no face's send place was tried"
    );
    SessionDrive::close(&*member);
}

/// A member's put reaches its group through the group row's send place: the group's leg holds
/// that place, once for the one group, before it takes the session and sends. Turned red by a
/// leg that sends on the group with the row's place not held
/// (`Session::put_on_group_rows`, `Session::put_on_group_rows_held`), or a join whose
/// send part never reaches the row's place (`Session::make_groups`).
#[test]
fn a_put_on_a_group_holds_the_group_rows_send_place() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let held = member.takes.group_places_held.load(Ordering::Relaxed);
    put(&member, "demo/group/a", b"to-the-group");
    assert_eq!(
        member.takes.group_places_held.load(Ordering::Relaxed),
        held + 1,
        "the group's leg held its row's send place once"
    );
    SessionDrive::close(&*member);
}

/// A put on a group session is one write in every form: the session taken
/// once to decide it, the group's row's send place held once where the form holds one, no face's
/// send place tried where each face's leg is sent apart, and one datagram of the member's on the
/// group. The first put, the CONTROL, takes the group's first JOIN
/// out ahead of it. Turned red by a put that takes the session again after its decision, by a
/// group's leg written beside a face's leg (`Session::put_on_faces`), or by a face's place tried
/// on a session that holds no link (`Session::on_face_legs`).
#[test]
fn a_put_on_a_group_session_is_one_write() {
    use wz_session_core::wire_const::T_MID_JOIN;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    put(&member, "demo/group/first", b"control");
    let frames = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f != T_MID_JOIN)
            })
            .count()
    };
    let takes = member.takes.core.load(Ordering::SeqCst);
    let held = member.takes.group_places_held.load(Ordering::Relaxed);
    #[cfg(wz_face_places)]
    let tried = member.takes.place_tries.load(Ordering::Relaxed);
    let sent = frames();
    put(&member, "demo/group/a", b"one-write");
    assert_eq!(
        member.takes.core.load(Ordering::SeqCst),
        takes + 1,
        "the session was taken once"
    );
    assert_eq!(
        member.takes.group_places_held.load(Ordering::Relaxed),
        held + 1,
        "the group's row's send place was held once"
    );
    #[cfg(wz_face_places)]
    assert_eq!(
        member.takes.place_tries.load(Ordering::Relaxed),
        tried,
        "no face's send place was tried"
    );
    assert_eq!(
        frames(),
        sent + 1,
        "one datagram of the member's carries the put"
    );
    SessionDrive::close(&*member);
}

/// A put on a group session that hands its own subscribers what it puts reaches its own once,
/// inside the call, and the other member's once, over the group; a put on a key neither declared
/// reaches neither, though the group carries it too. CONTROL: a put for its peers alone reaches
/// the other member and not the session's own subscriber. Turned red by a put a group takes that
/// leaves the session's own subscribers out, one for its peers alone that they are handed, or a
/// member's put that fires its reader twice. Run under each seed of `SEEDS`, both members
/// stepped by the test's turns.
#[cfg(feature = "local-subscriber")]
#[test]
fn a_put_on_a_group_reaches_the_sessions_own_subscriber_and_the_groups_once_each() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let open = |member: u8| {
            let config = member_config(member, GROUP);
            let policy = crate::tests::delivering_locally(&config);
            turns
                .open_under(&network, member, config, policy)
                .expect("the member joins")
        };
        let (first, second) = (open(1), open(2));
        members_know_each_other(&turns, &first, &second);
        let own = subscribe(&first, "demo/group/**");
        let theirs = subscribe(&second, "demo/group/**");
        let put = |keyexpr: &str, payload: &[u8]| {
            first
                .publish_on_wire_all(
                    keyexpr,
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put(),
                )
                .expect("a put the group carries");
        };

        put("demo/group/a", b"both");
        assert_eq!(
            *own.lock().unwrap(),
            [b"both".to_vec()],
            "the session's own subscriber heard it inside the call"
        );
        put("demo/elsewhere/a", b"neither");
        world_put(&first, "demo/group/a", b"peers");
        turns.until("the other member to hear the last put", || {
            theirs
                .lock()
                .unwrap()
                .last()
                .is_some_and(|payload| payload == b"peers")
        });
        turns.for_ms(100);
        assert_eq!(
            *theirs.lock().unwrap(),
            [b"both".to_vec(), b"peers".to_vec()],
            "each put on the key once, and none off it"
        );
        assert_eq!(
            *own.lock().unwrap(),
            [b"both".to_vec()],
            "a put for the peers alone was not the session's own to hear"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A publisher's plain put on a group session is one write in every form:
/// answered `Sent` by the one take that decides it, with no `NotPlain` left to the general
/// publish, and carried by one datagram of the member's. The first put, the CONTROL, takes the
/// group's first JOIN out ahead of it. Turned red by a plain put a session that holds a group
/// answers `NotPlain` (`Session::decide_put`), or by one written on the group and again by a
/// second leg.
#[test]
fn a_plain_put_on_a_group_session_is_one_write() {
    use wz_capi_port::{FilterPlane, FilteredPut};
    use wz_session_core::wire_const::T_MID_JOIN;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let filter = member
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/group/plain",
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    assert_eq!(
        member.put_plain_filtered(filter, b"control", &params),
        FilteredPut::Sent(Ok(0)),
        "CONTROL: the first plain put is sent"
    );
    let frames = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f != T_MID_JOIN)
            })
            .count()
    };
    let takes = member.takes.core.load(Ordering::SeqCst);
    let sent = frames();
    assert_eq!(
        member.put_plain_filtered(filter, b"plain", &params),
        FilteredPut::Sent(Ok(0)),
        "the plain put is sent by its own leg, not left to the general publish"
    );
    assert_eq!(
        member.takes.core.load(Ordering::SeqCst),
        takes + 1,
        "the session was taken once"
    );
    assert_eq!(
        frames(),
        sent + 1,
        "one datagram of the member's carries the put"
    );
    SessionDrive::close(&*member);
}

/// A publisher's bare puts on a group session after the first are sent as the first one's take
/// named them for the groups, with nothing of the session taken: the first takes the session and
/// keeps its put, and each after it takes none and is carried by a datagram of its own. A way
/// stated again forgets what was kept as its hold lets the session go, so the next bare put takes
/// the session again. CONTROL: a put that brings its own facts takes the session at each put and
/// is never sent as kept. Turned red by a kept put sent under a take
/// (`Session::put_prepared_group`), by one kept past a hold that moved its way
/// (`HeldPuts::forget_all`), by one never kept (`Session::put_on_faces`), or by one asked for
/// after its filter's word is read, under the send lock as where each face's place is apart
/// (`Session::publish_kept`).
#[cfg(all(wz_prepared_puts, feature = "prepared-group-puts"))]
#[test]
fn a_bare_put_on_a_group_session_is_sent_as_its_take_prepared_it() {
    use wz_capi_port::FilteredPut;
    use wz_session_core::wire_const::T_MID_JOIN;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let filter = member
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/group/prepared",
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    assert_eq!(
        member.put_plain_filtered(filter, b"control", &params),
        FilteredPut::Sent(Ok(0)),
        "CONTROL: the first plain put is sent"
    );
    member.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            WireKey::literal().declared(),
        )),
    );
    let frames = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f != T_MID_JOIN)
            })
            .count()
    };
    let takes = || member.takes.core.load(Ordering::SeqCst);
    let prepared = || member.takes.prepared.load(Ordering::SeqCst);
    let bare_puts = |count: usize| {
        for _ in 0..count {
            assert_eq!(member.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
    };

    let ways = || member.takes.ways.load(Ordering::SeqCst);

    let (taken, ready, sent, read) = (takes(), prepared(), frames(), ways());
    bare_puts(4);
    assert_eq!(
        takes() - taken,
        1,
        "the first bare put takes the session and keeps its put"
    );
    assert_eq!(prepared() - ready, 3, "each put after it is sent as kept");
    assert_eq!(
        ways() - read,
        1,
        "a kept put is asked for before its filter's word"
    );
    assert_eq!(
        frames(),
        sent + 4,
        "a datagram of the member's carries each put"
    );

    // One that brings a body is sent as kept with it, a delete among them; one of several pieces
    // is its door's to join.
    {
        use wz_session_core::byte_run::{Rest, RunRef, RunWalk, WalkBytes};
        struct Piece;
        impl RunWalk for Piece {
            fn len(&self) -> usize {
                1
            }
            fn each(&self, mut f: WalkBytes<'_>) {
                f.call(b"w");
            }
        }
        let del = wz_session_core::publish_options::WriteBody {
            kind: wz_session_core::sample::SampleKind::Del,
            timestamp: None,
            encoding: None,
            source_info: None,
            attachment: None,
        };
        let facts = crate::tests::bare_facts();
        let (taken, sent) = (takes(), frames());
        assert_eq!(
            member.publish_kept_own(
                filter,
                &RunRef::EMPTY,
                facts,
                &crate::tests::brings(&del).kept()
            ),
            Some(Ok(0))
        );
        assert_eq!(frames(), sent + 1, "the delete leaves in a datagram");
        let rest = Rest::walked(&Piece);
        let two = RunRef::along(b"v", &rest).expect("a put's run lends its rest");
        assert_eq!(
            member.publish_kept_own(
                filter,
                &two,
                facts,
                &wz_session_core::publish_options::WriteOwn::NONE
            ),
            None
        );
        let laid = wz_session_core::publish_options::KeptOwn {
            body: Some(wz_session_core::publish_options::KeptBody::Laid(&[1])),
            ..wz_session_core::publish_options::KeptOwn::NONE
        };
        assert_eq!(
            member.publish_kept_own(filter, &b"v".into(), facts, &laid),
            None,
            "a group's rows are made of a body's fields"
        );
        assert_eq!((takes(), frames()), (taken, sent + 1), "and nothing sent");
    }

    member.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            WireKey::literal().declared(),
        )),
    );
    let (taken, ready) = (takes(), prepared());
    bare_puts(2);
    assert_eq!(
        takes() - taken,
        1,
        "a way stated again is kept again under a take"
    );
    assert_eq!(
        prepared() - ready,
        1,
        "and the put after it is sent as kept"
    );

    let (taken, ready) = (takes(), prepared());
    for _ in 0..2 {
        assert_eq!(
            member.put_plain_filtered(filter, b"v", &params),
            FilteredPut::Sent(Ok(0))
        );
    }
    assert_eq!(
        takes() - taken,
        2,
        "CONTROL: a put that brings its facts takes the session at each put"
    );
    assert_eq!(prepared(), ready, "and is never sent as kept");
    SessionDrive::close(&*member);
}

/// A put kept for the groups stands for the session's life, as a face's does: once a close begins
/// (`Session::mark_closing`) a bare put reads no kept put, and once the session is closed none
/// does and no datagram carries it. CONTROL: before, the kept put is sent. Turned red by a kept
/// put read on a session whose close began or that is closed (`Session::put_prepared_group`).
#[cfg(all(wz_prepared_puts, feature = "prepared-group-puts"))]
#[test]
fn a_put_kept_for_the_groups_stands_only_until_the_sessions_close_begins() {
    use wz_capi_port::FilteredPut;
    use wz_session_core::wire_const::T_MID_JOIN;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let filter = member
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/group/closing",
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    member.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            WireKey::literal().declared(),
        )),
    );
    let frames = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f != T_MID_JOIN)
            })
            .count()
    };
    let prepared = || member.takes.prepared.load(Ordering::SeqCst);
    let bare = || member.put_bare(filter, b"v");

    let ready = prepared();
    assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
    assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
    assert_eq!(prepared() - ready, 1, "CONTROL: the kept put is sent");

    member.mark_closing();
    let ready = prepared();
    let _ = bare();
    assert_eq!(prepared(), ready, "a put once the close began reads none");

    SessionDrive::close(&*member);
    let (ready, sent) = (prepared(), frames());
    let _ = bare();
    assert_eq!(prepared(), ready, "nor once the session closed");
    assert_eq!(frames(), sent, "and no datagram carries the put");
}

/// Where the build keeps no put for the groups (`prepared-group-puts` off), each bare put on a group
/// session takes the session, none is kept, and each is sent to the group all the same. CONTROL: the
/// first plain put is sent. Turned red by a take that keeps a put the build has no use for
/// (`Session::keep_group_put`), or one sent as kept in such a build (`Session::put_prepared_group`).
#[cfg(all(wz_prepared_puts, not(feature = "prepared-group-puts")))]
#[test]
fn a_bare_put_on_a_group_session_takes_the_session_where_the_build_keeps_none() {
    use wz_capi_port::FilteredPut;
    use wz_session_core::wire_const::T_MID_JOIN;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let filter = member
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/group/unkept",
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    assert_eq!(
        member.put_plain_filtered(filter, b"control", &params),
        FilteredPut::Sent(Ok(0)),
        "CONTROL: the first plain put is sent"
    );
    member.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            WireKey::literal().declared(),
        )),
    );
    let frames = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f != T_MID_JOIN)
            })
            .count()
    };
    let (taken, ready, sent) = (
        member.takes.core.load(Ordering::SeqCst),
        member.takes.prepared.load(Ordering::SeqCst),
        frames(),
    );
    for _ in 0..3 {
        assert_eq!(member.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
    }
    assert_eq!(
        member.takes.core.load(Ordering::SeqCst) - taken,
        3,
        "each bare put takes the session"
    );
    assert_eq!(
        member.takes.prepared.load(Ordering::SeqCst),
        ready,
        "and none is sent as kept"
    );
    assert!(!member.prepared_stands(filter), "no put is kept");
    assert_eq!(
        frames(),
        sent + 3,
        "a datagram of the member's carries each put"
    );
    SessionDrive::close(&*member);
}

/// A put kept for the groups is forgotten by each write it stands on as the hold that wrote lets
/// go, and the next bare put takes the session: a subscriber of the session's own, and a
/// member's declaration or retraction that moves a filter's verdict, its own filter's or
/// another's, as every verdict published forgets every kept put. A member that joins or leaves
/// leaves it kept: its key, its way and the groups it goes to are the session's alone. So does
/// another write filter declared
/// (`a_put_kept_for_the_groups_stands_through_another_filters_declaration`). Each
/// member is stepped by its read task. Turned red by a write that moves none of the inputs the
/// let-go compares (`VerdictInputs`), by a let-go that leaves the put kept after one
/// (`Declarations::write_verdicts_at`), or by a member's join or leave that forgets it; and by a
/// droppable put dropped at a hold of the group's place the session made itself
/// (`Session::leg_place_of`).
#[cfg(all(wz_prepared_puts, feature = "prepared-group-puts", feature = "std"))]
#[test]
fn a_put_kept_for_the_groups_is_forgotten_by_each_write_it_stands_on() {
    use wz_capi_port::{FilteredPut, FilteredWrite};
    use wz_session_core::qos::CongestionControl;

    let network = Arc::new(Network::default());
    let first = open_member(&network, 1, member_config(1, GROUP)).expect("the first joins");
    let second = open_member(&network, 2, member_config(2, GROUP)).expect("the second joins");
    SessionDrive::start_read_task(&*first).expect("the first's read task starts");
    SessionDrive::start_read_task(&*second).expect("the second's read task starts");
    until_members_know_each_other(&first, &second);
    let subscriber = |member: &Engine, key: &str| {
        member
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares")
            .id
    };
    let write_filter = |key: &str| {
        first
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    };
    let filter = write_filter("demo/group/x");
    // A filter a member's declaration elsewhere opens.
    let elsewhere = write_filter("other/group/x");
    let wanted = std::cell::Cell::new(Some(subscriber(&second, "demo/group/**")));
    let wanted_elsewhere = std::cell::Cell::new(None);
    until("the announcement to open the first's filter", || {
        !first.write_filter_active(filter)
    });
    // The puts wait for the send lock, which a step of the first's read task holds as it beacons:
    // one that may be dropped is dropped behind it.
    let params = PublishOptions::put()
        .with_congestion_control(CongestionControl::Block)
        .plain_put_params()
        .expect("a plain put");
    let facts = crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
        &params,
    ));
    let bare = || FilteredWrite::Bare(facts, wz_session_core::publish_options::WriteOwn::NONE);
    assert_eq!(
        first.put_plain_filtered(filter, b"control", &params),
        FilteredPut::Sent(Ok(0)),
        "CONTROL: the first plain put is sent"
    );
    first.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            WireKey::literal().declared(),
        )),
    );
    let prepared = || first.takes.prepared.load(Ordering::SeqCst);
    let bare_put = || first.put_as_door(filter, b"v", bare());
    let kept_now = |what: &str| {
        for _ in 0..3 {
            assert_eq!(bare_put(), FilteredPut::Sent(Ok(0)), "{what}");
        }
        assert!(
            first.prepared_stands(filter),
            "CONTROL: {what}: a put is kept before the write"
        );
    };
    let sent_as_kept = |what: &str| {
        let ready = prepared();
        assert_eq!(bare_put(), FilteredPut::Sent(Ok(0)), "{what}");
        prepared() - ready == 1
    };

    let forgetting: &[(&str, &dyn Fn())] = &[
        ("a subscriber of the session declared", &|| {
            let _ = subscriber(&first, "other/own/**");
        }),
        (
            "a member's declaration moved another filter's verdict",
            &|| {
                wanted_elsewhere.set(Some(subscriber(&second, "other/group/**")));
                until(
                    "the declaration elsewhere to open the first's filter",
                    || !first.write_filter_active(elsewhere),
                );
            },
        ),
        (
            "a member's retraction moved the put's own filter's verdict",
            &|| {
                second.undeclare_entity(wanted.take().expect("declared at the start"));
                until("the retraction to shut the first's filter", || {
                    first.write_filter_active(filter)
                });
            },
        ),
    ];
    for &(what, write) in forgetting {
        kept_now(what);
        write();
        assert!(
            !first.prepared_stands(filter),
            "{what}: the hold that wrote forgot the put as it let go"
        );
        assert!(
            !sent_as_kept(what),
            "{what}: the put after the write takes the session"
        );
    }

    // The read task's looks and steps hold the group's place, the more so where each declaration of
    // the session's own leaves a frame open that a step holds the place to send: no droppable put
    // of a run made behind those holds is dropped.
    for made in 0..64 {
        if made % 4 == 0 {
            let _ = subscriber(&first, &format!("other/run/{made}/**"));
        }
        assert_eq!(
            bare_put(),
            FilteredPut::Sent(Ok(0)),
            "put {made} of a run behind the session's own declarations"
        );
    }

    // A member that joins writes the groups' member table alone. It asks the others what they
    // declare, and what they say again of a filter's key is a write as any: none is left to say.
    second.undeclare_entity(wanted_elsewhere.take().expect("declared above"));
    until(
        "the retraction elsewhere to shut the first's filter",
        || first.write_filter_active(elsewhere),
    );
    kept_now("a third member joined");
    let third = open_member(&network, 3, member_config(3, GROUP)).expect("the third joins");
    SessionDrive::start_read_task(&*third).expect("the third's read task starts");
    until("the first to list the third", || {
        first.group_member_zids().len() == 2
    });
    assert!(
        first.prepared_stands(filter),
        "a third member joined: the put stays kept"
    );
    assert!(
        sent_as_kept("a third member joined"),
        "a third member joined: the put after it is sent as kept"
    );

    // A member that leaves writes the groups' member table alone too.
    kept_now("the third member left");
    SessionDrive::close(&*third);
    until("the first to drop the third", || {
        first.group_member_zids().len() == 1
    });
    assert!(
        first.prepared_stands(filter),
        "the third member left: the put stays kept"
    );
    assert!(
        sent_as_kept("the third member left"),
        "the third member left: the put after it is sent as kept"
    );

    SessionDrive::close(&*second);
    SessionDrive::close(&*first);
}

/// A put kept for the groups stands where the session declares another write filter: each filter
/// judges the puts of its own publisher alone, so what the kept put was judged by did not move. The
/// publisher's next bare put is sent as kept and heard, and the new filter, judged for its own
/// publisher's first put, lets it go, as every put on a group.
/// zenoh-pico sends the kept put too, since each publisher reads a filter of its own
/// (`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`). Run under each
/// seed of `SEEDS`, every member stepped by the test's turns. Turned red by a filter's declaration that moves a count the kept
/// put is compared by (`VerdictInputs`).
#[cfg(all(wz_prepared_puts, feature = "prepared-group-puts", feature = "std"))]
#[test]
fn a_put_kept_for_the_groups_stands_through_another_filters_declaration() {
    use wz_capi_port::{FilteredPut, FilteredWrite};
    use wz_session_core::publish_options::{QosLevels, WriteOwn};

    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let (first, second) =
            two_world_members(&turns, &network, |number| member_config(number, GROUP));
        members_know_each_other(&turns, &first, &second);
        let heard = subscribe(&second, "demo/group/**");
        let write_filter = |key: &str| {
            first
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id
        };
        let filter = write_filter("demo/group/x");
        turns.until("the announcement to open the first's filter", || {
            !first.write_filter_active(filter)
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let levels = QosLevels::of_plain(&params);
        let bare = || FilteredWrite::Bare(crate::tests::facts_of(levels), WriteOwn::NONE);
        let put = |filter, body: &[u8]| first.put_as_door(filter, body, bare());
        first.keep_write_filter_plain(filter, Some((levels, WireKey::literal().declared())));
        assert_eq!(put(filter, b"kept"), FilteredPut::Sent(Ok(0)));
        assert!(
            first.prepared_stands(filter),
            "CONTROL: a put is kept before the declaration"
        );

        let other = write_filter("other/own/x");
        assert!(
            first.prepared_stands(filter),
            "another filter's declaration leaves the put kept"
        );
        let ready = first.takes.prepared.load(Ordering::SeqCst);
        assert_eq!(put(filter, b"after"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            first.takes.prepared.load(Ordering::SeqCst) - ready,
            1,
            "the put after it is sent as kept"
        );
        turns.until("the second to hear both puts", || {
            heard.lock().unwrap().len() == 2
        });
        assert_eq!(
            heard.lock().unwrap()[..],
            [b"kept".to_vec(), b"after".to_vec()]
        );
        assert_eq!(
            first.put_plain_filtered(other, b"unheard", &params),
            FilteredPut::Sent(Ok(0)),
            "the new filter lets its own publisher's put go"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A put to the groups that states levels of its own is sent as the publisher's bare put was kept,
/// with its own QoS on the wire, and leaves that put kept: the one after it carries the publisher's.
/// Run under each seed of `SEEDS`, every member stepped by the test's turns. Turned red by one sent
/// with the QoS that was kept (`Session::put_prepared_group`), or kept with its own
/// (`Session::keep_group_put`).
#[cfg(all(wz_prepared_puts, feature = "prepared-group-puts", feature = "std"))]
#[test]
fn a_bare_put_on_a_group_session_of_its_own_levels_is_sent_as_kept() {
    use wz_capi_port::{FilteredPut, FilteredWrite};
    use wz_session_core::publish_options::QosLevels;
    use wz_session_core::qos::Priority;
    use wz_session_core::sample::QosLevel;

    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let (first, second) =
            two_world_members(&turns, &network, |number| member_config(number, GROUP));
        members_know_each_other(&turns, &first, &second);
        let heard = Arc::new(wz_host_sync::Mutex::new(Vec::<QosLevel>::new()));
        let into = Arc::clone(&heard);
        second
            .declare_entity_on_wire(
                "demo/group/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().push(sample.qos.unwrap_or(QosLevel::DEFAULT));
                    }),
                ),
            )
            .expect("a session with ids left declares");
        let filter = first
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/group/x",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        turns.until("the announcement to open the first's filter", || {
            !first.write_filter_active(filter)
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let levels = QosLevels::of_plain(&params);
        let own = QosLevels {
            priority: Priority::from_wire(2),
            ..levels
        };
        let facts = crate::tests::facts_of(levels);
        let put = |own| {
            let own = wz_session_core::publish_options::WriteOwn::riding(
                wz_session_core::qos::OwnLevels::of(own),
            );
            assert_eq!(
                first.put_as_door(filter, b"v", FilteredWrite::Bare(facts, own)),
                FilteredPut::Sent(Ok(0))
            );
        };
        for made_by in [Some(own), None] {
            first.keep_write_filter_plain(filter, Some((levels, WireKey::literal().declared())));
            let before = heard.lock().len();
            put(made_by);
            assert!(first.prepared_stands(filter), "kept by {made_by:?}");
            let ready = first.takes.prepared.load(Ordering::SeqCst);
            for states in [None, Some(own), None] {
                put(states);
            }
            assert_eq!(
                first.takes.prepared.load(Ordering::SeqCst) - ready,
                3,
                "each is sent as kept"
            );
            turns.until("the second to hear the puts", || {
                heard.lock().len() == before + 4
            });
            let of = |levels: QosLevels| {
                let params = levels.plain_params().expect("a plain put");
                params.qos.unwrap_or(QosLevel::DEFAULT)
            };
            assert_eq!(
                heard.lock()[before..],
                [made_by.unwrap_or(levels), levels, own, levels].map(of)
            );
        }
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A batch step reaches each group through the group row's send place, as a put's leg does:
/// held once for the one group before the session is taken, and the group's window counted.
/// Turned red by a step written through the join's stage with the row's place not held
/// (`Session::on_group_rows`).
#[test]
fn a_batch_step_on_a_group_holds_the_group_rows_send_place() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    for step in [BatchStep::Start, BatchStep::Flush, BatchStep::Stop] {
        let held = member.takes.group_places_held.load(Ordering::Relaxed);
        assert_eq!(
            member.batch_all(step),
            1,
            "the group's window took {step:?}"
        );
        assert_eq!(
            member.takes.group_places_held.load(Ordering::Relaxed),
            held + 1,
            "{step:?} held the group's row's send place once"
        );
    }
    SessionDrive::close(&*member);
}

/// The beacon a group's session owes at its due leaves through the group row's send place: the
/// read waits for that place before it takes the session, so a beacon that falls due while
/// another thread holds the place leaves only once that thread lets go of it. Turned red by a
/// step whose own sends reach the group's stage with the row's place not held
/// (`Session::step_group`, `group::RowSends`).
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
#[test]
fn a_beacon_due_while_the_groups_place_is_held_leaves_once_it_is_let_go() {
    let network = Arc::new(Network::default());
    // The member's beacon is due every 100 ms (`member_config`).
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    assert!(
        network.beacons_of(1) >= 1,
        "CONTROL: the open's beacon left"
    );
    let held_at = member
        .holding_the_group_place(|| {
            let beacons = network.beacons_of(1);
            let waits = member.takes.group_step_waits.load(Ordering::Relaxed);
            // Begun here, as a step is counted ahead of its wait for the place: one that came
            // between the hold and the count above would wait there counted already.
            SessionDrive::start_read_task(&*member).expect("the read task starts");
            // The witness that a beacon fell due: the read's step at the due waits for the place.
            until("the read to wait for the group's place at its due", || {
                member.takes.group_step_waits.load(Ordering::Relaxed) > waits
            });
            assert_eq!(
                network.beacons_of(1),
                beacons,
                "no beacon leaves while the group's place is held"
            );
            beacons
        })
        .expect("the group's row holds its send part");
    until("the beacon once the place is let go of", || {
        network.beacons_of(1) > held_at
    });
    SessionDrive::close(&*member);
}

/// The ask a session makes of its group for what a node it heard declares, due while another send holds
/// the group's place, is left to that send and made as the place is free, in a build that keeps no
/// member's Interest as in one that does. The CONTROLs are that it leaves with no hold, and not under
/// one. Turned red by a read that waits for the place to make it (`PlaceTake::Read`), and by an ask
/// left that nothing takes again (`answer_awaited`). Run under each seed of `SEEDS`.
#[cfg(all(wz_read_leaves, feature = "push", feature = "std"))]
#[test]
fn an_ask_left_to_the_holder_of_the_groups_place_is_made_once_it_lets_go() {
    use super::group_wire::{hand_in, walk_datagram};
    use wz_session_core::frame_encode::encode_frame_with_push;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::push_build::build_push_literal;

    const NODE: u8 = 9;

    each_seed(|seed| {
        for held in [false, true] {
            let case = format!("held {held} (seed {seed:#x})");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            turns.for_ms(3_000);
            let since = network.datagrams.lock().unwrap().len();
            let asks = || {
                let mut asks = 0;
                for (from, datagram) in &network.datagrams.lock().unwrap()[since..] {
                    if *from == 1 {
                        walk_datagram(datagram, |message| {
                            asks +=
                                usize::from(matches!(message, Some(NetworkMessage::Interest(_))));
                        });
                    }
                }
                asks
            };
            let meets = || {
                // Of no member yet, so what it declared is asked for.
                let put = build_push_literal("demo/unmet", b"v").expect("a put");
                let frame = encode_frame_with_push(0, put, true);
                for _ in 0..120 {
                    hand_in(&network, 1, NODE, &frame);
                    turns.for_ms(100);
                }
            };
            if held {
                let under = session.holding_the_group_place(|| {
                    // A turn that waited for the place would wait for this thread: the bar tells it so.
                    let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
                    meets();
                    asks()
                });
                assert_eq!(under, Some(0), "CONTROL: none under the hold, {case}");
                turns.for_ms(1);
            } else {
                meets();
            }
            assert_ne!(asks(), 0, "{case}");
            SessionDrive::close(&*session);
        }
    });
}

/// A run of a group's step's reads lets the session's lock go while it waits in the group's
/// receive, and takes it again once the wait ends: a put of another thread on the same group,
/// made while the run waits, is written onto the group and returns, in every form of the
/// engine's locks, the one-lock form's included, where the put takes the lock the run's hand
/// holds. No read task runs, so the run is the one this thread makes. Turned red by a wait that
/// keeps the lock (`GroupHand::waiting`), where the put never returns and the run, which waits for
/// it, never ends.
#[cfg(all(feature = "threads", feature = "std"))]
#[test]
fn a_put_of_another_thread_reaches_the_group_while_a_run_of_its_reads_waits() {
    use std::sync::atomic::AtomicBool;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let waits = member.takes.group_run_waits.load(Ordering::Relaxed);
    let done = AtomicBool::new(false);
    std::thread::scope(|other| {
        member
            .waiting_in_a_group_run(|| {
                other.spawn(|| {
                    put(&member, "demo/group/waited", b"put-in-the-wait");
                    done.store(true, Ordering::Release);
                });
                until("the other thread's put to return in the wait", || {
                    done.load(Ordering::Acquire)
                });
            })
            .expect("the member's group holds its session and no read holds its slot");
    });
    assert_eq!(
        member.takes.group_run_waits.load(Ordering::Relaxed),
        waits + 1,
        "the run waited once in the group's receive"
    );
    assert!(
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .any(|(from, datagram)| *from == 1
                && datagram
                    .windows(b"put-in-the-wait".len())
                    .any(|at| at == b"put-in-the-wait")),
        "the put was written onto the group"
    );
    SessionDrive::close(&*member);
}

/// A close leaves its group through the group row's send place: the session's stop, whose own
/// sends end with its Close, waits for whatever holds that place, before the session's lock is
/// taken, and the Close leaves once that holder lets go of it. Turned red by a leave whose stop's
/// sends reach the group with the row's place not held (`Session::leave_group_rows`,
/// `Session::leave_group_row`).
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
#[test]
fn a_close_leaves_the_group_through_its_rows_send_place() {
    use wz_session_core::wire_const::T_MID_CLOSE;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let engine: &Engine = &member;
    let closes = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f == T_MID_CLOSE)
            })
            .count()
    };
    std::thread::scope(|scope| {
        let closer = engine
            .holding_the_group_place(|| {
                let closer = scope.spawn(move || SessionDrive::close(engine));
                // The witness that the close reached the group: its leave waits for the place.
                until("the close to wait for the group's place", || {
                    engine.takes.group_leave_waits.load(Ordering::Relaxed) > 0
                });
                assert_eq!(
                    closes(),
                    0,
                    "no Close leaves while the group's place is held"
                );
                closer
            })
            .expect("the group's row holds its send part");
        assert!(closer.join().is_ok(), "the close returns");
    });
    assert_eq!(closes(), 1, "the Close left once the place was let go of");
}

/// How many Closes `member` sent on the group.
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
fn closes_of(network: &Network, member: u8) -> usize {
    use wz_session_core::wire_const::T_MID_CLOSE;
    (network.datagrams.lock().unwrap().iter())
        .filter(|(from, datagram)| {
            *from == member && (datagram.first()).is_some_and(|head| head & 0x1f == T_MID_CLOSE)
        })
        .count()
}

/// A member whose beacon falls due no more while a test runs, the JOINs of its opening said, so no step
/// of its own owes a send.
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
fn quiet_member(network: &Arc<Network>) -> EngineHold<Engine> {
    quiet_member_under(network, member_config(1, GROUP))
}

/// [`quiet_member`] of `config`.
#[cfg(any(
    all(feature = "threads", feature = "std", not(wz_one_lock)),
    all(feature = "multicast-send-hold", feature = "tx-fragment-credit")
))]
fn quiet_member_under(
    network: &Arc<Network>,
    mut config: crate::tests::Stated,
) -> EngineHold<Engine> {
    config.groups[0].profile.lease_ms = 180_000;
    config.groups[0].profile.join_interval_ms = 60_000;
    let member = open_member(network, 1, config).expect("the member joins");
    while network.beacons_of(1) < OPENING_JOINS {
        SessionDrive::read(&*member, false).expect("the session reads");
    }
    member
}

/// A close that comes while the program's read is in a step of the group, which began before the
/// close and owed no send, and while another thread sends on the group: the read leaves the group,
/// waiting for that sender's hold of the row's send place, and its Close is on the group once the
/// sender lets go of it. The close is made whole between the step's reading of what it owes and
/// its take of the session's lock (`Takes::group_step_begun`), and the sender's hold begins once the
/// close marked the session (`Takes::close_marked`), as one a put began before that mark keeps.
/// CONTROL: no Close before the hold is let go of. Turned red by a step that ends the session at a
/// stop it did not take the place for (`Session::step_group`).
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
#[test]
fn a_close_beside_a_step_and_a_sender_of_the_group_is_said_on_it() {
    use wz_host_sync::Parker;

    /// What each thread waits for the other to say, once each.
    #[derive(Default)]
    struct Said {
        in_the_step: Parker,
        close_marked: Parker,
        place_held: Parker,
        closed: Parker,
    }

    let network = Arc::new(Network::default());
    let member = quiet_member(&network);
    let engine: &Engine = &member;
    let said = Arc::new(Said::default());
    let of_the_step = Arc::clone(&said);
    engine.takes.group_step_begun.set(Box::new(move || {
        of_the_step.in_the_step.unpark();
        of_the_step.closed.park();
    }));
    let of_the_close = Arc::clone(&said);
    engine.takes.close_marked.set(Box::new(move |_| {
        of_the_close.close_marked.unpark();
        of_the_close.place_held.park();
    }));
    let of_its_end = Arc::clone(&said);
    engine.takes.close_window.set(Box::new(move |_| {
        of_its_end.closed.unpark();
    }));
    std::thread::scope(|threads| {
        let reader = threads.spawn(|| SessionDrive::read(engine, false));
        said.in_the_step.park();
        let looks = engine.takes.group_looks.load(Ordering::Relaxed);
        let closer = threads.spawn(|| SessionDrive::close(engine));
        said.close_marked.park();
        engine
            .holding_the_group_place(|| {
                said.place_held.unpark();
                // The witness that the step ended: the look after it waits for the place.
                until("the read to look at the group's life", || {
                    engine.takes.group_looks.load(Ordering::Relaxed) > looks
                });
                assert_eq!(closes_of(&network, 1), 0, "CONTROL: the place is held");
            })
            .expect("the group's row holds its send part");
        assert!(reader.join().is_ok(), "the read returns");
        assert!(closer.join().is_ok(), "the close returns");
    });
    assert_eq!(closes_of(&network, 1), 1, "the member said its Close");
}

/// A close that finds the program's read in the reader's seat, which ends with no step of the group
/// after it, as a read of another row does: the read leaves the group as it closes the rows, so its
/// Close is on the group. The close is made whole while the reader sits
/// (`Session::sit_as_reader`). CONTROL: no Close while it sits. Turned red by a walk that closes
/// the group's row and leaves the group to the engine's drop (`Session::close_row`).
#[cfg(all(
    feature = "threads",
    feature = "std",
    feature = "listen",
    feature = "connectivity",
    not(wz_one_lock)
))]
#[test]
fn a_close_beside_a_reader_that_steps_no_group_after_it_is_said_on_it() {
    use wz_host_sync::Parker;

    let network = Arc::new(Network::default());
    let member = quiet_member(&network);
    let engine: &Engine = &member;
    std::thread::scope(|threads| {
        engine.sit_as_reader(|| {
            let closed = Arc::new(Parker::new());
            let released = Arc::clone(&closed);
            engine
                .takes
                .close_window
                .set(Box::new(move |_| released.unpark()));
            threads.spawn(|| SessionDrive::close(engine));
            closed.park();
            assert_eq!(closes_of(&network, 1), 0, "CONTROL: the reader sits");
        });
    });
    assert_eq!(closes_of(&network, 1), 1, "the member said its Close");
}

/// A member whose session tells its peers nothing of a close leaves its group with no Close on
/// it, as zenoh-pico's close of a group writes nothing, and one whose session tells them leaves it
/// with one Close (CONTROL): only the queue's tell (`close-tells-peers`) differs between them. Turned
/// red by a
/// group's stop that writes its Close whatever the session's queue says (`GroupStep::begin`).
#[cfg(not(feature = "tx-lend-only"))]
#[test]
fn a_member_that_tells_its_peers_nothing_leaves_its_group_with_no_close() {
    use wz_session_core::wire_const::T_MID_CLOSE;
    for tells in [true, false] {
        let network = Arc::new(Network::default());
        let config = member_config(1, GROUP).telling(tells);
        let member = open_member(&network, 1, config).expect("the member joins");
        SessionDrive::close(&*member);
        let closes = network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f == T_MID_CLOSE)
            })
            .count();
        assert_eq!(
            closes,
            usize::from(tells),
            "a session that tells its peers: {tells}"
        );
    }
}

/// A member dropped with no close leaves its group as a close does, with one Close, which its
/// row's step that stops the session writes (`Session::leave_group_row`). CONTROL: no Close before
/// the drop. No read task runs, so only the drop steps the row. Turned red by a drop that lets the
/// group go with no leave (`Session::leave_group_rows` not called at the drop), or a leave that
/// sends nothing.
#[test]
fn a_member_dropped_with_no_close_leaves_its_group_with_a_close() {
    use wz_session_core::wire_const::T_MID_CLOSE;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let closes = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f == T_MID_CLOSE)
            })
            .count()
    };
    assert_eq!(closes(), 0, "CONTROL: no Close before the drop");
    drop(member);
    assert_eq!(closes(), 1, "the drop left the group with its Close");
}

/// A JOIN asked while another thread holds the group's row's send place waits for that place and
/// leaves once the holder lets go of it, once, and the call takes nothing of the session: no JOIN is
/// on the wire while the place is held, exactly one after it, and none owed behind it. CONTROL: the
/// open's JOIN alone has left before the ask. No read task runs, so nothing but the call sends.
/// Turned red by a call that asks the group's session under the session's lock
/// (`Session::send_join_on_groups` walking the table of groups), by one that sends with the
/// row's place not held, or by a JOIN both sent at once and owed (`GroupTx::join_or_owe`).
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
#[test]
fn a_join_asked_while_the_groups_place_is_held_leaves_once_it_is_let_go() {
    let network = Arc::new(Network::default());
    let mut config = member_config(1, GROUP);
    config.groups[0].profile.lease_ms = 180_000;
    config.groups[0].profile.join_interval_ms = 60_000;
    let member = open_member(&network, 1, config).expect("the member joins");
    let engine: &Engine = &member;
    assert_eq!(
        network.beacons_of(1),
        1,
        "CONTROL: the open's JOIN alone has left"
    );
    let core = engine.takes.core.load(Ordering::Relaxed);
    std::thread::scope(|scope| {
        let asker = engine
            .holding_the_group_place(|| {
                let waits = engine.takes.group_join_waits.load(Ordering::Relaxed);
                let asker = scope.spawn(move || engine.send_join_on_groups());
                until("the ask to wait for the group's place", || {
                    engine.takes.group_join_waits.load(Ordering::Relaxed) > waits
                });
                std::thread::sleep(Duration::from_millis(100));
                assert_eq!(
                    network.beacons_of(1),
                    1,
                    "no JOIN leaves while the group's place is held"
                );
                asker
            })
            .expect("the group's row holds its send part");
        assert_eq!(
            asker.join().expect("the ask returns"),
            Ok(1),
            "the one group is asked"
        );
    });
    assert_eq!(
        network.beacons_of(1),
        2,
        "one JOIN left once the place was let go of"
    );
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(network.beacons_of(1), 2, "and none owed behind it");
    assert_eq!(
        engine.takes.core.load(Ordering::Relaxed),
        core,
        "the ask took nothing of the session"
    );
    SessionDrive::close(&*member);
}

/// A JOIN asked from inside a subscriber's callback, which the read task calls as it hands out a
/// put the group carried, leaves inside the call through the group's row's send place: the read
/// let that place go before it handed the put out, so the call waits on nothing the read task
/// holds. The second member's JOINs are counted on either side of the call, which only that
/// thread sends from meanwhile. CONTROL: the callback is called. Turned red by a read that hands
/// records out with the group's place held (`GroupHost::sent` not letting it go), whose read task
/// then waits on itself and no answer ever comes.
#[cfg(all(feature = "threads", feature = "std"))]
#[test]
fn a_join_asked_from_a_callback_of_the_groups_data_leaves_inside_the_call() {
    type Answer = (Result<usize, wz_capi_port::Refusal>, usize, usize);
    let network = Arc::new(Network::default());
    let first = open_member(&network, 1, member_config(1, GROUP)).expect("the first joins");
    let second = open_member(&network, 2, member_config(2, GROUP)).expect("the second joins");
    SessionDrive::start_read_task(&*first).expect("the first's read task starts");
    SessionDrive::start_read_task(&*second).expect("the second's read task starts");
    until_members_know_each_other(&first, &second);

    let answered: Arc<wz_host_sync::Mutex<Option<Answer>>> = Arc::default();
    let session = EngineHold::downgrade(&second);
    let sink = {
        let called = std::sync::atomic::AtomicBool::new(false);
        let answered = Arc::clone(&answered);
        let network = Arc::clone(&network);
        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            if called.swap(true, Ordering::AcqRel) {
                return;
            }
            let Some(engine) = session.upgrade() else {
                return;
            };
            let before = network.beacons_of(2);
            let asked = engine.send_join_on_groups();
            let after = network.beacons_of(2);
            *answered.lock() = Some((asked, before, after));
        })
    };
    second
        .declare_entity_on_wire(
            "demo/group/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
        )
        .expect("a session with ids left declares");
    put_beside_the_reads(&first, "demo/group/ask", b"ask");

    let (asked, before, after) = until("the callback's ask to return", || answered.lock().take());
    assert_eq!(asked, Ok(1), "the one group is asked");
    assert_eq!(after, before + 1, "its JOIN left inside the call");
    SessionDrive::close(&*second);
    SessionDrive::close(&*first);
}

/// A session whose link was lost lets the link go, and its group is joined again, under the group
/// row's send place, which the read takes before the session as it reads the end: while another
/// thread holds the place, the read waits there and no join again is made. Turned red by an end
/// read, and a join again placed in the row, with the row's place not held
/// (`Session::look` not taking the place of a group's row).
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
#[test]
fn a_lost_groups_link_goes_and_the_group_is_joined_again_under_its_rows_send_place() {
    let network = Arc::new(Network::default());
    // No JOIN falls due while the test runs: the step that finds the link lost waits for the
    // place at its look alone, where a step that owes the group a send waits for it ahead of that.
    let member = quiet_member(&network);
    member
        .holding_the_group_place(|| {
            let looks = member.takes.group_looks.load(Ordering::Relaxed);
            network.cut(1);
            // Begun here, as a look is counted ahead of its wait for the place: one that came
            // between the hold and the count above would wait there counted already.
            SessionDrive::start_read_task(&*member).expect("the read task starts");
            until("the read to wait for the group's place at the end", || {
                member.takes.group_looks.load(Ordering::Relaxed) > looks
            });
            assert_eq!(
                network.joins_of(1),
                1,
                "no join again while the group's place is held"
            );
        })
        .expect("the group's row holds its send part");
    until("the group joined again once the place is let go of", || {
        network.joins_of(1) == 2
    });
    SessionDrive::close(&*member);
}

/// A turn of the keep-alives beside the read that finds the group's place held owes no turn before
/// its tick: the thread that watches the turns is woken as the place is let go of, and that turn
/// finds it free. So for a group joined before the thread watched, and for one joined again after.
/// CONTROL: a hold no turn met wakes nobody. Turned red by a turn owed at once for a held place
/// (`Session::keep_groups_beside`), by a watcher the groups there are not told of
/// (`Session::groups_ring`), and by a group joined again that is told of none
/// (`Session::lease_ringer`).
#[cfg(all(wz_group_rings, feature = "paced-window"))]
#[test]
fn a_turn_beside_the_read_that_finds_a_group_held_is_rung_as_it_is_let_go_of() {
    #[derive(Default)]
    struct Rung(std::sync::atomic::AtomicUsize);
    impl std::task::Wake for Rung {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let config = member_config(1, GROUP).with(|config| CoopConfig {
            lease_beside_read: Some(crate::LeaseBesideRead),
            ..config
        });
        let tick_us = config.keep_alive.interval_ms(config.lease_ms) * 1_000;
        let member = turns.open(&network, 1, config).expect("the member joins");
        turns.until("the beacon of the open", || network.beacons_of(1) >= 1);
        let rung = Arc::<Rung>::default();
        member.watch_lease(std::task::Waker::from(rung.clone()));
        for joins in 1..=2 {
            turns.until("the group to be joined", || network.joins_of(1) == joins);
            turns.for_ms(100);
            let before = rung.0.load(Ordering::SeqCst);
            let rings = || rung.0.load(Ordering::SeqCst) - before;
            member
                .holding_the_group_place(|| ())
                .expect("the group's row holds its send part");
            assert_eq!(rings(), 0, "CONTROL: no turn met the hold");
            member
                .holding_the_group_place(|| {
                    let turn = member.lease_turn().expect("the session is open");
                    assert_eq!(turn.next_in_us, tick_us, "join {joins}, seed {seed:#x}");
                    assert_eq!(rings(), 0, "the place is held still");
                })
                .expect("the group's row holds its send part");
            assert_eq!(rings(), 1, "join {joins}, seed {seed:#x}");
            if joins == 1 {
                network.cut(1);
            }
        }
        SessionDrive::close(&*member);
    });
}

/// A droppable put that finds the group's row's send place held by a hold of the session's own (a
/// read's look or step, which waits on no room and lets go once its work is done) waits for the
/// place and is sent once it is let go of: no such hold drops a put. So it is behind another put's
/// send, whose wait for the group's room holds no place (`tests::group_congested::turns`). Each
/// put is made on a thread of its own while this
/// thread holds the place; its finding the place held is the witness that the hold is let go of
/// only after. CONTROL: a put with the place free is sent. Turned red by a droppable put dropped at a held place
/// (`Session::place_in_turn`).
#[cfg(all(feature = "threads", feature = "std", wz_face_places))]
#[test]
fn a_droppable_put_waits_out_the_sessions_own_hold_of_the_groups_place() {
    use std::sync::mpsc;
    use wz_session_core::qos::CongestionControl;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let engine: &Engine = &member;
    let droppable = |payload: &'static [u8]| {
        engine.publish_on_wire_all(
            "demo/group/held",
            &WireKey::literal(),
            payload,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        )
    };
    let on_the_wire = |payload: &[u8]| {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .any(|(from, datagram)| {
                *from == 1 && datagram.windows(payload.len()).any(|seen| seen == payload)
            })
    };
    assert!(
        droppable(b"with-the-place-free").is_ok(),
        "CONTROL: a put with the place free is sent"
    );
    assert!(
        on_the_wire(b"with-the-place-free"),
        "CONTROL: and reaches the wire"
    );

    std::thread::scope(|scope| {
        let (answered, answer) = mpsc::channel();
        let found = engine.takes.puts_found_held.load(Ordering::SeqCst);
        engine
            .holding_the_group_place_as_its_read(|| {
                scope.spawn(move || {
                    let _ = answered.send(droppable(b"behind-the-sessions-hold"));
                });
                until("the put to find the group's place held", || {
                    engine.takes.puts_found_held.load(Ordering::SeqCst) > found
                });
                assert!(
                    answer.try_recv().is_err(),
                    "the put waits while the session's own hold has the place"
                );
            })
            .expect("the group's row holds its send part");
        let sent = answer
            .recv()
            .expect("the put returns once the place is let go of");
        assert!(
            sent.is_ok(),
            "a put behind the session's own hold is sent, not dropped: {sent:?}"
        );
    });
    assert!(
        on_the_wire(b"behind-the-sessions-hold"),
        "and reaches the wire"
    );

    SessionDrive::close(&*member);
}

/// A put laid for a group whose place another thread holds, and whose join ends before that thread lets go,
/// is counted lost once and heard by nobody, on the join made after it neither. The CONTROL is the put
/// answered as sent. The log's line of what never left counts the put's bytes with it. Turned red by a join
/// let go of with what is laid for it uncounted (`let_go_laid`), by one that counts its messages and no byte
/// of them (`retire_laid`), or by one whose puts the next join sends (`GroupTx::send_laid`).
#[cfg(all(
    wz_lays_on_groups,
    feature = "link-facts",
    feature = "std",
    feature = "listen",
    feature = "query"
))]
#[test]
fn a_put_laid_for_a_join_that_ended_is_counted_lost_once() {
    use super::warnings;
    use wz_session_core::qos::CongestionControl;

    warnings::keep();
    drop(warnings::take_of_links());
    let network = Arc::new(Network::default());
    let member = quiet_member(&network);
    let engine: &Engine = &member;
    std::thread::scope(|threads| {
        engine
            .holding_the_group_place(|| {
                let other = threads.spawn(|| {
                    engine.publish_on_wire_all(
                        "demo/group/laid",
                        &WireKey::literal(),
                        b"laid-for-the-join",
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(CongestionControl::Drop),
                    )
                });
                assert_eq!(other.join().expect("the put returns"), Ok(0), "CONTROL");
                network.cut(1);
            })
            .expect("the group's row holds its send part");
    });
    // Stepped here, as the log's line is kept for the thread that says it.
    until("the group to be joined again", || {
        let _ = SessionDrive::step_once(engine, 0);
        network.joins_of(1) == 2
    });
    let told = warnings::take_of_links();
    let never_left = told.iter().find_map(|line| {
        let (bytes, _) = line
            .strip_prefix("1 messages of ")?
            .split_once(" bytes, ")?;
        bytes.parse::<usize>().ok()
    });
    assert!(
        never_left.is_some_and(|bytes| bytes > b"laid-for-the-join".len()),
        "{told:?}"
    );
    put(engine, "demo/group/after", b"for-the-next-join");
    let heard = |payload: &[u8]| {
        let sent = network.datagrams.lock().unwrap();
        let holds = |datagram: &[u8]| datagram.windows(payload.len()).any(|seen| seen == payload);
        sent.iter().filter(|(_, datagram)| holds(datagram)).count()
    };
    assert_eq!(heard(b"for-the-next-join"), 1);
    assert_eq!(heard(b"laid-for-the-join"), 0);
    assert_eq!(engine.messages_lost_on_the_books(), 1);
    SessionDrive::close(engine);
}

/// A put on a group is written with the session free: the group's leg holds the group row's send
/// place alone, the one reach of the group's transmit state, so the stack, asked as it sends each
/// datagram of the put whether the session's lock could be taken, finds it free every time. The
/// CONTROL is that the put reached the stack at all. Turned red by a group's leg that sends under
/// the session's lock (`Session::group_leg_held`). The one-lock form's twin is
/// `a_put_on_a_group_is_written_under_the_sessions_lock_in_the_one_lock_form`.
#[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
#[test]
fn a_put_on_a_group_is_written_with_the_session_free() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let asks = member.clone();
    *network.probe.lock().unwrap() = Some((1, Box::new(move || asks.session_is_free())));
    put(&member, "demo/group/a", b"with-the-session-free");
    let seen = network.probed.lock().unwrap().clone();
    // The probe holds a count of the engine: it goes before the close.
    *network.probe.lock().unwrap() = None;
    assert!(!seen.is_empty(), "CONTROL: the put reached the stack");
    assert!(
        seen.iter().all(|free| *free),
        "every datagram of the put left with the session free: {seen:?}"
    );
    SessionDrive::close(&*member);
}

/// In the one-lock form a put on a group is written under the session's lock, which keeps the
/// group row's send place as it keeps every face's: the stack, asked as it sends each datagram of
/// the put whether the session's lock could be taken, finds it held every time. The CONTROL is
/// that the put reached the stack at all. Turned red by a group's leg of that form that lets the
/// session go before it writes, where the row's place is a flag no other lock keeps.
#[cfg(all(feature = "std", wz_one_lock))]
#[test]
fn a_put_on_a_group_is_written_under_the_sessions_lock_in_the_one_lock_form() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let asks = member.clone();
    *network.probe.lock().unwrap() = Some((1, Box::new(move || asks.session_is_free())));
    put(&member, "demo/group/a", b"under-the-session");
    let seen = network.probed.lock().unwrap().clone();
    // The probe holds a count of the engine: it goes before the close.
    *network.probe.lock().unwrap() = None;
    assert!(!seen.is_empty(), "CONTROL: the put reached the stack");
    assert!(
        seen.iter().all(|free| !*free),
        "every datagram of the put left with the session held: {seen:?}"
    );
    SessionDrive::close(&*member);
}

/// An operation reaches each group through the group row's send place: a member that declares a
/// subscriber tells its group through that place. Turned red by a plan's leg to a group's row
/// that is not written (`Session::write_group_leg`), or a group's arm that reaches the group's
/// transmit state through its join and not through its row (`Legs::tell_group`).
#[test]
fn an_operation_tells_the_group_through_the_group_rows_send_place() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let told = member.groups_told();
    let _heard = subscribe(&member, "demo/group/a");
    assert!(
        member.groups_told() > told,
        "the subscriber's declaration reached the group through its row's send place"
    );
    SessionDrive::close(&*member);
}

/// A declaration is decided while another thread holds the group's row's send place: the operation
/// holds no row's place across its decision, so it lets the session go and waits for the row's
/// place only to write its leg to the group, which is told once that place is let go of. The
/// CONTROL is that the group is told nothing while its place is held. Turned red by a decision
/// that holds the groups' rows' places before the session's lock, which waits for the place before
/// it decides and so never waits to write.
#[cfg(all(feature = "std", wz_plans))]
#[test]
fn a_declaration_decided_while_the_groups_place_is_held_is_written_once_it_is_let_go() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let told = member.groups_told();
    let waits = member.takes.plan_place_waits.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        let mut declaring = None;
        let held = member.holding_the_group_place(|| {
            declaring = Some(scope.spawn(|| subscribe(&member, "demo/group/held")));
            until("the leg's writer to wait for the group's place", || {
                member.takes.plan_place_waits.load(Ordering::SeqCst) > waits
            });
            assert!(
                member.session_is_free(),
                "the decision let the session go before its write"
            );
            assert_eq!(
                member.groups_told(),
                told,
                "CONTROL: the group is told nothing while its place is held"
            );
        });
        assert!(held.is_some(), "the group's row holds its send part");
        let _heard = declaring
            .expect("the declaration began")
            .join()
            .expect("the declaration returns once the group's place is free");
    });
    assert!(
        member.groups_told() > told,
        "the group is told the declaration once its place is let go of"
    );
    SessionDrive::close(&*member);
}

/// Every row of a member's face table past the dial role's rests from its making, the group's
/// among them: a group's session is stepped by a read's walk, which no look of a face makes, so
/// its row stays at rest through the group's steps, and a walk of the faces that reaches past it,
/// as a listener's does once a face takes a row after the group's, tries no leg on it and finds it
/// no face awake beside another's. CONTROL: the table keeps a row past the dial role's, the
/// group's place. Turned red by a row made awake (`DirectFace::init_at` writing `rests` false past
/// the dial role's row), or a group's step that wakes its row. Run under each seed of `SEEDS`,
/// every member stepped by the test's turns.
#[test]
fn every_row_past_the_dial_roles_rests_from_its_making_the_groups_among_them() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, member_config(2, GROUP))
            .expect("the second joins");
        members_know_each_other(&turns, &first, &second);
        let rows = first.rows_at_rest();
        assert!(
            rows.len() >= 2,
            "CONTROL: the table keeps a row past the dial role's, the group's place"
        );
        assert!(
            rows[1..].iter().all(|rests| *rests),
            "every row past the dial role's rests: {rows:?}"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// Each group's row is marked the group's at the open's join, and a read steps the rows so marked
/// where its walk reaches them: a member's marked rows are its groups' places, the dial role's row
/// none of them, and two members learn each other through their reads, the marks standing after
/// them. Turned red by an open that marks no row (`PumpRows::hold_group` not called after the join)
/// or another row than the group's place, or by a mark past the bound of the rows a walk reaches
/// (`PumpRows::walked`), where a read would find no row to step and the members would never meet.
/// Run under each seed of `SEEDS`, every member stepped by the test's turns.
#[test]
fn each_groups_row_is_marked_at_its_join_and_walked_by_the_groups_read() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, member_config(2, GROUP))
            .expect("the second joins");
        let (rows, places) = first.group_rows_marked();
        assert_eq!(places.len(), 1, "CONTROL: the member joined one group");
        assert!(
            places[0] > 0,
            "CONTROL: the dial role's place is not the group's"
        );
        assert_eq!(rows, places, "the group's row is marked at the open");
        members_know_each_other(&turns, &first, &second);
        assert_eq!(
            first.group_rows_marked(),
            (rows.clone(), rows),
            "the marks stand after the reads"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// The open builds each group's join in the group's row: once the open returns, before any read
/// task, the row's read slot holds the group's session, and the first datagram the member sent on
/// the group is its JOIN. Turned red by an open whose join leaves the row's column empty
/// (`DirectIo::join` joining apart from `LinkRx::group_column`), or by a frame on the
/// group before the JOIN.
#[test]
fn a_join_is_built_in_its_row_and_owes_the_row_nothing() {
    use wz_session_core::join_decode::decode_join;
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let (rows, places) = member.group_rows_and_places();
    assert_eq!(places.len(), 1, "CONTROL: the member joined one group");
    assert_eq!(
        rows, places,
        "the group's row holds its session once the open returns"
    );
    let sent: Vec<Vec<u8>> = network
        .datagrams
        .lock()
        .unwrap()
        .iter()
        .filter(|(from, _)| *from == 1)
        .map(|(_, datagram)| datagram.clone())
        .collect();
    assert!(
        sent.first()
            .is_some_and(|first| decode_join(first).is_some()),
        "the first datagram the member sent on the group is its JOIN"
    );
    SessionDrive::close(&*member);
}

/// A group's beacon states the terms its config's profile states, the lease, the width of its
/// sequence numbers, that of its request ids and its batch, and one leaves each interval the
/// profile states: a member that compares them with its own admits the session by what it was
/// told. Each term differs from the one the tests' profile states. Turned red by a term of the
/// JOIN read from anywhere but the group's profile (`GroupProfile::params`, `group_params`), or by
/// a beacon that keeps another interval.
#[test]
fn a_groups_beacon_states_the_terms_of_its_profile_and_keeps_its_interval() {
    use wz_session_core::join_decode::decode_join;
    use wz_session_core::policy::SnResolution;
    use wz_session_core::policy_binding::PolicyValue;

    // A build that holds one width alone states that one.
    let width = SnResolution::WIDTHS
        .into_iter()
        .find(|width| {
            *width != profile().seq_num_res
                && <SnResolution as PolicyValue>::DOMAIN.contains(*width)
        })
        .unwrap_or(profile().seq_num_res);
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        let stated = &mut config.groups[0].profile;
        stated.lease_ms = 7_500;
        stated.join_interval_ms = 500;
        stated.seq_num_res = width;
        stated.req_id_res = 0x01;
        stated.batch_size = 1_024;
        let member = turns.open(&network, 1, config).expect("the member joins");
        // The last of those close behind the first comes an interval behind the one before it, at
        // 1,250 ms: no two are further apart than the group's own.
        turns.for_ms(1_700);
        assert_eq!(network.beacons_of(1), OPENING_JOINS, "CONTROL: the open's");
        turns.for_ms(100);
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS + 1,
            "one more past the interval"
        );
        for (_, datagram) in network.datagrams.lock().unwrap().iter() {
            let Some(join) = decode_join(datagram) else {
                continue;
            };
            assert_eq!(
                (join.lease, join.s.map(|s| (s.sn_res, s.batch_size))),
                (7_500, Some((width.wire_code() | 0x01 << 2, 1_024)))
            );
        }
        SessionDrive::close(&*member);
    });
}

/// A group joined at the open is the row of the face table at the place after the dial role's,
/// whose kind is a group's, holding no face record, its row of the table of groups found from that
/// place, its join up once the open's turn joined it, and a put on the group moves no row: the
/// group is a face row whose kind is its column. CONTROL: the dial role's place holds no group.
/// Turned red by a join that holds the group apart from the face table (`Session::make_groups`
/// taking no place of kind `FaceKind::Group`), a group's place that holds a face record (a link
/// made idle for it), a row placed elsewhere than `group::group_place` names, or an open whose
/// turn of the group's row does not move the group's life (`Session::look`).
#[test]
fn a_joined_group_is_the_face_row_at_its_place_and_holds_no_link() {
    let network = Arc::new(Network::default());
    let first = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let rows = first.group_face_rows();
    assert_eq!(
        rows.len(),
        1,
        "the member's one group is one row of its face table"
    );
    let (place, named, linkless, up) = rows[0];
    assert!(place > 0, "CONTROL: the dial role's place holds no group");
    assert_eq!(
        place, 1,
        "the config's first group lies at the place after the dial role's"
    );
    assert_eq!(
        place, named,
        "the group's row lies at the place its tables name"
    );
    assert!(linkless, "the group's row holds no link");
    assert!(up, "the open's turn joined the group: its join is up");
    put(&first, "demo/group/rows", b"one");
    assert_eq!(
        first.group_face_rows(),
        rows,
        "a put on the group moves no row of the table"
    );
    SessionDrive::close(&*first);
}

/// A declaration's row is read for the words of a group alone: a session that joined none reads it
/// not, and nor does one that joined a group where the declaration answered what its rows are told
/// as (`own_key::Made::says`), which it tells the group. CONTROL: a write filter's row, which its
/// declaration says nothing of, is read once. Turned red by `Replays::tell_groups_declared` reading
/// the row before it asks whether a group is joined, or before what its declaration answered.
#[cfg(all(feature = "std", not(wz_told_at_once)))]
#[test]
fn a_declaration_is_read_for_a_group_only_where_one_is_joined() {
    use super::{sim::Sim, CatchAll};
    use crate::engine::rows_read_for_groups;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let linked = sim.open(sim.config());
        sim.rest(&linked);
        let before = rows_read_for_groups();
        let _heard = subscribe(&linked, "demo/group/none");
        assert_eq!(
            rows_read_for_groups(),
            before,
            "a session of no group reads no row for one"
        );
    });

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let before = rows_read_for_groups();
    let told = member.groups_told();
    let _heard = subscribe(&member, "demo/group/one");
    assert_eq!(
        rows_read_for_groups(),
        before,
        "a member reads no row its declaration speaks for"
    );
    assert!(member.groups_told() > told, "and tells its group of it");
    member
        .declare_write_filter(
            wz_capi_port::FilterPlane::Subscribers,
            "demo/group/one",
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares");
    assert_eq!(
        rows_read_for_groups(),
        before + 1,
        "CONTROL: a write filter's row is read once"
    );
    SessionDrive::close(&*member);
}

/// A session whose one transport is a group holds a transport from its open to its close, read from
/// the kind of the group's place as well as from the face records. Turned red by a reading of the
/// face records alone (`Session::has_transport` without its kind arm).
#[test]
fn a_session_that_joins_a_group_holds_a_transport() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    assert!(
        wz_capi_port::SessionApi::has_transport(&*member),
        "its group is its transport"
    );
    SessionDrive::close(&*member);
    assert!(
        !wz_capi_port::SessionApi::has_transport(&*member),
        "CONTROL: a closed session holds none"
    );
}

/// A joined group is not one of the faces `max_faces` counts: its place holds no face record, so
/// a member admitting one face besides the dial role's still has room for it. CONTROL: a member
/// admitting none is full with the dial role's alone. Turned red by a group's place that holds a
/// face record (`FacePlaces::faces` counting it).
#[cfg(feature = "listen")]
#[test]
fn a_group_is_not_counted_among_max_faces() {
    let network = Arc::new(Network::default());
    let admitting = |member: u8, faces: usize| {
        member_config(member, GROUP).with(|config| CoopConfig {
            max_faces: faces,
            ..config
        })
    };
    let one = open_member(&network, 1, admitting(1, 1)).expect("the member joins");
    assert!(
        !one.faces_full_now(),
        "the group leaves the one face admitted free"
    );
    SessionDrive::close(&*one);
    let none = open_member(&network, 2, admitting(2, 0)).expect("CONTROL: the member joins");
    assert!(
        none.faces_full_now(),
        "CONTROL: the dial role's face fills a member admitting none"
    );
    SessionDrive::close(&*none);
}

/// What a member's group received is in the session's message reading, and stays there when the
/// group's join is replaced by a join again and when the session closes. Turned red by a reading
/// of the links alone, or by a join whose end was read, or one let go of at the close, with its
/// count not retired (`LinkSupervisor::retire_reading`), or retired from the cells of the join that
/// replaced it. Run under each seed of `SEEDS`, every member stepped by the test's turns.
#[cfg(feature = "resource-snapshot")]
#[test]
fn what_a_group_received_stays_in_the_message_reading_across_a_join_again_and_the_close() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let redialling =
            |member: u8| member_config(member, GROUP).under(crate::tests::rejoined_after(100));
        let first = turns
            .open(&network, 1, redialling(1))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, redialling(2))
            .expect("the second joins");
        members_know_each_other(&turns, &first, &second);
        let heard = subscribe(&second, "demo/group/**");
        turns.until("three puts to cross the group", || {
            world_put(&first, "demo/group/counted", b"counted");
            heard.lock().unwrap().len() >= 3
        });
        let before = second.message_reading();
        assert!(
            before.messages >= 2,
            "the first's JOIN and its frames were received on the group: {before:?}"
        );

        network.cut(2);
        turns.until(
            "the second member's stack to be asked to join again",
            || network.joins_of(2) == 2,
        );
        members_know_each_other(&turns, &first, &second);
        let again = second.message_reading();
        assert!(
            again.messages > before.messages,
            "the join replaced kept its count, and the new join counted a JOIN: {again:?} after \
         {before:?}"
        );

        SessionDrive::close(&*second);
        let closed = second.message_reading();
        assert!(
            closed.messages >= again.messages,
            "the close kept what the group had received: {closed:?} after {again:?}"
        );
        SessionDrive::close(&*first);
    });
}

/// What a member's group counted is in the session's counts, and stays there when the group's
/// join is replaced by a join again: the new join counts on from what the ended one had counted.
/// Turned red by counts of the joins up alone, or by a join whose end was read with its counts
/// not retired (`LinkSupervisor::retire_totals`), or read again from the join that ended
/// (the join's totals read for a join whose end was read). Run under each seed of `SEEDS`, both
/// members stepped by the test's turns.
#[cfg(feature = "session-counts")]
#[test]
fn what_a_group_counted_stays_in_the_session_counts_across_a_join_again() {
    let counts = |member: &WorldMember| {
        wz_capi_port::SessionApi::session_counts(member).expect("an open member reads its counts")
    };
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let (first, second) = two_world_members(&turns, &network, |member| {
            member_config(member, GROUP).under(crate::tests::rejoined_after(100))
        });
        members_know_each_other(&turns, &first, &second);
        let heard = subscribe(&second, "demo/group/**");
        turns.until("three puts to cross the group", || {
            world_put(&first, "demo/group/counted", b"counted");
            heard.lock().unwrap().len() >= 3
        });
        let before = counts(&second);
        #[cfg(feature = "transport-stats")]
        assert!(
            before.rx_n_msgs >= 3 && before.rx_bytes > 0,
            "the first's puts were received on the group and counted: {before:?}"
        );

        network.cut(2);
        turns.until(
            "the second member's stack to be asked to join again",
            || network.joins_of(2) == 2,
        );
        members_know_each_other(&turns, &first, &second);
        let again = counts(&second);
        #[cfg(feature = "transport-stats")]
        assert!(
            again.rx_bytes > before.rx_bytes && again.rx_n_msgs >= before.rx_n_msgs,
            "the join replaced kept its counts, and the new join counted on: {again:?} after \
             {before:?}"
        );
        for counts in [&before, &again] {
            assert_eq!(
                (
                    counts.links_lost,
                    counts.messages_lost,
                    counts.messages_dropped,
                    counts.unread_key_dropped
                ),
                (0, 0, 0, 0),
                "a group's join is no unicast link, and none was lost: {counts:?}"
            );
        }

        SessionDrive::close(&*second);
        assert_eq!(
            wz_capi_port::SessionApi::session_counts(&*second),
            None,
            "CONTROL: a closed member reads none"
        );
        SessionDrive::close(&*first);
    });
}

/// A subscriber a member declares is announced on the group, as zenoh-pico declares its entities
/// over a multicast transport (`GroupDeclarations::Entities`), and retracted from it when it is
/// undeclared: the other member's write filter, which counts what its peers declare, opens on the
/// announcement and shuts on the retraction. The CONTROL is the filter before any declaration. Run
/// under each seed of `SEEDS`, every member stepped by the test's turns.
#[test]
fn a_members_subscriber_is_announced_on_the_group_and_retracted_from_it() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let second = turns
            .open(&network, 2, member_config(2, GROUP))
            .expect("the second joins");
        members_know_each_other(&turns, &first, &second);

        let filter = first
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/group/x",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        assert!(
            first.write_filter_active(filter),
            "CONTROL: no member holds a subscriber yet"
        );
        let subscriber = second
            .declare_entity_on_wire(
                "demo/group/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares")
            .id;
        turns.until("the announcement to open the first's filter", || {
            !first.write_filter_active(filter)
        });
        second.undeclare_entity(subscriber);
        turns.until("the retraction to shut the first's filter", || {
            first.write_filter_active(filter)
        });
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    });
}

/// A subscriber of the session's own traffic alone is announced on no group, as a group's
/// declarations announce no entity of the session alone (`GroupDeclarations::announced_id`), and
/// one that takes any traffic is: a group is told the origin the row keeps. No read task runs, so
/// each datagram is written on this thread before the call returns. The CONTROL is the
/// announcement of the subscriber that takes any traffic. Turned red by a change that hands the
/// group another origin than the row's (`declared_value`'s `origin`), or a group's dialect that
/// reads none (the `Entity` arm of `GroupFace::tell`).
#[test]
fn a_subscriber_of_the_session_alone_is_announced_on_no_group() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let sent = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, _)| *from == 1)
            .count()
    };
    let declare = |keyexpr: &str, allowed_origin: Locality| {
        member
            .declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    allowed_origin,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares")
            .id
    };
    let before = sent();
    let _any = declare("demo/group/any", Locality::Any);
    assert_eq!(sent() - before, 1, "CONTROL: the announcement left");
    let _own = declare("demo/group/own", Locality::SessionLocal);
    assert_eq!(
        sent() - before,
        1,
        "and none for the session's own subscriber"
    );
    SessionDrive::close(&*member);
}

/// An entity a member undeclares is retracted from the group after its row went, from the facts
/// the row handed as it went, by the key the group was told it on: one datagram leaves at the
/// undeclaration, naming the subscriber's key, with no list of what the group was told kept beside
/// the session's tables. No read task runs, so each datagram is written on this thread before the
/// call returns. The CONTROL is the announcement's datagram. Turned red by an undeclaration that
/// tells the groups nothing (the `EntityGone` arm of `GroupFace::tell`, or the group's facts
/// left out of `retraction_of`).
#[test]
fn an_entity_is_retracted_from_the_group_from_its_row_as_it_goes() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let sent = || -> Vec<Vec<u8>> {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, _)| *from == 1)
            .map(|(_, datagram)| datagram.clone())
            .collect()
    };
    let names_key = |datagram: &Vec<u8>| {
        datagram
            .windows(b"demo/group/told".len())
            .any(|at| at == b"demo/group/told")
    };
    let before = sent().len();
    let subscriber = member
        .declare_entity_on_wire(
            "demo/group/told",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("a session with ids left declares")
        .id;
    let announced = sent();
    assert_eq!(
        announced.len() - before,
        1,
        "CONTROL: the announcement left"
    );
    assert!(announced.last().is_some_and(names_key));
    member.undeclare_entity(subscriber);
    let retracted = sent();
    assert_eq!(
        retracted.len() - before,
        2,
        "the retraction left at the undeclaration"
    );
    assert!(
        retracted.last().is_some_and(names_key),
        "the retraction names the key the row held"
    );
    SessionDrive::close(&*member);
}

/// A close tells the group no retraction of what the member declared, only its Close: neither
/// upstream undeclares at a close. zenoh's drops its entities' state and sends its close
/// (`zenoh/src/api/session.rs` @ `primitives.send_close();`), and zenoh-pico's flushes its own
/// tables (`vendor/zenoh-pico/src/session/utils.c` @ `_z_flush_subscriptions(zn);`); the group's
/// members drop what the departed member declared at its Close, or at its lease's end where the
/// Close is lost. No read task runs, so each datagram is written on this thread before the call
/// returns. CONTROL: the announcement and the Close left. Turned red by a close that retracts
/// each entity on the group.
#[test]
fn a_close_tells_the_group_no_retraction_of_what_it_declared() {
    use wz_session_core::wire_const::T_MID_CLOSE;

    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    let sent = || -> Vec<Vec<u8>> {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, _)| *from == 1)
            .map(|(_, datagram)| datagram.clone())
            .collect()
    };
    let names_key = |datagram: &Vec<u8>| {
        datagram
            .windows(b"demo/group/kept".len())
            .any(|at| at == b"demo/group/kept")
    };
    let is_close = |datagram: &Vec<u8>| {
        datagram
            .first()
            .is_some_and(|head| head & 0x1f == T_MID_CLOSE)
    };
    let before = sent().len();
    member
        .declare_entity_on_wire(
            "demo/group/kept",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("a session with ids left declares");
    let announced = sent().len();
    assert_eq!(announced - before, 1, "CONTROL: the announcement left");
    SessionDrive::close(&*member);
    let after: Vec<Vec<u8>> = sent().split_off(announced);
    assert_eq!(
        after.iter().filter(|datagram| is_close(datagram)).count(),
        1,
        "CONTROL: the Close left"
    );
    assert!(
        !after.iter().any(names_key),
        "no retraction of the subscriber left at the close"
    );
}

/// A group told zenoh's declarations (`GroupDeclarations::Subscribers`) is told no retraction,
/// as zenoh retracts nothing on a group: its announcement is a subscriber the group keeps. No read
/// task runs, so each datagram is written on this thread before the call returns. The CONTROL is
/// the announcement's datagram. Turned red by the `EntityGone` arm of `GroupFace::tell` telling
/// a group whose declarations do not retract (`retracts`).
#[test]
fn a_group_told_zenohs_declarations_is_told_no_retraction() {
    let network = Arc::new(Network::default());
    let mut config: crate::tests::Stated = member_config(1, GROUP);
    config.groups[0].declarations = wz_capi_port::group::GroupDeclarations::Subscribers;
    let member = open_member(&network, 1, config).expect("the member joins");
    let sent = || {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, _)| *from == 1)
            .count()
    };
    let before = sent();
    let subscriber = member
        .declare_entity_on_wire(
            "demo/group/zenoh",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("a session with ids left declares")
        .id;
    assert_eq!(sent() - before, 1, "CONTROL: the announcement left");
    member.undeclare_entity(subscriber);
    assert_eq!(sent() - before, 1, "and no retraction at the undeclaration");
    SessionDrive::close(&*member);
}

/// Two members of the group, 1 and 2, each of `config` of its number, stepped by `turns`.
fn two_world_members(
    turns: &Turns,
    network: &Arc<Network>,
    config: impl Fn(u8) -> crate::tests::Stated,
) -> (EngineHold<WorldMember>, EngineHold<WorldMember>) {
    let first = turns.open(network, 1, config(1)).expect("the first joins");
    let second = turns.open(network, 2, config(2)).expect("the second joins");
    (first, second)
}

/// A member that joins after another declared a subscriber and a queryable reads both as matched, of a
/// group whose members declare no keyexpr and whose write filters ask nothing: it asks for them as it
/// joins. The CONTROL is a key neither is on. Turned red by a join that asks for nothing
/// (`Groups::ask_group`), or for the tokens alone (`GroupFace::ask_returned`). Run under each seed of
/// `SEEDS`, every member stepped by the test's turns.
#[cfg(all(
    feature = "key-matching-listener",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_member_that_joins_late_reads_what_stands_as_matched() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let _heard = subscribe(&first, "demo/late/**");
        first
            .declare_entity_on_wire(
                "demo/late/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&first, |_query, _out| {}),
                ),
            )
            .expect("the engine has queryables in this build");
        turns.for_ms(200);
        let second = turns
            .open(&network, 2, member_config(2, GROUP))
            .expect("the second joins");
        let complete_required = false;
        let matched = |key: &str| {
            [
                FilterPlane::Subscribers,
                FilterPlane::Queryables { complete_required },
            ]
            .map(|plane| second.matching_status(plane, key, Locality::Remote))
        };
        turns.until("the late member to read both as matched", || {
            matched("demo/late/a") == [Some(true), Some(true)]
        });
        assert_eq!(
            matched("demo/other"),
            [Some(false), Some(false)],
            "CONTROL: a key neither is on"
        );
        SessionDrive::close(&*first);
        SessionDrive::close(&*second);
    });
}

/// A member that joins after another declared a subscriber has its write filter's matching listener
/// told of it, though the filter asks nothing in a group whose members declare no keyexpr. The
/// CONTROL is a filter on a key the other is not on, whose listener is told of no match. Turned red
/// by a join that asks for nothing (`Groups::ask_group`). Run under each seed of `SEEDS`, every
/// member stepped by the test's turns.
#[cfg(feature = "filter-listeners")]
#[test]
fn a_member_that_joins_late_has_its_filters_listener_told_of_what_stands() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let _heard = subscribe(&first, "demo/late/**");
        turns.for_ms(200);
        let second = turns
            .open(&network, 2, member_config(2, GROUP))
            .expect("the second joins");
        let told = ["demo/late/a", "demo/other"].map(|key| {
            let filter = second
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            let told = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
            let into = Arc::clone(&told);
            second
                .declare_filter_matching_listener(
                    filter,
                    wz_capi_port::MatchingSink::shared(move |matching: bool| {
                        into.lock().push(matching);
                    }),
                )
                .expect("a row is free");
            told
        });
        turns.until("the late member's listener to be told of the match", || {
            told[0].lock().last() == Some(&true)
        });
        turns.for_ms(200);
        assert!(!told[1].lock().contains(&true), "CONTROL");
        SessionDrive::close(&*first);
        SessionDrive::close(&*second);
    });
}

/// Turn until the two members each list the other ([`until_members_know_each_other`]).
fn members_know_each_other(turns: &Turns, first: &WorldMember, second: &WorldMember) {
    turns.until("each member to list the other", || {
        first.group_member_zids() == [vec![2u8; 4]] && second.group_member_zids() == [vec![1u8; 4]]
    });
}

/// Put `payload` on `keyexpr` from `member`, for its peers alone: no step of it runs beside the
/// put, which the turns alone make, so none holds the group's conduit.
fn world_put(member: &WorldMember, keyexpr: &str, payload: &[u8]) {
    member
        .publish_on_wire_all(
            keyexpr,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the group carries");
}

/// Wait until the two members each list the other, which is when a member reads what the other
/// sends: a group admits a member's frames only once it heard that member's JOIN.
fn until_members_know_each_other(first: &Engine, second: &Engine) {
    until("each member to list the other", || {
        first.group_member_zids() == [vec![2u8; 4]] && second.group_member_zids() == [vec![1u8; 4]]
    });
}

mod ended;
#[cfg(feature = "routing-namespace")]
mod namespace;
#[cfg(feature = "liveliness")]
mod stock;

/// The asking and the answering end over the group: a get asked of the group is answered by a
/// member's queryable, its reply and its Final going back on the group, and a get asked while the
/// group holds no member reaches nobody.
#[cfg(all(feature = "query", feature = "queryable"))]
mod asked {
    use std::sync::Arc;

    use wz_capi_port::{QueryRow, QueryableSink, Refusal, ReplyCallback, SessionDrive, WireKey};
    use wz_host_sync::Mutex;
    use wz_session_core::locality::Locality;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::QueryRef;
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

    use super::super::group_stack::{open_in_world, WorldMember};
    use super::super::sim::{SetClock, Sim};
    use super::{
        each_seed, member_config, members_know_each_other, two_world_members, Network, Turns, GROUP,
    };
    use crate::tests::AppLinks;
    use crate::{EngineHold, Session};
    use wz_runtime_coop::ClockSource;

    /// What the legs of a get saw: each reply as its kind, key and payload, and whether every
    /// leg's callback is gone, which is when the get is over.
    #[derive(Default)]
    pub(super) struct Seen {
        pub(super) replies: Vec<(ReplyKind, String, Vec<u8>)>,
        open: usize,
        pub(super) ended: bool,
    }

    /// What the legs of a get saw, held by the test and by each leg's callback.
    type SeenByLegs = Arc<Mutex<Seen>>;

    /// Owned by a leg's callback: the get is over when the last one is dropped.
    struct Ends(SeenByLegs);

    impl Drop for Ends {
        fn drop(&mut self) {
            let mut seen = self.0.lock();
            seen.open -= 1;
            seen.ended = seen.open == 0;
        }
    }

    /// Ask the peers of `engine` on `keyexpr`, with a deadline long past the test's waits.
    pub(super) fn ask<
        E: wz_session_core::entropy::EntropyHolding + Send + 'static,
        C: ClockSource + Clone + 'static,
    >(
        engine: &Session<AppLinks<E>, C>,
        keyexpr: &str,
    ) -> (Result<usize, Refusal>, SeenByLegs) {
        ask_under(engine, keyexpr, Locality::Remote, None)
    }

    /// [`ask`] of `destination`, under `token` when there is one.
    fn ask_under<
        E: wz_session_core::entropy::EntropyHolding + Send + 'static,
        C: ClockSource + Clone + 'static,
    >(
        engine: &Session<AppLinks<E>, C>,
        keyexpr: &str,
        destination: Locality,
        token: Option<wz_capi_port::cancellation::TokenRef>,
    ) -> (Result<usize, Refusal>, SeenByLegs) {
        let mut opts = QueryOptions::get();
        opts.allowed_destination = destination;
        opts.timeout_ms = 3_000;
        ask_with(engine, keyexpr, &opts, token)
    }

    /// Ask the peers of `engine` on `keyexpr` with `opts`, under `token` when there is one.
    pub(super) fn ask_with<
        E: wz_session_core::entropy::EntropyHolding + Send + 'static,
        C: ClockSource + Clone + 'static,
    >(
        engine: &Session<AppLinks<E>, C>,
        keyexpr: &str,
        opts: &wz_session_core::query_options::QueryOptionsOf<'_>,
        token: Option<wz_capi_port::cancellation::TokenRef>,
    ) -> (Result<usize, Refusal>, SeenByLegs) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let issued = ask_into(engine, keyexpr, opts, token, &seen);
        (issued, seen)
    }

    /// [`ask_with`], what the get's legs see kept in `seen`, which the test may hand on before
    /// the call.
    fn ask_into<
        E: wz_session_core::entropy::EntropyHolding + Send + 'static,
        C: ClockSource + Clone + 'static,
    >(
        engine: &Session<AppLinks<E>, C>,
        keyexpr: &str,
        opts: &wz_session_core::query_options::QueryOptionsOf<'_>,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        seen: &SeenByLegs,
    ) -> Result<usize, Refusal> {
        let of = wz_capi_port::GetOf::Query(opts.ask());
        ask_of(engine, keyexpr, of, token, seen)
    }

    /// [`ask_into`] of what `of` asks for.
    fn ask_of<
        E: wz_session_core::entropy::EntropyHolding + Send + 'static,
        C: ClockSource + Clone + 'static,
    >(
        engine: &Session<AppLinks<E>, C>,
        keyexpr: &str,
        of: wz_capi_port::GetOf<'_>,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        seen: &SeenByLegs,
    ) -> Result<usize, Refusal> {
        let into = Arc::clone(seen);
        into.lock().open += 1;
        let ends = Ends(into);
        let callback = ReplyCallback::shared(move |view: &ReplyRef<'_>| {
            ends.0
                .lock()
                .replies
                .push((view.kind, view.keyexpr.to_owned(), view.payload.to_vec()));
        });
        engine.issue_get(
            &wz_capi_port::GetOrder::plain(keyexpr, &WireKey::literal(), of),
            token,
            callback,
        )
    }

    /// Declare a queryable on `keyexpr` of `engine` that answers each query with `payload`.
    pub(super) fn serve(engine: &EngineHold<WorldMember>, keyexpr: &str, payload: &'static [u8]) {
        engine
            .declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(engine, keyed_answer(payload)),
                ),
            )
            .expect("the engine has queryables in this build");
    }

    /// A queryable's answer to each query: `payload` on the query's own key.
    fn keyed_answer(
        payload: &'static [u8],
    ) -> impl Fn(&QueryRef<'_>, &mut dyn wz_session_core::query_sink::ReplyOut) + Send + Sync + 'static
    {
        move |query, out| {
            out.send(wz_session_core::query_sink::AnswerParts::keyed(
                query.keyexpr,
                payload,
            ))
            .expect("a reply on the query's own key");
        }
    }

    /// Run under each seed of `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_get_of_the_group_is_answered_by_a_members_queryable_and_ends_with_its_final() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");

            // Alone in the group: the group is owed no Final, so the get asks nobody.
            let (issued, seen) = ask(&first, "demo/group/ask");
            assert_eq!(issued, Ok(0), "a group with no member is asked nothing");
            assert!(seen.lock().replies.is_empty());

            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            serve(&second, "demo/group/**", b"answer-over-the-group");
            members_know_each_other(&turns, &first, &second);

            // One leg, owed one Final by the one member: the reply and the Final come back on the
            // group, long before the deadline would end the leg with a timeout.
            let (issued, seen) = ask(&first, "demo/group/ask");
            assert_eq!(issued, Ok(1), "one leg: the group");
            turns.until("the leg to end", || seen.lock().ended);
            assert_eq!(
                seen.lock().replies,
                vec![(
                    ReplyKind::Put,
                    "demo/group/ask".to_owned(),
                    b"answer-over-the-group".to_vec()
                )]
            );
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A node that joins a group where nodes keep joining has the get it asks a turn later answered: the member that serves the key says its JOIN to each as it comes, so the node knows
    /// whom it asks, while the ones before it, a few turns apart, were answered as lately. Eight join
    /// so, five times over. Turned red by an answer that waits for `multicast_dispatch::JOIN_APART_MS`
    /// past the last to a member never met before (`JoinDebt::owe`). Run under each seed of `SEEDS`.
    #[test]
    fn a_node_that_joins_right_behind_others_has_its_first_get_answered() {
        const ROUNDS: u8 = 5;
        const NODES: u8 = 8;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let open = |member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = 2_500;
                turns
                    .open(&network, member, config)
                    .expect("the member joins")
            };
            let server = open(1);
            serve(&server, "demo/q/0", b"served");
            turns.for_ms(1_000);
            for round in 0..ROUNDS {
                let asked: Vec<_> = (0..NODES)
                    .map(|nth| {
                        let node = open(2 + round * NODES + nth);
                        turns.turn();
                        let (issued, seen) = ask(&node, "demo/q/0");
                        assert!(issued.is_ok(), "{issued:?}");
                        turns.for_ms(10);
                        (node, seen)
                    })
                    .collect();
                turns.until("each get to end", || {
                    asked.iter().all(|(_, seen)| seen.lock().ended)
                });
                let answers: Vec<usize> = asked
                    .iter()
                    .map(|(_, seen)| seen.lock().replies.len())
                    .collect();
                assert_eq!(answers, [1; NODES as usize], "round {round}");
                for (node, _) in &asked {
                    SessionDrive::close(&**node);
                }
                turns.for_ms(50);
            }
            SessionDrive::close(&*server);
        });
    }

    /// A node alone to join has the get and the liveliness get it asks a turn later answered however
    /// lately the member that serves them said its beacon. Turned red by an arrival answered with
    /// nothing (`DirectSink::answer_arrival`). Here the beacon leaves beside the group's step
    /// (`GroupTx::keep_beside`); that one of the step holds back no answer is
    /// `group_step`'s to hold. Run under each seed of `SEEDS`.
    #[test]
    fn a_node_that_joins_right_behind_a_beacon_has_its_first_get_answered() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let open = |member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = 1_000;
                turns
                    .open(&network, member, config)
                    .expect("the member joins")
            };
            let server = open(1);
            serve(&server, "demo/q/0", b"served");
            #[cfg(feature = "liveliness-get")]
            server
                .declare_entity_on_wire(
                    "demo/q/0",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            for (nth, after_ms) in [0, 5, 20, 60, 100, 200].into_iter().enumerate() {
                let beats = network.beacons_of(1);
                turns.until("a beacon of the member that serves", || {
                    network.beacons_of(1) > beats
                });
                turns.for_ms(after_ms);
                let node = open(2 + u8::try_from(nth).unwrap());
                turns.turn();
                let (issued, seen) = ask(&node, "demo/q/0");
                assert_eq!(issued, Ok(1), "{after_ms} ms behind it");
                turns.until("the get to end", || seen.lock().ended);
                assert_eq!(seen.lock().replies.len(), 1, "{after_ms} ms");
                SessionDrive::close(&*node);

                #[cfg(feature = "liveliness-get")]
                {
                    let beats = network.beacons_of(1);
                    turns.until("the next beacon", || network.beacons_of(1) > beats);
                    turns.for_ms(after_ms);
                    let node = open(20 + u8::try_from(nth).unwrap());
                    turns.turn();
                    let seen = SeenByLegs::default();
                    let tokens = wz_capi_port::GetOf::tokens(3_000);
                    let issued = ask_of(&*node, "demo/q/0", tokens, None, &seen);
                    assert_eq!(issued, Ok(1), "{after_ms} ms behind it");
                    turns.until("the get to end", || seen.lock().ended);
                    let told = seen.lock().replies.len();
                    assert_eq!(told, 1, "the token, {after_ms} ms");
                    SessionDrive::close(&*node);
                }
            }
            SessionDrive::close(&*server);
        });
    }

    /// A member's reply whose schema is past the protocol's `u8` length is answered as the member's
    /// `unwritable-reply` says, and the get asked of the group ends inside its timeout with the
    /// member's Final. Under `answer-err` the reply is answered `Ok` and the get hears the Err in
    /// its place; under `refuse` it is refused to its callback and the get hears that the answer was
    /// cut. The CONTROL is the same reply with a schema of that length, which comes whole.
    /// Turned red by a reply the group's writer refused that is answered otherwise than the policy
    /// says (`GroupTx::reply`). Run under each seed of `SEEDS`, every member stepped by the test's
    /// turns.
    #[test]
    fn a_members_reply_past_a_fields_bound_is_answered_as_its_policy_says() {
        use wz_session_core::policy::UnwritableReply;
        for value in [UnwritableReply::Refuse, UnwritableReply::AnswerErr] {
            each_seed(|seed| a_members_unwritable_reply_is_answered(seed, value));
        }
    }

    /// [`a_members_reply_past_a_fields_bound_is_answered_as_its_policy_says`] under `value`.
    fn a_members_unwritable_reply_is_answered(
        seed: u64,
        value: wz_session_core::policy::UnwritableReply,
    ) {
        use wz_session_core::policy::UnwritableReply;
        use wz_session_core::query_sink::{AnswerParts, ReplyError};
        use wz_session_core::reply_stage::ReplyParts;
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let config = member_config(2, GROUP);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_unwritable_reply(value)
            .expect("policy-selection keeps every value in the test build's domain");
        let second = turns
            .open_under(&network, 2, config, policy)
            .expect("the second joins");
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        for (keyexpr, schema) in [("demo/group/fits", 255), ("demo/group/past", 256)] {
            let schema = "s".repeat(schema);
            let into = Arc::clone(&made);
            second
                .declare_entity_on_wire(
                    keyexpr,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&second, move |query, out| {
                            let sent = out.send(AnswerParts::keyed_encoded_parts(
                                query.keyexpr,
                                b"answer",
                                (5 << 1) | 1,
                                Some(&schema),
                            ));
                            into.lock().push(sent);
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
        }
        members_know_each_other(&turns, &first, &second);
        let answer_to = |keyexpr: &str| {
            let (issued, seen) = ask(&first, keyexpr);
            assert_eq!(issued, Ok(1), "one leg: the group");
            turns.until("the leg to end", || seen.lock().ended);
            let replies = std::mem::take(&mut seen.lock().replies);
            replies
                .into_iter()
                .map(|(kind, _, payload)| (kind, payload))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            answer_to("demo/group/fits"),
            [(ReplyKind::Put, b"answer".to_vec())],
            "CONTROL: a schema the wire carries"
        );
        let heard = answer_to("demo/group/past");
        let made = made.lock().clone();
        assert_eq!(made.len(), 2, "one reply of each queryable");
        assert_eq!(made[0], Ok(()), "CONTROL: a schema the wire carries");
        if value == UnwritableReply::AnswerErr {
            assert_eq!(made[1], Ok(()), "answered as sent");
            assert_eq!(
                heard,
                [(ReplyKind::Err, ReplyParts::UNWRITABLE_PAYLOAD.to_vec())],
                "the Err in the reply's place"
            );
        } else {
            assert_eq!(
                made[1],
                Err(ReplyError::Unwritable),
                "refused to its callback"
            );
            assert_eq!(
                heard,
                [(ReplyKind::Err, ReplyParts::CUT_PAYLOAD.to_vec())],
                "the get is told"
            );
        }
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }

    /// A get whose value's schema is past the protocol's `u8` length is asked of no group, whose
    /// writer refuses it as it writes it: the get has no leg and is over in the call. The CONTROL
    /// is the same get with a schema of that length. Turned red by a get on a group that counts
    /// one its writer refused as asked (`GroupFace::ask`), which waits out its timeout for the
    /// Final of a member that was asked nothing. Run under each seed of `SEEDS`, every member
    /// stepped by the test's turns.
    #[test]
    fn a_get_past_a_fields_bound_is_asked_of_no_group() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            let ask_of = |schema: usize| {
                let mut opts = QueryOptions::get()
                    .with_payload(b"value".to_vec())
                    .with_encoding(wz_session_core::sample::EncodingHint {
                        packed_id: 7,
                        schema: Some(vec![b's'; schema]),
                    });
                opts.allowed_destination = Locality::Remote;
                opts.timeout_ms = 3_000;
                ask_with(&first, "demo/group/ask", &opts, None)
            };
            let (issued, _seen) = ask_of(255);
            assert_eq!(issued, Ok(1), "CONTROL: one leg, the group");
            let (issued, seen) = ask_of(256);
            assert_eq!(
                issued,
                Ok(0),
                "a group is asked nothing its wire cannot carry"
            );
            assert!(seen.lock().ended, "and the get is over");
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get asks no group the session joined as zenoh joins one (`GroupDeclarations::Subscribers`),
    /// whose members hear no query, and still asks the session's own queryable. The CONTROL is the
    /// same group joined as zenoh-pico joins one, whose member is asked beside it. Turned red by a
    /// get's walk of the groups that reads no dialect (`GroupFace::finals_of`), or a get that is
    /// over for the group it does not ask.
    #[cfg(feature = "local-queryable")]
    #[test]
    fn a_get_asks_no_group_joined_as_zenoh_joins_one() {
        use wz_capi_port::group::GroupDeclarations;

        each_seed(|seed| {
            for (told, expected) in [
                (GroupDeclarations::Subscribers, &["demo/group/own"][..]),
                (
                    GroupDeclarations::Entities,
                    &["demo/group/other", "demo/group/own"],
                ),
            ] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let mut config = member_config(1, GROUP);
                config.groups[0].declarations = told;
                let policy = crate::tests::delivering_locally(&config);
                let first = turns
                    .open_under(&network, 1, config, policy)
                    .expect("the first joins");
                let second = turns
                    .open(&network, 2, member_config(2, GROUP))
                    .expect("the second joins");
                for (engine, key) in [(&first, "demo/group/own"), (&second, "demo/group/other")] {
                    engine
                        .declare_entity_on_wire(
                            key,
                            WireKey::literal(),
                            None,
                            wz_capi_port::ListenerAsk::queryable(
                                Locality::Any,
                                false,
                                false,
                                crate::tests::answering(engine, move |_query, out| {
                                    out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                        key,
                                        key.as_bytes(),
                                    ))
                                    .expect("a reply on a key under the query's");
                                }),
                            ),
                        )
                        .expect("the engine has queryables in this build");
                }
                members_know_each_other(&turns, &first, &second);
                let mut opts = QueryOptions::get();
                opts.allowed_destination = Locality::Any;
                opts.timeout_ms = 3_000;
                let (issued, seen) = ask_with(&first, "demo/group/*", &opts, None);
                assert!(issued.is_ok(), "{told:?}: {issued:?}");
                turns.until("the get to end", || seen.lock().ended);
                let mut answered: Vec<String> = seen
                    .lock()
                    .replies
                    .iter()
                    .map(|(_, key, _)| key.clone())
                    .collect();
                answered.sort();
                assert_eq!(answered, expected, "{told:?}");
                SessionDrive::close(&*second);
                SessionDrive::close(&*first);
            }
        });
    }

    /// One entry of a get's report: its link's slot, its node and what became of the send.
    #[cfg(feature = "link-report")]
    type MemberNoted = (
        Option<wz_session_core::link_restriction::LinkSlot>,
        Option<wz_session_core::session_zid::SessionZid>,
        wz_session_core::link_report::LinkOutcome,
    );

    /// A report of a get's sends that notes a group once for each of its members.
    #[cfg(feature = "link-report")]
    #[derive(Debug, Default)]
    struct ByMember(Mutex<Vec<MemberNoted>>);

    #[cfg(feature = "link-report")]
    impl wz_session_core::link_report::LinkReport for ByMember {
        fn note(
            &self,
            slot: Option<wz_session_core::link_restriction::LinkSlot>,
            node: Option<&wz_session_core::session_zid::SessionZid>,
            outcome: wz_session_core::link_report::LinkOutcome,
        ) -> Option<usize> {
            let mut noted = self.0.lock();
            noted.push((slot, node.copied(), outcome));
            Some(noted.len() - 1)
        }

        fn settle(&self, entry: usize, outcome: wz_session_core::link_report::LinkOutcome) {
            if let Some(noted) = self.0.lock().get_mut(entry) {
                noted.2 = outcome;
            }
        }

        fn by_member(&self) -> bool {
            true
        }
    }

    /// A get to every node asked of the group, with a report that notes a group by its members,
    /// has one entry for each member the group's table holds, by the member's id with the group's
    /// slot, sent. The CONTROL is both members' replies. Turned red by a group noted once whatever
    /// the report asks (`ReportedLegs::note_group_of`), or by members read off no table
    /// (`MemberIds for GroupFace`, `MulticastDispatcher::member_zid_at`). Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[cfg(feature = "link-report")]
    #[test]
    fn a_gets_report_names_each_member_of_its_group_where_asked() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use wz_capi_port::PeerLists as _;
            use wz_session_core::link_report::LinkOutcome;

            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            let third = turns
                .open(&network, 3, member_config(3, GROUP))
                .expect("the third joins");
            // Each member answers on a key of its own, so the get's consolidation keeps both.
            let answers_on = |engine: &EngineHold<WorldMember>, key: &'static str| {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::queryable(
                            Locality::Remote,
                            false,
                            false,
                            crate::tests::answering(engine, move |_query, out| {
                                out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                    key,
                                    key.as_bytes(),
                                ))
                                .expect("a reply on a key under the query's");
                            }),
                        ),
                    )
                    .expect("the engine has queryables in this build");
            };
            answers_on(&second, "demo/group/two");
            answers_on(&third, "demo/group/three");
            let knows = |engine: &WorldMember, others: [u8; 2]| {
                let zids = engine.group_member_zids();
                others.iter().all(|member| zids.contains(&vec![*member; 4]))
            };
            turns.until("every member to list the others", || {
                knows(&first, [2, 3]) && knows(&second, [1, 3]) && knows(&third, [1, 2])
            });

            let report = ByMember::default();
            let mut opts: wz_session_core::query_options::QueryOptionsOf<'_> = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            opts.timeout_ms = 3_000;
            let opts = opts.with_link_report(&report);
            let (issued, seen) = ask_with(&first, "demo/group/*", &opts, None);
            assert_eq!(issued, Ok(1), "one leg, the group");
            turns.until("the get to end", || seen.lock().ended);
            assert_eq!(seen.lock().replies.len(), 2, "CONTROL: both members answer");
            let noted = report.0.lock().clone();
            assert_eq!(noted.len(), 2, "one entry for each member: {noted:?}");
            assert!(
                noted
                    .iter()
                    .all(|entry| entry.0 == noted[0].0 && entry.2 == LinkOutcome::Sent),
                "the group's slot and its outcome: {noted:?}"
            );
            let mut nodes: Vec<_> = noted
                .iter()
                .filter_map(|entry| entry.1.map(|node| node.as_slice().to_vec()))
                .collect();
            nodes.sort();
            assert_eq!(nodes, vec![vec![2u8; 4], vec![3u8; 4]]);
            SessionDrive::close(&*third);
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get addressed to a member of the group that no link reaches, falling back to the groups,
    /// is asked of the group and handed that member's reply alone, ending at that member's Final;
    /// the other member's reply and Final, sent on the same group and first (the addressed member
    /// answers late), are dropped. The CONTROLs are the same get with no fallback, which asks
    /// nobody, and a get addressed to no node, which both members answer. Turned red by a fallback
    /// leg not narrowed to its node (`Session::issue_order`, `admit_answers_only_of`), by a reply
    /// or a Final admitted without the member it came from (`DirectSink::sender`), or by a group
    /// asked that does not hold the node (`GroupFace::holds_member`). Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[cfg(feature = "get-to-peer")]
    #[test]
    fn a_get_to_a_node_no_link_reaches_falls_back_to_its_group_and_takes_its_answer_alone() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use wz_capi_port::PeerLists as _;
            use wz_session_core::peer_target::NodeFallback;

            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            // Each turn steps the members in the order they opened, so the third answers and sends its
            // Final before the addressed second does. Each answers on a key of its own, so a get that
            // consolidates keeps both.
            let third = turns
                .open(&network, 3, member_config(3, GROUP))
                .expect("the third joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            let answers_on = |engine: &EngineHold<WorldMember>, key: &'static str| {
                engine
                    .declare_entity_on_wire(
                        "demo/group/**",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::queryable(
                            Locality::Remote,
                            false,
                            false,
                            crate::tests::answering(engine, move |_query, out| {
                                out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                    key,
                                    key.as_bytes(),
                                ))
                                .expect("a reply on a key under the query's");
                            }),
                        ),
                    )
                    .expect("the engine has queryables in this build");
            };
            answers_on(&second, "demo/group/two");
            answers_on(&third, "demo/group/three");
            let knows = |engine: &WorldMember, others: [u8; 2]| {
                let zids = engine.group_member_zids();
                others.iter().all(|member| zids.contains(&vec![*member; 4]))
            };
            turns.until("every member to list the others", || {
                knows(&first, [2, 3]) && knows(&second, [1, 3]) && knows(&third, [1, 2])
            });
            let addressed = |fallback| {
                let mut opts = QueryOptions::get()
                    .with_target_peer([2u8; 4])
                    .with_node_fallback(fallback);
                opts.allowed_destination = Locality::Remote;
                opts.timeout_ms = 3_000;
                opts
            };

            let (issued, seen) = ask_with(
                &first,
                "demo/group/*",
                &addressed(NodeFallback::Nothing),
                None,
            );
            assert_eq!(issued, Ok(0), "CONTROL: no fallback, no link: nobody asked");
            turns.until("the unasked get to end", || seen.lock().ended);
            assert!(seen.lock().replies.is_empty());

            let (issued, seen) = ask(&first, "demo/group/*");
            assert_eq!(issued, Ok(1), "CONTROL: one leg, the group");
            turns.until("the get to every node to end", || seen.lock().ended);
            assert_eq!(
                seen.lock().replies.len(),
                2,
                "CONTROL: both members answer a get to every node"
            );

            let (issued, seen) = ask_with(
                &first,
                "demo/group/*",
                &addressed(NodeFallback::Groups),
                None,
            );
            assert_eq!(issued, Ok(1), "one leg: the group that holds the node");
            turns.until("the fallback's leg to end", || seen.lock().ended);
            assert_eq!(
                seen.lock().replies,
                vec![(
                    ReplyKind::Put,
                    "demo/group/two".to_owned(),
                    b"demo/group/two".to_vec()
                )],
                "the addressed member's reply alone"
            );
            SessionDrive::close(&*third);
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get addressed to a member of the group that no link reaches, falling back to the groups
    /// for every member's answers, is asked of the group and handed the reply of each member,
    /// ending at both members' Finals, the late addressed member's among them. The CONTROL is the
    /// same get falling back to the addressed member alone, which takes its reply alone. Turned
    /// red by a leg narrowed to its node (`admit_answers_only_of` of `Reach::answers_only_of`), or
    /// owed the node's Final alone (`GroupFace::finals_of`), which ends the get before the late
    /// member answers. Run under each seed of `SEEDS`, every member stepped by the test's turns.
    #[cfg(feature = "get-to-peer")]
    #[test]
    fn a_get_to_a_node_that_falls_back_for_every_member_takes_each_members_answer() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use wz_capi_port::PeerLists as _;
            use wz_session_core::peer_target::NodeFallback;

            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            let third = turns
                .open(&network, 3, member_config(3, GROUP))
                .expect("the third joins");
            // Each turn steps the members in the order they opened, so the member that is not
            // addressed answers last, and a get owed the addressed member's Final alone ends before
            // its reply.
            let answers_on = |engine: &EngineHold<WorldMember>, key: &'static str| {
                engine
                    .declare_entity_on_wire(
                        "demo/group/**",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::queryable(
                            Locality::Remote,
                            false,
                            false,
                            crate::tests::answering(engine, move |_query, out| {
                                out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                    key,
                                    key.as_bytes(),
                                ))
                                .expect("a reply on a key under the query's");
                            }),
                        ),
                    )
                    .expect("the engine has queryables in this build");
            };
            answers_on(&second, "demo/group/two");
            answers_on(&third, "demo/group/three");
            let knows = |engine: &WorldMember, others: [u8; 2]| {
                let zids = engine.group_member_zids();
                others.iter().all(|member| zids.contains(&vec![*member; 4]))
            };
            turns.until("every member to list the others", || {
                knows(&first, [2, 3]) && knows(&second, [1, 3]) && knows(&third, [1, 2])
            });
            let addressed = |fallback| {
                let mut opts = QueryOptions::get()
                    .with_target_peer([2u8; 4])
                    .with_node_fallback(fallback);
                opts.allowed_destination = Locality::Remote;
                opts.timeout_ms = 3_000;
                opts
            };
            let keys = |seen: &SeenByLegs| {
                let mut keys: Vec<_> = seen
                    .lock()
                    .replies
                    .iter()
                    .map(|(_, key, _)| key.clone())
                    .collect();
                keys.sort();
                keys
            };

            let (issued, seen) = ask_with(
                &first,
                "demo/group/*",
                &addressed(NodeFallback::Groups),
                None,
            );
            assert_eq!(
                issued,
                Ok(1),
                "CONTROL: one leg, the group that holds the node"
            );
            turns.until("the node's fallback to end", || seen.lock().ended);
            assert_eq!(
                keys(&seen),
                vec!["demo/group/two".to_owned()],
                "CONTROL: the addressed member's reply alone"
            );

            let (issued, seen) = ask_with(
                &first,
                "demo/group/*",
                &addressed(NodeFallback::GroupsEveryMember),
                None,
            );
            assert_eq!(issued, Ok(1), "one leg: the group that holds the node");
            turns.until("every member's fallback to end", || seen.lock().ended);
            assert_eq!(
                keys(&seen),
                vec!["demo/group/three".to_owned(), "demo/group/two".to_owned()],
                "every member's reply"
            );
            SessionDrive::close(&*third);
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get whose token is cancelled between two of its issue's steps, after the first hold began
    /// its row (the session's own queryables' leg, held there) and before its group's, is ended by
    /// the cancel, and the issue stops at the group's hold, which finds the get's row no longer
    /// standing: the call answers the legs issued (none), the get's callback is let go of before it
    /// returns, and the member is asked nothing. The CONTROL is a get of no token asked after it,
    /// which the member answers. Turned red by an issue that asks the group after the cancel (the
    /// member counts a query), or that reads the ended row as a want of room (the settle of
    /// `Session::issue_order`'s groups; the call answers `GroupsPastBound`). Run under each seed of
    /// `SEEDS`, both members stepped by the test's turns.
    #[cfg(all(feature = "std", feature = "local-queryable"))]
    #[test]
    fn a_get_cancelled_between_its_links_and_its_groups_asks_no_group() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use wz_capi_port::cancellation::{CancellationToken, TokenRef};

        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            // The first asks its own queryables too, whose leg is held, and the row begun, in the
            // issue's first hold, before the cancel.
            let config = member_config(1, GROUP);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_local_queryable(wz_session_core::policy::LocalQueryable::On)
                .expect("a build carrying local-queryable admits it on");
            let first = turns
                .open_under(&network, 1, config, policy)
                .expect("the first joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            let asked = Arc::new(AtomicUsize::new(0));
            let counts = Arc::clone(&asked);
            second
                .declare_entity_on_wire(
                    "demo/group/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&second, move |query, out| {
                            counts.fetch_add(1, SeqCst);
                            out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                query.keyexpr,
                                b"answer",
                            ))
                            .expect("a reply on the query's own key");
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            members_know_each_other(&turns, &first, &second);

            let token = CancellationToken::new().expect("a token place is free");
            let cancels = token.clone();
            first
                .takes
                .mid_issue
                .set(Box::new(move || cancels.cancel_without_waiting()));
            let (issued, seen) = ask_under(
                &first,
                "demo/group/cancelled",
                Locality::Any,
                Some(TokenRef::shared(token.clone())),
            );
            assert!(
                token.is_cancelled(),
                "CONTROL: the cancel ran inside the issue"
            );
            assert_eq!(issued, Ok(0), "no leg was issued before the cancel");
            assert!(
                seen.lock().ended,
                "the cancel let the get's callback go before the call returned"
            );
            assert_eq!(token.active(), 0);

            let (issued, later) = ask(&first, "demo/group/later");
            assert_eq!(issued, Ok(1), "CONTROL: one leg, the group");
            turns.until("the later get to end", || later.lock().ended);
            assert_eq!(
                later.lock().replies.len(),
                1,
                "CONTROL: the member answered the later get"
            );
            // Anything the cancelled get had written reached the member before the later get's
            // answer came back, and the clock's 100 ms more of turns give a write that might trail it
            // its time.
            turns.for_ms(100);
            assert_eq!(
                asked.load(SeqCst),
                1,
                "the member was asked the later get alone"
            );
            assert!(seen.lock().replies.is_empty());
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get's leg to a group holds the group row's send place, as a put's leg does, before it
    /// takes the session and writes the query, and the get is answered as before. Turned red by a
    /// leg written through the join's stage with the row's place not held
    /// (`Session::issue_order`). Run under each seed of `SEEDS`, both members stepped by the
    /// test's turns.
    #[test]
    fn a_gets_leg_to_a_group_holds_the_group_rows_send_place() {
        use std::sync::atomic::Ordering::Relaxed;

        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let (first, second) =
                two_world_members(&turns, &network, |member| member_config(member, GROUP));
            serve(&second, "demo/group/**", b"through-the-held-place");
            members_know_each_other(&turns, &first, &second);

            let held = first.takes.group_places_held.load(Relaxed);
            let (issued, seen) = ask(&first, "demo/group/ask");
            assert_eq!(issued, Ok(1), "one leg: the group");
            assert_eq!(
                first.takes.group_places_held.load(Relaxed),
                held + 1,
                "the group's leg held its row's send place once"
            );
            turns.until("the leg to end", || seen.lock().ended);
            assert_eq!(seen.lock().replies.len(), 1, "the member's answer");
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get of the group alone, whose issue hands out what its holds ended between its first hold
    /// and the group's (`Takes::hands_out_mid_issue`), stands through them: the issue owes the get a leg of its own from the first hold until its
    /// groups were asked (`registry::ISSUE_PLACE`), the member is asked, and its reply and Final
    /// end the get. The CONTROL is the hand-out, which runs inside the issue. Turned red by an
    /// issue whose first hold leaves the row owed nothing before its group is asked
    /// (`Session::issue_order`): the hand-out retires the get, the group is asked of no row, and the
    /// get ends with no reply. Run under each seed of `SEEDS`, both members stepped by the test's
    /// turns.
    #[cfg(feature = "std")]
    #[test]
    fn a_get_of_the_group_handed_out_between_its_issues_holds_is_answered_by_the_member() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let (first, second) =
                two_world_members(&turns, &network, |member| member_config(member, GROUP));
            serve(&second, "demo/group/**", b"answer-past-the-hand-out");
            members_know_each_other(&turns, &first, &second);

            let handed = Arc::new(AtomicUsize::new(0));
            let counts = Arc::clone(&handed);
            first.takes.mid_issue.set(Box::new(move || {
                counts.fetch_add(1, SeqCst);
            }));
            first.takes.hands_out_mid_issue.store(true, SeqCst);
            let (issued, seen) = ask(&first, "demo/group/ask");
            first.takes.hands_out_mid_issue.store(false, SeqCst);
            assert_eq!(
                handed.load(SeqCst),
                1,
                "CONTROL: the hand-out ran inside the issue"
            );
            assert_eq!(issued, Ok(1), "one leg: the group");
            turns.until("the get to end", || seen.lock().ended);
            assert_eq!(
                seen.lock().replies,
                vec![(
                    ReplyKind::Put,
                    "demo/group/ask".to_owned(),
                    b"answer-past-the-hand-out".to_vec()
                )],
                "the member's answer reached the get"
            );
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get of the group whose member leaves between the issue's first hold, of a group of two
    /// members, and the group's write, is owed the Final of the member left alone: the members are
    /// counted in the hold that writes to them (`Session::issue_order`), so the get ends with that
    /// member's answer and Final, long before its deadline. The CONTROL is the leave, which the
    /// asker heard inside the issue. Turned red by Finals counted in the first hold: the get waits
    /// for the gone member's Final until its deadline, past the test's wait. Run under each seed
    /// of `SEEDS`, every member stepped by the test's turns.
    #[cfg(feature = "std")]
    #[test]
    fn a_get_of_the_group_a_member_leaves_before_its_write_ends_with_the_members_left() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
            use wz_capi_port::PeerLists;

            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            let third = turns
                .open(&network, 3, member_config(3, GROUP))
                .expect("the third joins");
            serve(&second, "demo/group/**", b"from-the-staying");
            turns.until("every member to list the others", || {
                [&first, &second, &third]
                    .iter()
                    .all(|member| member.group_member_zids().len() == 2)
            });

            /// The steps the asker takes at most to read the third's Close.
            const STEPS: usize = 16;
            let left = Arc::new(AtomicBool::new(false));
            let (asker, tells) = (first.clone(), Arc::clone(&left));
            first.takes.mid_issue.set(Box::new(move || {
                SessionDrive::close(&*third);
                for _ in 0..STEPS {
                    if asker.group_member_zids() == [vec![2u8; 4]] {
                        break;
                    }
                    SessionDrive::step_once(&*asker, 0).expect("no read task steps a member");
                }
                assert_eq!(asker.group_member_zids(), [vec![2u8; 4]]);
                tells.store(true, SeqCst);
            }));
            let mut opts = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            opts.timeout_ms = 60_000;
            let (issued, seen) = ask_with(&first, "demo/group/ask", &opts, None);
            assert!(
                left.load(SeqCst),
                "CONTROL: the third left inside the issue"
            );
            assert_eq!(issued, Ok(1), "one leg: the group");
            turns.until("the get to end with the staying member's Final", || {
                seen.lock().ended
            });
            assert_eq!(
                seen.lock().replies,
                vec![(
                    ReplyKind::Put,
                    "demo/group/ask".to_owned(),
                    b"from-the-staying".to_vec()
                )],
                "the staying member's answer"
            );
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A get of the group ends once each member that stands answered it, whichever way another left with
    /// the get unanswered: by its Close, or at its lease's end. The Final of the member that left is lost
    /// on the way, which stands for one it never sent. The CONTROL is the get before that: owed still.
    /// Turned red by a get that waits to its deadline, past the test's wait, for a member that left
    /// (`DirectSink::retract_rows`). Run under each seed of `SEEDS`, every member stepped by the
    /// test's turns.
    #[test]
    fn a_get_of_the_group_ends_without_the_member_that_left_unanswered() {
        use wz_capi_port::PeerLists;
        /// A query, and in a build that has them the tokens alive.
        const KINDS: usize = 1 + cfg!(feature = "liveliness-get") as usize;
        each_seed(|seed| {
            for (closes, kind) in [true, false]
                .into_iter()
                .flat_map(|closes| (0..KINDS).map(move |kind| (closes, kind)))
            {
                let run = format!("closes {closes}, kind {kind}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let [first, second, third] = [1u8, 2, 3].map(|member| {
                    turns
                        .open(&network, member, member_config(member, GROUP))
                        .expect("the member joins")
                });
                serve(&second, "demo/group/**", b"from-the-staying");
                turns.until("every member to list the others", || {
                    [&first, &second, &third]
                        .iter()
                        .all(|member| member.group_member_zids().len() == 2)
                });
                turns.for_ms(200);
                let lost = [(3, 1), (3, 2)];
                network.unheard.lock().unwrap().extend(lost);

                let mut opts = QueryOptions::get();
                opts.allowed_destination = Locality::Remote;
                opts.timeout_ms = 60_000;
                let of = match kind {
                    0 => wz_capi_port::GetOf::Query(opts.ask()),
                    _ => wz_capi_port::GetOf::tokens(60_000),
                };
                let seen = Arc::new(Mutex::new(Seen::default()));
                let issued = ask_of(&first, "demo/group/ask", of, None, &seen);
                assert_eq!(issued, Ok(1), "{run}: one leg: the group");
                turns.for_ms(500);
                assert_eq!(first.group_member_zids().len(), 2, "CONTROL: {run}");
                assert!(!seen.lock().ended, "CONTROL: {run}: owed still");
                if closes {
                    network.unheard.lock().unwrap().clear();
                    SessionDrive::close(&*third);
                }
                let end = format!("the get to end with the staying member's Final: {run}");
                turns.until(&end, || seen.lock().ended);
                assert_eq!(first.group_member_zids(), [vec![2u8; 4]], "{run}");
                let replies = core::mem::take(&mut seen.lock().replies);
                let (cuts, answers): (Vec<_>, Vec<_>) =
                    (replies.into_iter()).partition(|(kind, ..)| *kind == ReplyKind::Err);
                assert_eq!(
                    answers.len(),
                    usize::from(kind == 0),
                    "{run}: the staying one's"
                );
                let tells = wz_session_core::policy::SessionPolicy::defaults();
                let told = usize::from(tells.get_tells_cut_short());
                assert_eq!(cuts.len(), told, "{run}: told that one said no end");
                if !closes {
                    SessionDrive::close(&*third);
                }
                SessionDrive::close(&*second);
                SessionDrive::close(&*first);
            }
        });
    }

    /// A get of a group of many members is owed one Final by each: a member that says its Final twice
    /// takes no other's, and the get ends once the last that owes leaves, unanswered, from whichever row
    /// of the members' it stood at. The CONTROL is the get before: owed still. Turned red by a Final read
    /// off the group's count alone (`ControlParts::member_said`), which ends the get at the one said
    /// twice, or by a member of a later row taken as one that may owe (`LegColumn::member_owes`), which
    /// leaves it to its deadline. Run under each seed of `SEEDS`.
    #[cfg(any(
        feature = "threads",
        all(feature = "liveliness", feature = "multicast-beside-unicast")
    ))]
    #[test]
    fn a_get_of_many_members_is_owed_one_final_by_each() {
        use crate::tests::group_wire::{beacon, hand_in, walk_datagram};
        use wz_session_core::frame_encode::encode_frame_with_response_final;
        use wz_session_core::handshake_encode::encode_multicast_close_into_slice;
        use wz_session_core::network_message::NetworkMessage;
        /// The members beside the asker, by their numbers: the last stands at the 30th row.
        const MEMBERS: core::ops::RangeInclusive<u8> = 2..=31;
        const LEAVES: u8 = 31;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let asker = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            for member in MEMBERS {
                hand_in(&network, 1, member, &beacon(member));
                turns.for_ms(1);
            }
            let stand = || wz_capi_port::PeerLists::group_member_zids(&*asker).len();
            assert_eq!(stand(), MEMBERS.count(), "CONTROL: each is met");
            let mut opts = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            opts.timeout_ms = 60_000;
            let (issued, seen) = ask_with(&asker, "demo/group/ask", &opts, None);
            assert_eq!(issued, Ok(1), "one leg: the group");
            turns.for_ms(5);
            let mut asked = None;
            for (_, datagram) in network.datagrams.lock().unwrap().iter() {
                walk_datagram(datagram, |message| {
                    if let Some(NetworkMessage::Request(request)) = message {
                        asked = Some(request.rid);
                    }
                });
            }
            let asked = asked.expect("the query left");
            let says = |member: u8, sn: u64| {
                let end = wz_session_core::query::response_final_for(asked);
                let frame = encode_frame_with_response_final(sn, end, true);
                hand_in(&network, 1, member, &frame);
                turns.for_ms(1);
                seen.lock().ended
            };
            for member in MEMBERS.filter(|member| *member != LEAVES) {
                assert!(!says(member, 0), "{member}: the last owes yet");
            }
            assert!(!says(*MEMBERS.start(), 1), "a Final said twice is one");
            let mut close = [0u8; 8];
            let len = encode_multicast_close_into_slice(&mut close).expect("a close");
            hand_in(&network, 1, LEAVES, &close[..len]);
            turns.for_ms(5);
            assert_eq!(stand(), MEMBERS.count() - 1, "it left");
            assert!(seen.lock().ended, "none that stands owes");
            SessionDrive::close(&*asker);
        });
    }

    /// A get of the group a member joins between the issue's first hold, of a group of one member,
    /// and the group's write, is owed the Finals of both: the members are counted in the hold that
    /// writes to them (`Session::issue_order`), so the get stands until the joined member's answer and
    /// Final come, in every order the three members are stepped. Where the other member, which has
    /// no queryable for the key and owes its Final alone, and the asker are stepped ahead of the
    /// joined one, a get owed the first count alone has ended by the joined member's answer, and
    /// the answer comes to no get. The members run on a simulated clock and are stepped by the test
    /// alone, so no stall of the host reads as a lost answer. The CONTROL is the join, which the
    /// asker heard inside the issue. Turned red by Finals counted in the first hold.
    #[test]
    fn a_get_of_the_group_a_member_joins_before_its_write_is_owed_the_joined_members_final() {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            a_get_a_member_joins_before_its_write(order);
        }
    }

    /// Step each of `members` once in `order` and move `clock` on, until `done`: at most as many
    /// times as a lost answer is named by, well inside the members' lease and the get's deadline.
    fn step_until(
        what: &str,
        members: [&EngineHold<WorldMember>; 3],
        order: [usize; 3],
        clock: &SetClock,
        done: impl Fn() -> bool,
    ) {
        for _ in 0..256 {
            if done() {
                return;
            }
            for at in order {
                SessionDrive::step_once(&**members[at], 0).expect("no read task steps a member");
            }
            clock
                .0
                .fetch_add(5_000, std::sync::atomic::Ordering::SeqCst);
        }
        panic!("{what} did not come in the order {order:?}");
    }

    /// The get of [`a_get_of_the_group_a_member_joins_before_its_write_is_owed_the_joined_members_final`],
    /// its members stepped in `order`: the asker, the member it knew and the one that joins.
    fn a_get_a_member_joins_before_its_write(order: [usize; 3]) {
        use wz_capi_port::PeerLists;

        let sim = Sim::new(7);
        let clock = sim.clock();
        let network = Arc::new(Network::default());
        let first =
            open_in_world(&network, 1, sim.clock(), sim.entropy()).expect("the first joins");
        let second =
            open_in_world(&network, 2, sim.clock(), sim.entropy()).expect("the second joins");
        // Only two are there to step: the second stands in the third's turn as well.
        step_until(
            "each member to list the other",
            [&first, &second, &second],
            order,
            &clock,
            || {
                first.group_member_zids() == [vec![2u8; 4]]
                    && second.group_member_zids() == [vec![1u8; 4]]
            },
        );

        let seen = Arc::new(Mutex::new(Seen::default()));
        let joined = Arc::new(Mutex::new(None));
        let (stack, asker, staying, keeps) = (
            Arc::clone(&network),
            first.clone(),
            second.clone(),
            Arc::clone(&joined),
        );
        let (hook_clock, entropy) = (sim.clock(), sim.entropy());
        first.takes.mid_issue.set(Box::new(move || {
            let third =
                open_in_world(&stack, 3, hook_clock.clone(), entropy).expect("the third joins");
            third
                .declare_entity_on_wire(
                    "demo/group/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&third, |query, out| {
                            out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                query.keyexpr,
                                b"from-the-joined",
                            ))
                            .expect("a reply on the query's own key");
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            step_until(
                "the asker and the third to list each other",
                [&asker, &staying, &third],
                order,
                &hook_clock,
                || {
                    asker.group_member_zids().len() == 2
                        && third.group_member_zids().contains(&vec![1u8; 4])
                },
            );
            *keeps.lock() = Some(third);
        }));
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 60_000;
        let issued = ask_into(&first, "demo/group/ask", &opts, None, &seen);
        let third = joined
            .lock()
            .take()
            .expect("CONTROL: the third joined inside the issue");
        assert_eq!(issued, Ok(1), "one leg: the group");
        step_until(
            "the get's end",
            [&first, &second, &third],
            order,
            &clock,
            || seen.lock().ended,
        );
        assert_eq!(
            seen.lock().replies,
            vec![(
                ReplyKind::Put,
                "demo/group/ask".to_owned(),
                b"from-the-joined".to_vec()
            )],
            "the joined member's answer reached the get in the order {order:?}"
        );
        SessionDrive::close(&*third);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }

    /// The members of a group whose gets lie each in the same row of its own session, every one of
    /// them asking before any was answered, are each answered by every other member once, whichever
    /// order they are stepped in: a member hears the answers to the others' gets as it hears its
    /// own, and takes none of them for its own. Turned red by a group's Requests carrying the ids
    /// a link's do (`wz_session_core::wire_id::RequestNames`), which every session draws alike: the
    /// answers to another's get then reach the first one that asked and spend the Finals it is owed.
    #[test]
    fn the_gets_members_of_a_group_ask_at_once_are_each_answered_their_own_answers() {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let sim = Sim::new(7);
            let (clock, network) = (sim.clock(), Arc::new(Network::default()));
            let members = three_answering_members(&sim, &network, order);
            let asked = members
                .each_ref()
                .map(|member| ask_every_answer(member, "demo/group/*"));
            for (issued, _) in &asked {
                assert_eq!(*issued, Ok(1), "one leg: the group");
            }
            step_until("every get's end", members.each_ref(), order, &clock, || {
                asked.iter().all(|(_, seen)| seen.lock().ended)
            });
            for (at, (_, seen)) in asked.iter().enumerate() {
                assert_eq!(
                    answers_of(seen),
                    (0..3).filter(|other| *other != at).collect::<Vec<_>>(),
                    "the answers to member {at}'s get in the order {order:?}"
                );
            }
            for member in members.iter().rev() {
                SessionDrive::close(&**member);
            }
        }
    }

    /// A get of the group is asked of it though another member's get, in the same row of its own
    /// session, is answered between the issue's first hold and the group's write: the member that
    /// asks hears those answers while its get owes the issue's own leg alone. The CONTROL is the
    /// other member's get, which ended inside the issue. Turned red by a Final of another member's
    /// get taken for the issue's leg: the get is over before the group is asked, its caller told of
    /// no refusal and no member asked.
    #[test]
    fn a_get_of_the_group_is_asked_though_another_members_ends_before_its_write() {
        for order in [[0, 1, 2], [2, 1, 0]] {
            let sim = Sim::new(7);
            let (clock, network) = (sim.clock(), Arc::new(Network::default()));
            let members = three_answering_members(&sim, &network, order);
            let (others, theirs) = ask_every_answer(&members[2], "demo/group/*");
            assert_eq!(others, Ok(1), "one leg: the group");
            let (stepped, ended, hook_clock) = (members.clone(), Arc::clone(&theirs), sim.clock());
            members[0].takes.mid_issue.set(Box::new(move || {
                step_until(
                    "the other member's get to end",
                    stepped.each_ref(),
                    order,
                    &hook_clock,
                    || ended.lock().ended,
                );
                for member in &stepped {
                    SessionDrive::step_once(&**member, 0).expect("no read task steps a member");
                }
            }));
            let (issued, seen) = ask_every_answer(&members[0], "demo/group/*");
            assert_eq!(
                answers_of(&theirs),
                [0, 1],
                "CONTROL: the other member's get ended inside the issue"
            );
            assert_eq!(issued, Ok(1), "one leg: the group");
            step_until("the get's end", members.each_ref(), order, &clock, || {
                seen.lock().ended
            });
            assert_eq!(
                answers_of(&seen),
                [1, 2],
                "every other member was asked, in the order {order:?}"
            );
            for member in members.iter().rev() {
                SessionDrive::close(&**member);
            }
        }
    }

    /// Three members of a group of `sim`'s world, each with a queryable of `demo/group/**` that
    /// answers on `demo/group/<its place here>`, once each lists the two others.
    fn three_answering_members(
        sim: &Sim,
        network: &Arc<Network>,
        order: [usize; 3],
    ) -> [EngineHold<WorldMember>; 3] {
        use wz_capi_port::PeerLists;

        let members = [1, 2, 3].map(|member| {
            open_in_world(network, member, sim.clock(), sim.entropy()).expect("a member joins")
        });
        for (member, keyexpr) in
            members
                .iter()
                .zip(["demo/group/0", "demo/group/1", "demo/group/2"])
        {
            member
                .declare_entity_on_wire(
                    "demo/group/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(member, move |_, out| {
                            out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                keyexpr, b"answer",
                            ))
                            .expect("a reply on a key of the query's");
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
        }
        step_until(
            "every member to list the others",
            members.each_ref(),
            order,
            &sim.clock(),
            || {
                members
                    .iter()
                    .all(|member| member.group_member_zids().len() == 2)
            },
        );
        members
    }

    /// Ask the peers of `member` on `keyexpr`, every answer handed as it comes, with a deadline no
    /// test reaches.
    fn ask_every_answer(
        member: &EngineHold<WorldMember>,
        keyexpr: &str,
    ) -> (Result<usize, Refusal>, SeenByLegs) {
        let mut opts = QueryOptions::get()
            .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 60_000;
        ask_with(member, keyexpr, &opts, None)
    }

    /// The members whose answers `seen` holds, by their places of [`three_answering_members`], in
    /// their order, one that answered twice twice.
    fn answers_of(seen: &SeenByLegs) -> Vec<usize> {
        let mut from: Vec<usize> = seen
            .lock()
            .replies
            .iter()
            .map(|(_, keyexpr, _)| {
                keyexpr
                    .strip_prefix("demo/group/")
                    .and_then(|place| place.parse().ok())
                    .expect("a member's own key")
            })
            .collect();
        from.sort_unstable();
        from
    }

    /// The Final a member owes a get it has no queryable for, made by its read while another
    /// thread holds its group's row's send place, is kept in its query's row: the walk after the
    /// query's record tries the place, finds it held and leaves the Final owed
    /// (`Session::send_owed_at`), so it is neither sent nor dropped while the place is held, and
    /// leaves at the member's next step once that thread lets go of it: the get ends with it, long
    /// before its deadline would end it. The other member's beacons, read while the place is held,
    /// owe the read no send, so no step waits for the place. Turned red by a Final sent past the
    /// held place, or one dropped or left in its row once the place is free (`keep_final`,
    /// `Session::write_owed`), or by a step that waits for the place once a member's JOIN re-armed
    /// its due (`GroupPump::owes_sends`) or ended the last ask (`GroupNotes::end_ask`), which the
    /// other thread, holding it no longer than `HELD_NS`, lets go of so the test says it. Run under
    /// each seed of `SEEDS`, both members stepped by the test's turns; the other thread only holds
    /// the place.
    #[cfg(all(
        feature = "threads",
        feature = "std",
        feature = "queryable",
        not(wz_one_lock)
    ))]
    #[test]
    fn a_final_owed_while_the_groups_place_is_held_leaves_once_it_is_let_go() {
        use std::sync::atomic::Ordering::Relaxed;

        use wz_host_sync::Parker;

        /// The most the place is held, of the host's time: past any run in which no step waits.
        const HELD_NS: u64 = 60_000_000_000;

        /// Lets go of the place as it is dropped, however the closure that holds it ends, so the
        /// thread that holds the place never outlives it.
        struct LetsGo<'a>(&'a Parker);

        impl Drop for LetsGo<'_> {
            fn drop(&mut self) {
                self.0.unpark();
            }
        }

        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            // The first beacons every 100 ms. No beacon of the second's own falls due while the
            // test runs: a step at its own beacon waits for the place before it reads
            // (`a_beacon_due_while_the_groups_place_is_held_...`).
            let (first, second) = two_world_members(&turns, &network, |member| {
                let mut config = member_config(member, GROUP);
                if member == 2 {
                    config.groups[0].profile.lease_ms = 180_000;
                    config.groups[0].profile.join_interval_ms = 60_000;
                }
                config
            });
            members_know_each_other(&turns, &first, &second);
            // The second asks the first for what it declared as soon as those that stood may be met, and
            // the first answers, and no JOIN of the opening falls due while the place is held.
            turns.for_ms(super::OPENING_MS);

            let (held, released) = (Parker::new(), Parker::new());
            let waited_out = core::sync::atomic::AtomicBool::new(false);
            let seen = std::thread::scope(|threads| {
                let let_go = LetsGo(&released);
                let engine: &WorldMember = &second;
                let holder = threads.spawn(|| {
                    let answer = engine.holding_the_group_place(|| {
                        held.unpark();
                        waited_out.store(!released.park_timeout_ns(HELD_NS), Relaxed);
                    });
                    // Woken too where there was no place to hold, which the join below tells.
                    held.unpark();
                    answer
                });
                held.park();

                let waits = second.takes.group_step_waits.load(Relaxed);
                // Two of the first's beacons: the second reads the first of them, whose JOIN
                // re-arms its due, before the query comes.
                let beacons = network.beacons_of(1);
                turns.until("two beacons of the first", || {
                    network.beacons_of(1) >= beacons + 2
                });
                assert!(
                    !waited_out.load(Relaxed),
                    "seed {seed:#x}: a step stood behind the thread that held the place"
                );
                let tries = second.takes.owed_place_waits.load(Relaxed);
                let (issued, seen) = ask(&first, "demo/group/unserved");
                assert_eq!(issued, Ok(1), "one leg: the group");
                // The try is the witness that the Final was made and is owed.
                turns.until("the second's walk to try the Final it owes", || {
                    second.takes.owed_place_waits.load(Relaxed) > tries
                });
                // Steps enough for a Final sent past the hold to have reached the first.
                turns.for_ms(20);
                assert!(
                    !seen.lock().ended,
                    "no Final leaves while the group's place is held"
                );
                assert_eq!(
                    second.takes.group_step_waits.load(Relaxed),
                    waits,
                    "no step of the second waited for the place: it owed no beacon"
                );
                drop(let_go);
                holder
                    .join()
                    .expect("the holder ends without a panic")
                    .expect("the second's group row holds its send part");
                seen
            });
            // Far inside the get's timeout (`ask_under`).
            turns.for_ms(100);
            assert!(
                seen.lock().ended,
                "the Final ended the leg, not the get's deadline"
            );
            assert!(seen.lock().replies.is_empty(), "a Final alone");
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// Whether `datagram` carries `payload` anywhere in it.
    fn carries(datagram: &[u8], payload: &[u8]) -> bool {
        datagram
            .windows(payload.len())
            .any(|window| window == payload)
    }

    /// A query a member's queryable keeps is answered later from the program's own call, with
    /// no step of the member between: the reply, and then the Final, are on the group by the time
    /// each call returns, written by the answering call as a put on the group is. A read waiting
    /// on the group's socket is not woken by an answer, so one left on the group's stage would
    /// leave only when that wait ends. The CONTROL is the kept query: nothing of its answer is on
    /// the group, and the asking leg stays open, until the program answers it. Run under each seed
    /// of `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_kept_query_answered_by_the_program_is_written_on_the_group_by_its_thread() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            let kept: Arc<Mutex<Option<QueryRow>>> = Arc::new(Mutex::new(None));
            let slot = Arc::clone(&kept);
            let reach = crate::EngineHold::downgrade(&second);
            second
                .declare_entity_on_wire(
                    "demo/group/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        QueryableSink::shared(
                            move |_query: &QueryRef<'_>,
                                  row: QueryRow,
                                  _queryable: wz_capi_port::QblId| {
                                let engine =
                                    reach.upgrade().expect("the session answering its query");
                                *slot.lock() =
                                    engine.keep_query(row).expect("room to keep the query");
                            },
                        ),
                    ),
                )
                .expect("the engine has queryables in this build");
            members_know_each_other(&turns, &first, &second);

            let (issued, seen) = ask(&first, "demo/group/kept");
            assert_eq!(issued, Ok(1), "one leg: the group");
            turns.until("the second's queryable to keep the query", || {
                kept.lock().is_some()
            });
            // No turn is made until both calls returned: nothing writes the second's datagrams but the
            // call that answers.
            let sent_by_second = || -> Vec<Vec<u8>> {
                network
                    .datagrams
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(member, _)| *member == 2)
                    .map(|(_, datagram)| datagram.clone())
                    .collect()
            };
            assert!(
                !sent_by_second()
                    .iter()
                    .any(|datagram| carries(datagram, b"kept-answer")),
                "CONTROL: a kept query sends nothing of its own accord"
            );
            assert!(
                !seen.lock().ended,
                "CONTROL: the leg waits for the kept query's Final"
            );

            let held = kept.lock().take().expect("the kept query");
            second
                .reply_query(
                    held,
                    "demo/group/kept",
                    &(&wz_session_core::query_sink::AnswerParts::keyed(
                        "demo/group/kept",
                        b"kept-answer",
                    ))
                        .into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                )
                .expect("the kept query has a route and its own key");
            let after_reply = sent_by_second();
            assert!(
                after_reply
                    .iter()
                    .any(|datagram| carries(datagram, b"kept-answer")),
                "the reply is on the group before the answering call returns"
            );
            second.release_query(held);
            assert_eq!(
                sent_by_second().len(),
                after_reply.len() + 1,
                "the Final is on the group before the release returns"
            );
            turns.until("the leg to end", || seen.lock().ended);
            assert_eq!(
                seen.lock().replies,
                vec![(
                    ReplyKind::Put,
                    "demo/group/kept".to_owned(),
                    b"kept-answer".to_vec()
                )]
            );
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }
}

/// The members of a group as a connectivity plane reads them: each a multicast transport of its
/// own, with one UDP link to the address its datagrams come from over the group, which a watcher
/// is told of as the member comes and as it goes.
#[cfg(feature = "connectivity")]
mod watched {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{PeerLists, SessionDrive};
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::link::LinkKind;

    use super::super::sim::each_seed;
    use super::{member_config, members_know_each_other, Network, Turns, GROUP};

    /// Each member's row is labelled by the group it came on, read off the config's group by the
    /// group's row: the endpoint that group was joined by, the kind of link its members are
    /// reached on, and whether its transports are shared-memory ones. A session joined to two
    /// groups, the second stated as shared memory, reads the one other member on each as a row of
    /// that group's, in the order of the groups' rows, and so do its snapshots. The CONTROL is the
    /// first group's row, plain. Turned red by a row labelled by another group than its own, or by
    /// the shared-memory flag of another (`GroupFaces::member_row`). Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[cfg(feature = "multicast-beside-unicast")]
    #[test]
    fn each_groups_members_rows_name_its_own_endpoint_kind_and_shm() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            // On a port of its own: this stack tells no group's datagrams apart.
            let shm_group = super::group_on(7448);
            let mut config = member_config(1, GROUP);
            let mut shm = config.groups[0].clone();
            shm.endpoint = shm_group.clone();
            shm.is_shm = true;
            config.groups.push(shm);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, config)
                .expect("the first joins both groups");
            assert_eq!(network.joins_of(1), 2, "the stack joined both groups");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            let rows = || {
                (0..)
                    .map_while(|at| wz_capi_port::SessionApi::face_link_at(&*first, at))
                    .map(|(row, texts)| {
                        let endpoint = row.group_endpoint(&texts).map(str::to_owned);
                        (row.zid[0], endpoint, row.kind, row.is_shm)
                    })
                    .collect::<Vec<_>>()
            };
            turns.until("the second to stand on both of the first's groups", || {
                rows().len() == 2
            });
            assert_eq!(
                rows(),
                [
                    (2, Some(GROUP.to_owned()), Some(LinkKind::Udp), false),
                    (2, Some(shm_group.clone()), Some(LinkKind::Udp), true),
                ],
                "each row names its own group"
            );
            let faces = first.face_snapshots();
            let read: Vec<(u8, bool, Option<String>)> = faces
                .iter()
                .map(|face| {
                    let group = face.links[0].group.as_ref();
                    (
                        face.zid[0],
                        face.is_shm,
                        group.map(|group| String::from(group.endpoint.as_str())),
                    )
                })
                .collect();
            assert_eq!(
                read,
                [
                    (2, false, Some(GROUP.to_owned())),
                    (2, true, Some(shm_group.clone())),
                ],
                "each snapshot names its own group"
            );
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// Run under each seed of `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn each_member_is_a_transport_a_watcher_is_told_of_as_it_comes_and_goes() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let told: Arc<Mutex<Vec<(FaceEventKind, FaceSnapshot)>>> = Arc::default();
            let into = Arc::clone(&told);
            first
                .watch_faces(FaceEventSink::of_arc(Arc::new(
                    move |kind: FaceEventKind, face: &FaceSnapshot| {
                        into.lock().unwrap().push((kind, face.clone()));
                    },
                )))
                .expect("an open session watches its faces");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            turns.until("the watcher to be told the second came", || {
                told.lock()
                    .unwrap()
                    .iter()
                    .any(|(kind, face)| *kind == FaceEventKind::Up && face.zid[..4] == [2; 4])
            });

            let faces = first.face_snapshots();
            assert_eq!(faces.len(), 1, "one member, one transport");
            let face = &faces[0];
            assert_eq!(face.zid[..4], [2; 4]);
            assert_eq!(face.whatami, 1, "a peer, in its wire form");
            assert!(face.is_multicast);
            assert_eq!(face.links.len(), 1);
            let link = &face.links[0];
            assert_eq!(link.kind, Some(LinkKind::Udp));
            assert_eq!(link.dst, "udp/192.0.2.2:7447", "the member's address");
            assert_eq!(link.src, "udp/239.7.7.7:7447", "the group's locator");
            assert_eq!(
                link.group.as_ref().map(|group| group.endpoint.as_str()),
                Some(GROUP)
            );

            SessionDrive::close(&*second);
            turns.until("the watcher to be told the second went", || {
                told.lock()
                    .unwrap()
                    .iter()
                    .any(|(kind, face)| *kind == FaceEventKind::Down && face.zid[..4] == [2; 4])
            });
            assert!(first.face_snapshots().is_empty(), "no member stands");
            SessionDrive::close(&*first);
        });
    }

    /// What a watcher of a session's faces was told, each change with the face it names.
    #[derive(Default)]
    struct Told {
        changes: Mutex<Vec<(FaceEventKind, FaceSnapshot)>>,
    }

    impl Told {
        /// How many times the watcher was told `kind` of the member whose zid is four bytes of
        /// `member`.
        fn times(&self, kind: FaceEventKind, member: u8) -> usize {
            count(&self.changes.lock().unwrap(), kind, member)
        }

        /// The members the watcher was told came, in the order it was told.
        fn arrivals(&self) -> Vec<u8> {
            self.changes
                .lock()
                .unwrap()
                .iter()
                .filter(|(kind, _)| *kind == FaceEventKind::Up)
                .map(|(_, face)| face.zid[0])
                .collect()
        }
    }

    /// How many of `changes` are `kind` of the member whose zid is four bytes of `member`.
    fn count(changes: &[(FaceEventKind, FaceSnapshot)], kind: FaceEventKind, member: u8) -> usize {
        changes
            .iter()
            .filter(|(told, face)| *told == kind && face.zid[..4] == [member; 4])
            .count()
    }

    /// A watcher of `engine`'s faces, a member on the host's clock or on the world's, and what it
    /// is told.
    fn watch<L: crate::CoopLinks + 'static, C: wz_runtime_coop::ClockSource + Clone + 'static>(
        engine: &crate::Session<L, C>,
    ) -> Arc<Told> {
        let told = Arc::new(Told::default());
        let into = Arc::clone(&told);
        engine
            .watch_faces(FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, face: &FaceSnapshot| {
                    into.changes.lock().unwrap().push((kind, face.clone()));
                },
            )))
            .expect("an open session watches its faces");
        told
    }

    /// Every reader of the transports the members are reads them in one order, that of their rows
    /// of the group's member table, the one record of them: the faces that stand, a history of the
    /// faces and what a watcher is told. The walk of the nodes reads them by their zids. Here the rows are the order the members
    /// came in, and the member that came first is read first, though its zid sorts after the
    /// other's. Turned red by a reader that walks the members by any order but their rows'
    /// (`Telling::read_row` as they stand or as they were announced, `Telling::standing_faces`), or
    /// by a walk of the nodes that reads them by their rows
    /// (`wz_capi_port::SessionApi::next_group_member`). Run under each seed of `SEEDS`, every
    /// member stepped by the test's turns.
    #[test]
    fn every_reader_reads_the_members_in_the_order_of_their_rows() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let told = watch(&first);
            let third = turns
                .open(&network, 3, member_config(3, GROUP))
                .expect("the third joins");
            turns.until("the watcher to be told Up of member 3, 1 time(s)", || {
                told.times(FaceEventKind::Up, 3) >= 1
            });
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            turns.until("the watcher to be told Up of member 2, 1 time(s)", || {
                told.times(FaceEventKind::Up, 2) >= 1
            });

            assert_eq!(told.arrivals(), [3, 2], "told in the order they came");
            assert_eq!(
                first.group_member_zids(),
                [vec![2u8; 4], vec![3u8; 4]],
                "the walk of the nodes by their zids"
            );
            let standing: Vec<u8> = (0..)
                .map_while(|at| wz_capi_port::SessionApi::face_link_at(&*first, at))
                .map(|(row, _)| row.zid[0])
                .collect();
            assert_eq!(standing, [3, 2], "the rows that stand");
            // The rows as told are the face plane's, which a build without it does not keep.
            #[cfg(feature = "connectivity")]
            {
                let announced: Vec<u8> = (0..)
                    .map_while(|at| first.announced_face_link_at(at))
                    .map(|(_, told)| told.row.zid[0])
                    .collect();
                assert_eq!(announced, [3, 2], "the rows as told");
            }
            let snapshots: Vec<u8> = first
                .face_snapshots()
                .iter()
                .map(|face| face.zid[0])
                .collect();
            assert_eq!(snapshots, [3, 2], "the faces that stand");

            SessionDrive::close(&*second);
            SessionDrive::close(&*third);
            SessionDrive::close(&*first);
        });
    }

    /// A cursor counts the rows that stand as they are asked for, and no other: a member that went
    /// while a history is read is no row of those that stand, so the member after it is the first
    /// of them and the last, while the history reads both as they were announced, in their order,
    /// until it ends and the departure is told. Turned red by a walk that counts a row that does
    /// not stand as it is asked for, or that reads a history's row as it stands
    /// (`Telling::read_row`). Run under each seed of `SEEDS`, the members stepped by the test's
    /// turns.
    #[test]
    fn a_cursor_counts_the_members_that_stand_as_they_are_asked_for() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let told = watch(&first);
            let third = turns
                .open(&network, 3, member_config(3, GROUP))
                .expect("the third joins");
            turns.until("the third to be told up", || {
                told.times(FaceEventKind::Up, 3) >= 1
            });
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            turns.until("the second to be told up", || {
                told.times(FaceEventKind::Up, 2) >= 1
            });

            let standing = || {
                (0..)
                    .map_while(|at| wz_capi_port::SessionApi::face_link_at(&*first, at))
                    .map(|(row, _)| row.zid[0])
                    .collect::<Vec<u8>>()
            };
            let announced = || {
                (0..)
                    .map_while(|at| first.announced_face_link_at(at))
                    .map(|(_, told)| told.row.zid[0])
                    .collect::<Vec<u8>>()
            };
            let _ = first.begin_face_history();
            SessionDrive::close(&*third);
            turns.until("the third to go", || standing() == [2]);
            assert_eq!(announced(), [3, 2], "the history's faces, as announced");
            first.end_face_history();
            turns.until("the third's departure to be told", || {
                told.times(FaceEventKind::Down, 3) >= 1
            });
            assert_eq!(announced(), [2], "the departure told, the second alone");

            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// Each member's departure is told once: the member that left on its own, as it left, and the
    /// member that stood when the group's own link was lost, as the group's session ended, and not
    /// again when the group is joined anew and that member comes back. Turned red by an end of the
    /// group's session that tells its members nothing (`GroupFace::members_went` not called),
    /// whose standing member is then never told gone and is listed twice once it comes back, or
    /// one that tells a member gone again whose departure was told. Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn each_members_departure_is_told_once() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let redialling =
                |member: u8| member_config(member, GROUP).under(crate::tests::rejoined_after(100));
            let first = turns
                .open(&network, 1, redialling(1))
                .expect("the first joins");
            let told = watch(&first);
            let second = turns
                .open(&network, 2, redialling(2))
                .expect("the second joins");
            let third = turns
                .open(&network, 3, redialling(3))
                .expect("the third joins");
            turns.until("the watcher to be told Up of member 2, 1 time(s)", || {
                told.times(FaceEventKind::Up, 2) >= 1
            });
            turns.until("the watcher to be told Up of member 3, 1 time(s)", || {
                told.times(FaceEventKind::Up, 3) >= 1
            });

            SessionDrive::close(&*second);
            turns.until("the watcher to be told Down of member 2, 1 time(s)", || {
                told.times(FaceEventKind::Down, 2) >= 1
            });

            network.cut(1);
            // The third goes with the group's session, and comes back to the group joined anew.
            turns.until("the watcher to be told Down of member 3, 1 time(s)", || {
                told.times(FaceEventKind::Down, 3) >= 1
            });
            turns.until("the watcher to be told Up of member 3, 2 time(s)", || {
                told.times(FaceEventKind::Up, 3) >= 2
            });
            assert_eq!(
                first.group_member_zids(),
                [vec![3u8; 4]],
                "the third, once, and not the second"
            );
            assert_eq!(told.times(FaceEventKind::Down, 2), 1, "the second's, once");
            assert_eq!(told.times(FaceEventKind::Down, 3), 1, "the third's, once");
            let snapshots: Vec<u8> = first
                .face_snapshots()
                .iter()
                .map(|face| face.zid[0])
                .collect();
            assert_eq!(snapshots, [3], "one row for the third");

            SessionDrive::close(&*third);
            SessionDrive::close(&*first);
        });
    }
}

/// Liveliness over the group: a liveliness subscriber asks the group for its members' tokens,
/// and a member answers from the tokens its session holds, which it holds before it announces
/// any of them.
#[cfg(feature = "liveliness")]
mod alive {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{EntityRow, LivelinessSink, PeerLists, SessionDrive, WireKey};
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
    use wz_session_core::frame_encode::encode_frame_with_declare;
    use wz_session_core::handshake_encode::encode_multicast_close_into_slice;
    use wz_session_core_test_support as fx;

    use super::{
        each_seed, member_config, members_know_each_other, open_member, Network, Turns,
        WorldMember, GROUP,
    };
    use crate::tests::group_wire::{
        asks_what_stands, beacon, beacon_at, hand_in, hand_in_from, walk_datagram, Ask,
    };

    /// What a liveliness subscriber heard: each sample as its kind and key.
    pub(super) type Heard = Arc<Mutex<Vec<(LivelinessSampleKind, String)>>>;

    /// Subscribe to the tokens on `keyexpr` of `engine`, with `history`.
    pub(super) fn subscribe<
        L: crate::CoopLinks + 'static,
        C: wz_runtime_coop::ClockSource + Clone + 'static,
    >(
        engine: &crate::Session<L, C>,
        keyexpr: &str,
        history: bool,
    ) -> (EntityRow, Heard) {
        let heard: Heard = Arc::default();
        let into = heard.clone();
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            into.lock()
                .unwrap()
                .push((sample.kind, sample.keyexpr.to_owned()));
        });
        let id = engine
            .declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(history, sink),
            )
            .expect("the engine has liveliness")
            .id;
        (id, heard)
    }

    /// A token of a member stands at another until it is taken back, whether or not others of the member
    /// do, and none stands from the moment the first is told gone as the member leaves, by its Close or by
    /// its lease: what is asked as one goes is whether the member may still be reached. Turned red by a walk
    /// of the faces alone, which a group's row holds none of (`Session::token_stands`), and by a member
    /// that leaves with its tokens let go of one by one as each is told.
    #[cfg(all(feature = "advanced", feature = "query"))]
    #[test]
    fn a_members_tokens_stand_until_taken_back_or_until_it_leaves() {
        use wz_capi_port::{EngineHolder, SessionApi};
        const TOKENS: [&str; 3] = ["demo/alive/one", "demo/alive/two", "demo/alive/three"];
        for closes in [true, false] {
            each_seed(|seed| {
                let case = format!("closes {closes}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let joins = |id| {
                    turns
                        .open(&network, id, member_config(id, GROUP))
                        .expect("the member joins")
                };
                let (first, second) = (joins(1), joins(2));
                members_know_each_other(&turns, &first, &second);
                let stood: Arc<Mutex<Vec<usize>>> = Arc::default();
                let (into, session) = (stood.clone(), EngineHolder::downgrade(&second));
                let stand = |engine: &WorldMember| {
                    let stands = |key: &&&str| SessionApi::token_stands(engine, key);
                    TOKENS.iter().filter(stands).count()
                };
                let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    if sample.kind == LivelinessSampleKind::Delete {
                        let engine =
                            <crate::EngineHold<WorldMember>>::upgrade(&session).expect("it stands");
                        into.lock().unwrap().push(stand(&engine));
                    }
                });
                second
                    .declare_entity_on_wire(
                        "demo/alive/**",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink),
                    )
                    .expect("the engine has liveliness");
                assert_eq!(stand(&second), 0, "CONTROL, {case}");
                let tokens = TOKENS.map(|key| {
                    let of = wz_capi_port::ListenerAsk::token(());
                    first
                        .declare_entity_on_wire(key, WireKey::literal(), None, of)
                        .expect("the engine has liveliness")
                        .id
                });
                turns.for_ms(200);
                assert_eq!(stand(&second), 3, "{case}");
                first.undeclare_entity(tokens[0]);
                turns.for_ms(200);
                assert_eq!(stand(&second), 2, "{case}: one taken back");
                assert_eq!(*stood.lock().unwrap(), [2], "{case}: as it was told");
                if closes {
                    SessionDrive::close(&*first);
                } else {
                    network.unheard.lock().unwrap().push((1, 2));
                }
                turns.until("each token told gone", || stood.lock().unwrap().len() == 3);
                assert_eq!(*stood.lock().unwrap(), [2, 0, 0], "{case}: as it leaves");
                SessionDrive::close(&*second);
            });
        }
    }

    /// A token the first member declared while it was alone in the group, whose announcement no
    /// one heard, reaches the second member's liveliness subscriber by the Interest the subscriber
    /// asks the group with: the first answers it from the tokens its session holds. Run under each
    /// seed of `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_liveliness_subscriber_asks_the_group_for_the_tokens_its_members_hold() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let _token = first
                .declare_entity_on_wire(
                    "demo/alive/one",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .map(|declared| declared.id)
                .expect("the engine has liveliness");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);

            let (_subscriber, heard) = subscribe(&second, "demo/alive/**", true);
            turns.until("the first's token to reach the second's subscriber", || {
                heard.lock().unwrap().iter().any(|(kind, key)| {
                    *kind == LivelinessSampleKind::Put && key == "demo/alive/one"
                })
            });
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A member's token the session has no row for has its publisher's cache asked for over the
    /// group, as a link's peer's has, and a liveliness subscriber of the program is told of the
    /// token held alone. The CONTROLs are the quiet between the two tokens and the row the first
    /// takes. Turned red by a group's refused token told to nobody (`registry::lend_token` past the
    /// member's rows), or by one told to the program's subscriber.
    #[cfg(all(feature = "advanced", feature = "query", feature = "queryable"))]
    #[test]
    fn a_members_token_with_no_row_has_its_publishers_cache_asked_for() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use wz_ext_pubsub::advanced_subscriber::{
            AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
        };
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the first joins");
            let limits = crate::tests::entity_tables::lowered(|limits| {
                limits.select_max_remote_decls(wz_session_core::limit_binding::Quota::at_most(1))
            });
            let second = turns
                .open(&network, 2, member_config(2, GROUP).under(limits))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            let asked = Arc::new(AtomicUsize::new(0));
            let count = asked.clone();
            first
                .declare_entity_on_wire(
                    "demo/data/@adv/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        wz_session_core::locality::Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&first, move |_query, _out| {
                            count.fetch_add(1, SeqCst);
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            let (_told_by, told) = subscribe(&second, "demo/data/@adv/pub/**", false);
            let options = AdvancedSubscriberOptions::default()
                .with_history(HistoryConfig::new().detect_late_publishers());
            let _subscriber = EngineSubscriber::declare(&second, "demo/data", options, |_| {})
                .expect("the subscriber declares on the cooperative engine");
            let asks = || asked.load(SeqCst);
            turns.until("the startup get", || asks() == 1);
            let announce = |key: &str| {
                first
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
            };
            announce("demo/data/@adv/pub/3/7/_");
            turns.until("the held publisher's get", || asks() == 2);
            turns.for_ms(200);
            assert_eq!(asks(), 2, "CONTROL: nothing else asks");
            announce("demo/data/@adv/pub/4/7/_");
            turns.until("the get for the token with no row", || asks() == 3);
            assert_eq!(
                *told.lock().unwrap(),
                [(
                    LivelinessSampleKind::Put,
                    "demo/data/@adv/pub/3/7/_".to_owned()
                )]
            );
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// The startup history of a subscriber on a group no member of which came yet is asked for as
    /// the first is met, however late, and once. The CONTROL is the time it stands alone. Turned
    /// red by a member's coming that tells no column (`EngineHalf::node_came`), or by a group of
    /// this session alone read as a node to ask (`Session::awaits_node`).
    #[cfg(all(feature = "advanced", feature = "query", feature = "queryable"))]
    #[test]
    fn a_history_asked_of_no_member_is_asked_of_the_first_that_comes() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use wz_ext_pubsub::advanced_subscriber::{
            AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
        };
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the subscriber's node joins");
            let options = AdvancedSubscriberOptions::default().with_history(HistoryConfig::new());
            let _subscriber = EngineSubscriber::declare(&second, "demo/data", options, |_| {})
                .expect("the subscriber declares on the cooperative engine");
            turns.for_ms(5_000);
            let first = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the publisher's node joins");
            let asked = Arc::new(AtomicUsize::new(0));
            let count = asked.clone();
            first
                .declare_entity_on_wire(
                    "demo/data/@adv/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        wz_session_core::locality::Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&first, move |_query, _out| {
                            count.fetch_add(1, SeqCst);
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            turns.until("the history to be asked for", || asked.load(SeqCst) == 1);
            turns.for_ms(1_000);
            assert_eq!(asked.load(SeqCst), 1, "asked once");
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// The first value heard of a member that came after the subscriber was declared, whose token
    /// was lost on its way, is held for the member's own history: the older value of its cache is
    /// handed first, and none is lost. The value shows that something of the member went unheard, so the
    /// session asks for its token, by which its history is asked for once more, as by each token of a
    /// late member. A member that was there as the subscriber was declared was
    /// asked with the group, so its first value goes on at once and asks nothing, which is the
    /// CONTROL. Turned red by a member of a group that is said to declare nothing more
    /// (`Session::may_declare`), or by one asked whenever it came.
    #[cfg(all(feature = "advanced", feature = "query", feature = "queryable"))]
    #[test]
    fn a_late_members_first_value_waits_for_its_history() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use wz_ext_pubsub::advanced_contract::AdvancedContract;
        use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
        use wz_ext_pubsub::advanced_subscriber::{
            AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
        };
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::query_sink::{AnswerParts, ReplyMeta};
        use wz_session_core::sample::SourceInfo;
        let publish = |member: &WorldMember, id: u8, number: u32, payload: &[u8]| {
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_source_info(SourceInfo::new(&[id; 4], 7, number));
            member
                .publish_on_wire_all("demo/data", &WireKey::literal(), payload, &options)
                .expect("a put the group carries");
        };
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let joins = |id| {
                turns
                    .open(&network, id, member_config(id, GROUP))
                    .expect("the member joins")
            };
            let (first, second) = (joins(1), joins(2));
            members_know_each_other(&turns, &first, &second);
            let heard: Arc<wz_host_sync::Mutex<Vec<Vec<u8>>>> = Arc::default();
            let into = heard.clone();
            let options = AdvancedSubscriberOptions::default()
                .with_history(HistoryConfig::new().detect_late_publishers());
            let _subscriber =
                EngineSubscriber::declare(&second, "demo/data", options, move |sample| {
                    into.lock()
                        .push(sample.with_view(|view| view.payload.to_vec()));
                })
                .expect("the subscriber declares on the cooperative engine");
            turns.for_ms(200);
            let before = frames_of(&network, 2);
            publish(&first, 1, 5, b"standing");
            turns.for_ms(200);
            assert_eq!(*heard.lock(), [b"standing".to_vec()], "CONTROL");
            assert_eq!(frames_of(&network, 2), before, "CONTROL: nothing is asked");

            let third = joins(3);
            let mut node = String::new();
            AdvancedContract::default().write_zid(&[3; 4], &mut node);
            let late = publisher_adv_ke("demo/data", &node, "7", None);
            turns.until("the late member to be met", || {
                second.group_member_zids().len() == 2 && third.group_member_zids().len() == 2
            });
            let asked = Arc::new(AtomicUsize::new(0));
            let count = asked.clone();
            network.unheard.lock().unwrap().push((3, 2));
            third
                .declare_entity_on_wire(
                    &late,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&third, move |_query, out| {
                            count.fetch_add(1, SeqCst);
                            let source = SourceInfo::new(&[3; 4], 7, 0);
                            out.send(AnswerParts::keyed_meta(
                                "demo/data",
                                b"older",
                                ReplyMeta::new().with_source_info(Some(&source)),
                            ))
                            .expect("a reply the query accepts");
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            third
                .declare_entity_on_wire(
                    &late,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            turns.for_ms(200);
            network.unheard.lock().unwrap().clear();
            publish(&third, 3, 1, b"newer");
            turns.until("the late member's value", || heard.lock().len() >= 2);
            turns.for_ms(200);
            let heard = heard.lock();
            assert_eq!(
                (asked.load(SeqCst), heard.as_slice()),
                (
                    2,
                    [b"standing".to_vec(), b"older".to_vec(), b"newer".to_vec()].as_slice()
                ),
                "the older value first, asked for by the value and by the token; sent since: {}",
                frames_of(&network, 2) - before
            );
            drop(heard);
            for member in [&first, &second, &third] {
                SessionDrive::close(&**member);
            }
        });
    }

    /// A member whose values are ordered by the time it stamped was heard before it had any publisher, left,
    /// and came back with one whose token the group lost: its first value waits for what that one keeps, and
    /// is handed after it. That is asked for by the value, and once more by the token the group is asked for,
    /// as by each of a late member; what comes after asks nothing. The CONTROL is a
    /// member that stood meanwhile, which another that comes has asked nothing of. So it is where the group
    /// never heard it leave. Turned red by a member's sample that says nothing of who sent it and of when
    /// that one came, and the second case by a life that begins anew and is no coming
    /// (`GroupNotes::node_anew`).
    #[cfg(all(feature = "advanced", feature = "query", feature = "queryable"))]
    #[test]
    fn a_late_members_first_stamped_value_waits_for_what_it_keeps() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use wz_ext_pubsub::advanced_contract::AdvancedContract;
        use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
        use wz_ext_pubsub::advanced_subscriber::{
            AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
        };
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::query_sink::{AnswerParts, ReplyMeta};
        use wz_session_core::reliability::Reliability;
        use wz_session_core::sample::TimestampHint;
        let stamp = |id: u8, v: u8| {
            TimestampHint::new(u64::from(v) << 32, &[id; 4]).expect("a stamp a zid names")
        };
        let publish_as = |class: Reliability, member: &WorldMember, id: u8, v: u8| {
            let options = PublishOptions::put()
                .with_reliability(class)
                .with_locality(Locality::Remote)
                .with_timestamp(stamp(id, v));
            member
                .publish_on_wire_all("demo/data", &WireKey::literal(), &[v], &options)
                .expect("a put the group carries");
        };
        let publish =
            |member: &WorldMember, id: u8, v: u8| publish_as(Reliability::Reliable, member, id, v);
        let scene = |seed: u64, its_end_heard: bool| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let joins = |id| {
                turns
                    .open(&network, id, member_config(id, GROUP))
                    .expect("the member joins")
            };
            let keeps = |member: &crate::EngineHold<WorldMember>, id: u8, v: u8| {
                let mut node = String::new();
                AdvancedContract::default().write_zid(&[id; 4], &mut node);
                let key = publisher_adv_ke("demo/data", &node, "uhlc", None);
                let asked = Arc::new(AtomicUsize::new(0));
                let count = asked.clone();
                let answers = crate::tests::answering(member, move |_query, out| {
                    count.fetch_add(1, SeqCst);
                    out.send(AnswerParts::keyed_meta(
                        "demo/data",
                        &[v],
                        ReplyMeta::new().with_timestamp(Some(&stamp(id, v))),
                    ))
                    .expect("a reply the query accepts");
                });
                let of =
                    wz_capi_port::ListenerAsk::queryable(Locality::Remote, false, false, answers);
                member
                    .declare_entity_on_wire(&key, WireKey::literal(), None, of)
                    .expect("the engine has queryables in this build");
                member
                    .declare_entity_on_wire(
                        &key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
                asked
            };
            let (first, second) = (joins(1), joins(2));
            members_know_each_other(&turns, &first, &second);
            let stood = keeps(&first, 1, 10);
            turns.for_ms(200);
            let heard: Arc<wz_host_sync::Mutex<Vec<u8>>> = Arc::default();
            let into = heard.clone();
            let options = AdvancedSubscriberOptions::default()
                .with_history(HistoryConfig::new().detect_late_publishers());
            let _subscriber =
                EngineSubscriber::declare(&second, "demo/data", options, move |sample| {
                    sample.with_view(|view| into.lock().extend_from_slice(view.payload));
                })
                .expect("the subscriber declares on the cooperative engine");
            turns.until("the history of the one that stands", || {
                *heard.lock() == [10]
            });
            turns.for_ms(200);
            let before = stood.load(SeqCst);
            let third = joins(3);
            let knows = |members: usize| second.group_member_zids().len() == members;
            turns.until("the third member to be met", || knows(2));
            publish(&third, 3, 1);
            turns.until("its value", || *heard.lock() == [10, 1]);
            turns.for_ms(200);
            if its_end_heard {
                SessionDrive::close(&*third);
                turns.until("the third member to be gone", || knows(1));
            } else {
                network.unheard.lock().unwrap().push((3, 2));
                SessionDrive::close(&*third);
                turns.for_ms(50);
                network.unheard.lock().unwrap().clear();
                assert!(knows(2), "CONTROL: nobody told of its end");
            }

            publish(&first, 1, 11);
            turns.until("the value of the one that stood", || {
                *heard.lock() == [10, 1, 11]
            });
            turns.for_ms(200);
            let back = turns
                .open_again(&network, 3, member_config(3, GROUP))
                .expect("the member joins again");
            turns.until("the third member to be back", || {
                knows(2) && back.group_member_zids().len() == 2
            });
            publish(&first, 1, 12);
            turns.for_ms(200);
            assert_eq!(*heard.lock(), [10, 1, 11, 12], "CONTROL: {its_end_heard}");
            assert_eq!(stood.load(SeqCst), before, "CONTROL: it is asked nothing");

            network.unheard.lock().unwrap().push((3, 2));
            let asked = keeps(&back, 3, 2);
            turns.for_ms(200);
            network.unheard.lock().unwrap().clear();
            // Behind a hole in a life that took the place of another nothing reliable is read before the next
            // JOIN, which asks for the token (`group_member.scxml`, `adrift`).
            let class = if its_end_heard {
                Reliability::Reliable
            } else {
                Reliability::BestEffort
            };
            publish_as(class, &back, 3, 3);
            turns.until("the value of the one that came back", || {
                heard.lock().contains(&3)
            });
            turns.for_ms(200);
            publish(&back, 3, 4);
            turns.for_ms(200);
            assert_eq!(
                (asked.load(SeqCst), heard.lock().as_slice()),
                (2, [10, 1, 11, 12, 2, 3, 4].as_slice()),
                "its end heard {its_end_heard}: by the value and the token, the older value first"
            );
            for member in [&first, &second, &back] {
                SessionDrive::close(&**member);
            }
        };
        each_seed(|seed| {
            scene(seed, true);
            scene(seed, false);
        });
    }

    /// A liveliness subscriber asks its group for the tokens on its key once, as it is declared, where
    /// it wants the history, and nothing where it does not, and its undeclaration ends nothing, as no
    /// member holds the ask (`docs/group-token-knowledge.md`, rule 4). No read task runs, so each
    /// datagram is written on this thread before the call returns. The CONTROL is the one that asks.
    /// Turned red by an ask for what is to come, or by the end of one (`GroupFace::tell`).
    #[test]
    fn a_liveliness_subscriber_asks_its_group_once_and_ends_nothing() {
        let network = Arc::new(Network::default());
        let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let sent = || {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(from, _)| *from == 1)
                .count()
        };
        for history in [false, true] {
            let before = sent();
            let (subscriber, _heard) = subscribe(&member, "demo/alive/**", history);
            let asks = usize::from(history);
            assert_eq!(
                sent() - before,
                asks,
                "as it is declared, history {history}"
            );
            assert_eq!(token_asks_of(&network, 1).len(), asks, "CONTROL: {history}");
            member.undeclare_entity(subscriber);
            assert_eq!(sent() - before, asks, "and no end of it, history {history}");
        }
        SessionDrive::close(&*member);
    }

    /// Two members each declare a token under the one id 4, and leave one after the other: the
    /// leaving member's token is told dropped once, and the other's stays until its own member
    /// leaves. The CONTROL is both told alive. Turned red by a departure that hands the session
    /// nothing of what the member declared (`DirectSink::retract_rows`), or that retracts the
    /// other member's token of one id. Run under each seed of `SEEDS`, every member stepped by the
    /// test's turns.
    #[test]
    fn a_member_that_leaves_takes_its_tokens_and_the_other_keeps_its_own() {
        const TOKENS: [(u8, &str); 2] = [(9, "demo/alive/one"), (8, "demo/alive/two")];
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
            for (member, key) in TOKENS {
                let token = fx::stamped(fx::declare(fx::decl_token(4, 0, Some(key))));
                let mut datagram = beacon(member);
                datagram.extend_from_slice(&encode_frame_with_declare(0, token, true));
                hand_in(&network, 1, member, &datagram);
            }
            turns.until("CONTROL: each member's token to be told alive", || {
                heard.lock().unwrap().len() == 2
            });
            let mut close = [0u8; 8];
            let len = encode_multicast_close_into_slice(&mut close).expect("a close");
            let mut told = Vec::new();
            for (leaving, key) in TOKENS {
                heard.lock().unwrap().clear();
                hand_in(&network, 1, leaving, &close[..len]);
                turns.until("the leaving member's token to go with it", || {
                    !heard.lock().unwrap().is_empty()
                });
                told.append(&mut heard.lock().unwrap());
                assert_eq!(
                    told.pop(),
                    Some((LivelinessSampleKind::Delete, key.to_owned()))
                );
                assert!(told.is_empty(), "and no other token, nor the one twice");
            }
            SessionDrive::close(&*session);
        });
    }

    /// The key every node of the tests below says a token on, beside a key of its own.
    const SHARED: &str = "demo/alive/shared";

    /// Member `member`'s beacon, its lease `lease_ms`, with its tokens on [`SHARED`] and on
    /// `own` behind it, the ids and the frame numbers of every member alike.
    fn says_two(member: u8, lease_ms: u64, own: &str) -> Vec<u8> {
        use wz_session_core::multicast_params::MulticastParams;
        use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
        let params = MulticastParams {
            lease_ms,
            ..crate::tests::group_wire::params(member)
        };
        let mut datagram = wz_session_core::multicast_join::encode_join(
            &params,
            &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
        );
        for (number, id, key) in [(0, 4, SHARED), (1, 5, own)] {
            let token = fx::stamped(fx::declare(fx::decl_token(id, 0, Some(key))));
            datagram.extend_from_slice(&encode_frame_with_declare(number, token, true));
        }
        datagram
    }

    /// What `heard` holds, taken, each kind with its key.
    fn taken(heard: &Heard) -> Vec<(LivelinessSampleKind, String)> {
        core::mem::take(&mut *heard.lock().unwrap())
    }

    /// The key every node says is told gone once, as the last node of the group that says it is
    /// lost: the first to go, at its lease or by its Close, takes its own key alone, though the
    /// one that stays is another node, as a program started again is. A group whose link goes
    /// takes both nodes at once, and the key is told gone once too. The CONTROLs are the four
    /// tokens told alive and each lost node's own key, which its retraction hands after the
    /// shared one. Turned red by a member's retraction told without a look at the other members'
    /// rows (`DirectSink::said_beside`), or by a lost face whose own rows left are passed over
    /// (`still_said`). Run under each seed of `SEEDS`.
    #[test]
    fn a_key_two_members_say_is_told_gone_once_as_the_last_of_them_is_lost() {
        use LivelinessSampleKind::Delete;
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Lost {
            AtTheLease,
            ByTheClose,
            WithTheLink,
        }
        const FIRST: &str = "demo/alive/first";
        const SECOND: &str = "demo/alive/second";
        // The lease of the second is past the first's by more than either is found late by.
        const MEMBERS: [(u8, u64, &str); 2] = [(9, 600, FIRST), (8, 5_000, SECOND)];
        let gone = |keys: &[&str]| -> Vec<_> {
            keys.iter().map(|key| (Delete, (*key).to_owned())).collect()
        };
        each_seed(|seed| {
            for lost in [Lost::AtTheLease, Lost::ByTheClose, Lost::WithTheLink] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                for (member, lease_ms, own) in MEMBERS {
                    hand_in(&network, 1, member, &says_two(member, lease_ms, own));
                }
                turns.until("CONTROL: each member's tokens to be told alive", || {
                    heard.lock().unwrap().len() == 4
                });
                taken(&heard);
                let told_of = |own: &str| {
                    turns.until("the lost member's own key to go", || {
                        heard.lock().unwrap().iter().any(|(_, key)| key == own)
                    });
                    taken(&heard)
                };
                if lost == Lost::WithTheLink {
                    network.cut_off(1);
                    assert_eq!(told_of(SECOND), gone(&[FIRST, SHARED, SECOND]), "{lost:?}");
                } else {
                    let mut close = [0u8; 8];
                    let len = encode_multicast_close_into_slice(&mut close).expect("a close");
                    let expected = [gone(&[FIRST]), gone(&[SHARED, SECOND])];
                    for ((member, _, own), expected) in MEMBERS.into_iter().zip(expected) {
                        if lost == Lost::ByTheClose {
                            hand_in(&network, 1, member, &close[..len]);
                        }
                        assert_eq!(told_of(own), expected, "{lost:?}: member {member}");
                    }
                }
                SessionDrive::close(&*session);
            }
        });
    }

    /// A token a member takes back itself is told gone though another member says its key, as
    /// zenoh-pico tells each retraction it reads. The CONTROL is the tokens told alive. Turned red
    /// by a retraction the member said judged as its loss is (`GroupHold::left`). Run under each
    /// seed of `SEEDS`.
    #[test]
    fn a_token_a_member_takes_back_is_told_gone_beside_another_members() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
            for (member, own) in [(9, "demo/alive/first"), (8, "demo/alive/second")] {
                hand_in(&network, 1, member, &says_two(member, 10_000, own));
            }
            turns.until("CONTROL: each member's tokens to be told alive", || {
                heard.lock().unwrap().len() == 4
            });
            taken(&heard);
            let retraction = fx::stamped(fx::declare(fx::undecl_token(4)));
            hand_in(
                &network,
                1,
                9,
                &encode_frame_with_declare(2, retraction, true),
            );
            turns.until("the retraction", || !heard.lock().unwrap().is_empty());
            assert_eq!(
                taken(&heard),
                [(LivelinessSampleKind::Delete, SHARED.to_owned())]
            );
            SessionDrive::close(&*session);
        });
    }

    /// The keys the members two and three say beside [`SHARED`], and their tokens told the first.
    const OF_TWO: &str = "demo/alive/two";
    const OF_THREE: &str = "demo/alive/three";

    /// Three members of `network` that know each other, the second and the third saying
    /// [`SHARED`] and a key of its own each, and what the first's liveliness subscriber, declared
    /// with `history`, heard once it was told of all four. A member whose link is lost joins again
    /// 100 ms later.
    fn three_that_say(
        turns: &Turns,
        network: &Arc<Network>,
        history: bool,
    ) -> ([crate::EngineHold<WorldMember>; 3], Heard) {
        let members = [1, 2, 3].map(|member| {
            turns
                .open(
                    network,
                    member,
                    member_config(member, GROUP).under(crate::tests::rejoined_after(100)),
                )
                .expect("the member joins")
        });
        turns.until("each member to list the others", || {
            members
                .iter()
                .all(|member| member.group_member_zids().len() == 2)
        });
        let [first, second, third] = &members;
        let (_, heard) = subscribe(first, "demo/alive/**", history);
        for (member, own) in [(second, OF_TWO), (third, OF_THREE)] {
            for key in [SHARED, own] {
                member
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
            }
        }
        turns.until("CONTROL: each member's tokens to be told alive", || {
            heard.lock().unwrap().len() == 4
        });
        taken(&heard);
        (members, heard)
    }

    /// The messages `member` sent on the group that are no JOIN and no KeepAlive.
    #[cfg(all(feature = "advanced", feature = "query", feature = "queryable"))]
    fn frames_of(network: &Network, member: u8) -> usize {
        use wz_session_core::wire_const::T_MID_FRAME;
        let sent = network.datagrams.lock().unwrap();
        sent.iter()
            .filter(|(from, datagram)| {
                *from == member
                    && datagram
                        .first()
                        .is_some_and(|head| head & 0x1f == T_MID_FRAME)
            })
            .count()
    }

    /// The Interests `member` sent on the group in turn, each by its id: those that ask for what
    /// stands with `all` ([`asks_what_stands`]), as the ask of what the members declared does, and the
    /// ends of Interests without it.
    fn asks_of(network: &Network, member: u8, all: bool) -> Vec<u64> {
        use wz_session_core::network_message::NetworkMessage;
        let mut ids = Vec::new();
        for (from, datagram) in &*network.datagrams.lock().unwrap() {
            if *from != member {
                continue;
            }
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Interest(asked)) = message {
                    let is_end = !asked.c() && !asked.f();
                    let one = if all {
                        asks_what_stands(&asked)
                    } else {
                        is_end
                    };
                    ids.extend(one.then_some(asked.interest_id));
                }
            });
        }
        ids
    }

    /// The Interests `member` sent on the group in turn that ask for the tokens held and none to come, as
    /// the ask of what a member returned with a gap declared does, each by its id.
    fn token_asks_of(network: &Network, member: u8) -> Vec<u64> {
        use wz_session_core::interest_build::interest_body;
        use wz_session_core::network_message::NetworkMessage;
        let mut ids = Vec::new();
        for (from, datagram) in &*network.datagrams.lock().unwrap() {
            if *from != member {
                continue;
            }
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Interest(asked)) = message {
                    let held = asked.c()
                        && !asked.f()
                        && interest_body(&asked.header_c_or_f).is_some_and(|body| body.to());
                    ids.extend(held.then_some(asked.interest_id));
                }
            });
        }
        ids
    }

    /// The Interests `member` sent on the group in turn that ask each member to say its tokens again
    /// (`wz_session_core::interest_build::TOKENS_AGAIN`), each by its id.
    fn asks_to_say_again(network: &Network, member: u8) -> Vec<u64> {
        use wz_session_core::interest_build::interest_body;
        use wz_session_core::network_message::NetworkMessage;
        let mut ids = Vec::new();
        for (from, datagram) in &*network.datagrams.lock().unwrap() {
            if *from != member {
                continue;
            }
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Interest(asked)) = message {
                    let of_every_token = interest_body(&asked.header_c_or_f)
                        .is_some_and(|body| body.to() && body.keyexpr.as_option().is_none());
                    let again = !asked.c() && asked.f() && of_every_token;
                    ids.extend(again.then_some(asked.interest_id));
                }
            });
        }
        ids
    }

    /// The Interests `member` sent on the group in turn that ask for the tokens held in a form a node
    /// that names keys by a list it was given leaves the group for (`wz_session_core::group_ask`): on no
    /// key, on one spelt, or on one by the number `listed` of that list. Each by its id.
    fn token_asks_one_leaves_for(network: &Network, member: u8, listed: u16) -> Vec<u64> {
        use wz_session_core::interest_build::interest_body;
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::wireexpr_resolve::id_and_suffix;
        let mut ids = Vec::new();
        for (from, datagram) in &*network.datagrams.lock().unwrap() {
            if *from != member {
                continue;
            }
            walk_datagram(datagram, |message| {
                let Some(NetworkMessage::Interest(asked)) = message else {
                    return;
                };
                let body = interest_body(&asked.header_c_or_f);
                let Some(body) = body.filter(|body| asked.c() && body.to()) else {
                    return;
                };
                let by_its_own = body.keyexpr.as_option().is_some_and(|key| {
                    let (number, spelt) = id_and_suffix(&key.body);
                    number != 0 && number != listed && spelt.is_none()
                });
                ids.extend((!by_its_own).then_some(asked.interest_id));
            });
        }
        ids
    }

    /// The Interests `member` sent on the group in turn that ask its members to say their tokens again
    /// ([`Ask::again`]), each by its id.
    fn again_asks_of(network: &Network, member: u8) -> Vec<u64> {
        use wz_session_core::network_message::NetworkMessage;
        let mut ids = Vec::new();
        for (from, datagram) in &*network.datagrams.lock().unwrap() {
            if *from != member {
                continue;
            }
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Interest(asked)) = message {
                    ids.extend(Ask::of(&asked).filter(|ask| ask.again).map(|ask| ask.id));
                }
            });
        }
        ids
    }

    /// What a session asks its group at once for all its members declared, each part by its id.
    #[derive(Clone, Copy, Debug)]
    struct Asked {
        /// For the tokens that stand, and for each member to say its own again beside it, where one of
        /// them may have said something of its tokens unheard.
        stand: Option<u64>,
        again: Option<u64>,
        rest: u64,
    }

    /// What `member` asked the group so, in turn. What a program asks on a key of its own is none of it:
    /// its id names no asker.
    fn all_asked_of(network: &Network, member: u8) -> Vec<Asked> {
        use wz_session_core::multicast_dispatch::group_asker;
        use wz_session_core::network_message::NetworkMessage;
        let mut all = Vec::<Asked>::new();
        for (from, datagram) in &*network.datagrams.lock().unwrap() {
            if *from != member {
                continue;
            }
            // The asks for the tokens stand behind the one for the rest, in its message: up to the key's end.
            let mut beside = false;
            walk_datagram(datagram, |message| {
                let Some(NetworkMessage::Interest(asked)) = message else {
                    beside = false;
                    return;
                };
                let id = asked.interest_id;
                if asks_what_stands(&asked) {
                    beside = true;
                    all.push(Asked {
                        stand: None,
                        again: None,
                        rest: id,
                    });
                    return;
                }
                let Some(last) = all.last_mut().filter(|_| beside) else {
                    return;
                };
                if Ask::of(&asked).is_some_and(|ask| ask.again) {
                    last.again = Some(id);
                } else if asked.c() && group_asker(id).is_some() {
                    last.stand = Some(id);
                }
            });
        }
        all
    }

    /// Hand the first member what `member`, which holds `tokens`, answers all of `asked` with, from the
    /// number `next` on: as zenoh-pico does, or as one that `reads` the ask to say its own again. The
    /// number of the frame after.
    fn answer_all(
        network: &Network,
        member: u8,
        asked: Asked,
        reads: bool,
        next: u64,
        tokens: &[(u64, &str)],
    ) -> u64 {
        let mut next = answer(network, member, asked.rest, next, &[]);
        if let Some(id) = asked.stand {
            next = answer(network, member, id, next, tokens);
        }
        if let Some(id) = asked.again.filter(|_| reads) {
            for (token, key) in tokens {
                let said = fx::declare_envelope_decl_token(fx::decl_token(*token, 0, Some(key)));
                let datagram = encode_frame_with_declare(next, fx::stamped(said), true);
                hand_in(network, 1, member, &datagram);
                next += 1;
            }
            next = answer(network, member, id, next, &[]);
        }
        next
    }

    /// Longer than a session waits for the answer to the first ask of a beat before it makes the next
    /// (`group_member.scxml`, `window.over`): an eighth of the lease of [`member_config`].
    const BEAT_MS: u64 = 1_300;

    /// Shorter than that: a member that did not answer an ask is not asked again by then.
    const WITHIN_BEAT_MS: u64 = 1_000;

    /// Hand the first member what `member` answers its Interest `id` with, a frame each from the
    /// number `next` on: `tokens`, and the end of the answer. The number of the frame after.
    fn answer(network: &Network, member: u8, id: u64, next: u64, tokens: &[(u64, &str)]) -> u64 {
        let said = tokens.iter().map(|(token, key)| {
            fx::declare_envelope_decl_token_with_interest(fx::decl_token(*token, 0, Some(key)), id)
        });
        let end = fx::declare_envelope_decl_final_with_interest(id);
        let mut frame = next;
        for declare in said.chain([end]) {
            let datagram = encode_frame_with_declare(frame, fx::stamped(declare), true);
            hand_in(network, 1, member, &datagram);
            frame += 1;
        }
        frame
    }

    /// A token a member declared and one it took back, each in a datagram this session lost, are told as
    /// the member says what stands again: it is asked at once, whether a later frame of it or its next
    /// JOIN says that a number is missing, for the tokens that stand and to say its own again, ahead of
    /// the ask for the rest (`docs/group-token-knowledge.md`, row 1 and rules 3 and 5). Its answer
    /// is whole whether it reads the second, or says a token in answer to the first alone, as zenoh-pico
    /// does (row 7), so it is asked but once. The CONTROL is nothing told before the answer that names
    /// them. Turned red by a lost number that asks for nothing (`group_member.scxml`, `known.hole`), or by a
    /// token said in answer that does not show that the member says them (`word.token`). Run under each seed
    /// of `SEEDS`.
    #[test]
    fn what_a_member_said_in_a_datagram_that_was_lost_is_asked_for_at_once() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        each_seed(|seed| {
            for (later_frame, reads) in [(false, false), (false, true), (true, false), (true, true)]
            {
                let case = format!("a later frame {later_frame}, reads {reads}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                let asked = || asks_of(&network, 1, true);
                turns.until("the ask as the session joins", || asked().len() == 1);
                hand_in(&network, 1, MEMBER, &beacon(MEMBER));
                answer(&network, MEMBER, asked()[0], 0, &[(4, SHARED)]);
                turns.for_ms(BEAT_MS);
                assert_eq!(taken(&heard), [(Put, SHARED.to_owned())], "CONTROL: {case}");
                // Its frames 2 and 3, which take back the token 4 and declare the token 5, are lost.
                let next = if later_frame {
                    let other = fx::stamped(fx::declare(fx::decl_subscriber(6, 0, Some("demo/b"))));
                    hand_in(
                        &network,
                        1,
                        MEMBER,
                        &encode_frame_with_declare(4, other, true),
                    );
                    5
                } else {
                    4
                };
                hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                turns.until("the ask after the loss", || asked().len() == 2);
                let all = all_asked_of(&network, 1)[1];
                assert!(
                    all.stand.is_some() && all.again.is_some(),
                    "{all:?}, {case}"
                );
                assert_eq!(taken(&heard), [], "CONTROL: {case}");
                let after = answer_all(&network, MEMBER, all, reads, next.into(), &[(5, OF_TWO)]);
                let after = u8::try_from(after).unwrap();
                for _ in 0..8 {
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, after));
                }
                let told = [(Put, OF_TWO.to_owned()), (Delete, SHARED.to_owned())];
                assert_eq!(taken(&heard), told, "{case}");
                assert_eq!(asked().len(), 2, "heard whole, asked no more, {case}");
                assert_eq!(token_asks_of(&network, 1).len(), 1, "{case}");
                let ended = asks_of(&network, 1, false);
                assert_eq!(ended, [] as [u64; 0], "nor is any ended, {case}");
                SessionDrive::close(&*session);
            }
        });
    }

    /// The tokens a member may have declared or taken back unheard are asked for of the whole group, every
    /// member of which answers, whichever others are there: the form of the ask harms none, and so is
    /// chosen by no knowledge of them (`docs/group-token-knowledge.md`, rules 1 and 2). It is so beside
    /// one that began at 0 or counts from another number, and holds a token or none. The CONTROLs are the
    /// ask to say them again, and none for those that stand before the loss. Turned red by an ask that
    /// waits for what a member shows (`GroupFace::may_ask_tokens`). Run under each seed of `SEEDS`.
    #[test]
    fn a_lost_token_is_asked_for_of_the_group_whoever_else_is_there() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        const OTHER: u8 = 10;
        each_seed(|seed| {
            for (first, says) in [(0, false), (7, true), (7, false)] {
                let case = format!("the other from {first}, says {says}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                let asked = || asks_of(&network, 1, true);
                turns.until("the ask as the session joins", || asked().len() == 1);

                let next = [0u8, first].map(std::cell::Cell::new);
                let of_other = (6, OF_THREE);
                let holds = [
                    vec![(4, SHARED)],
                    if says { vec![of_other] } else { vec![] },
                ];
                let holds = std::cell::RefCell::new(holds);
                // Both answer `all` with their tokens, as zenoh-pico does.
                let answers = |all: Asked| {
                    for (at, member) in [MEMBER, OTHER].into_iter().enumerate() {
                        let from = next[at].get().into();
                        let after =
                            answer_all(&network, member, all, false, from, &holds.borrow()[at]);
                        next[at].set(u8::try_from(after).unwrap());
                    }
                };
                let joins = || {
                    for (at, member) in [MEMBER, OTHER].into_iter().enumerate() {
                        hand_in(&network, 1, member, &beacon_at(member, next[at].get()));
                    }
                };
                let beats = || {
                    for _ in 0..8 {
                        let before = asked().len();
                        joins();
                        turns.for_ms(BEAT_MS);
                        for all in all_asked_of(&network, 1).split_off(before) {
                            answers(all);
                        }
                    }
                };
                joins();
                // Said as it declares it, which a subscriber that asks for no history hears.
                let token = fx::declare_envelope_decl_token(fx::decl_token(4, 0, Some(SHARED)));
                let token = encode_frame_with_declare(0, fx::stamped(token), true);
                hand_in(&network, 1, MEMBER, &token);
                next[0].set(1);
                answers(all_asked_of(&network, 1)[0]);
                beats();
                assert_eq!(
                    taken(&heard)[0],
                    (Put, SHARED.to_owned()),
                    "CONTROL: {case}"
                );
                assert_eq!(
                    token_asks_of(&network, 1),
                    [] as [u64; 0],
                    "CONTROL: {case}"
                );

                // Two of the member's datagrams are lost, its token taken back and one declared.
                next[0].set(next[0].get() + 2);
                holds.borrow_mut()[0] = vec![(5, OF_TWO)];
                beats();
                assert_ne!(
                    again_asks_of(&network, 1),
                    [] as [u64; 0],
                    "CONTROL: {case}"
                );
                assert_ne!(token_asks_of(&network, 1), [] as [u64; 0], "{case}");
                let told = [(Put, OF_TWO.to_owned()), (Delete, SHARED.to_owned())];
                assert_eq!(taken(&heard), told, "{case}");
                SessionDrive::close(&*session);
            }
        });
    }

    /// A member let go of at its lease and met again in the life it was in has its token told again with
    /// that JOIN, whether or not the number that states says it sent something meanwhile. It is asked for
    /// its tokens where it does, till it ends its answer (`docs/group-token-knowledge.md`, rows 2 and 10),
    /// and for nothing where every word of it was heard. Where it took the token back unheard and holds
    /// another, its answer has the first told gone and the second told alive (row 7). One of another life
    /// begins, and says its own: no token that stands is asked for (rule 6). The one it takes back in the
    /// next word heard of it, or right behind that JOIN, is told gone again. The CONTROLs are the token told
    /// alive, then gone. Turned red by the life that goes on told nothing of (`group_member.scxml`,
    /// `tell_held`), by a hole behind a silence that asks nothing (`known.hole`), or by a life that begins
    /// asked for its tokens (`known.unknown`). Run under each seed of `SEEDS`.
    #[test]
    fn a_member_back_from_its_loss_has_its_tokens_told_by_what_it_sent_meanwhile() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        /// Past the lease of [`member_config`].
        const PAST_LEASE_MS: u64 = 11_000;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Sent {
            Nothing,
            /// It took its token back as it woke, right behind the JOIN it is met by.
            BackBehindTheJoin,
            /// It took its token back ahead of that JOIN: the datagram was dropped on the way, or is the
            /// first that is heard of it again.
            BackAndDropped,
            BackAheadOfTheJoin,
            /// It is another life of the node, which numbers what it sends from the first again.
            AnotherLife,
        }
        let frame = |at: u64, said| encode_frame_with_declare(at, fx::stamped(said), true);
        let back = |at| {
            let back = fx::declare_envelope_undecl_token(fx::undecl_token(4));
            frame(at, back)
        };
        each_seed(|seed| {
            for sent in [
                Sent::Nothing,
                Sent::BackBehindTheJoin,
                Sent::BackAndDropped,
                Sent::BackAheadOfTheJoin,
                Sent::AnotherLife,
            ] {
                let case = format!("{sent:?}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                turns.until("the ask as the session joins", || {
                    asks_of(&network, 1, true).len() == 1
                });
                hand_in(&network, 1, MEMBER, &beacon(MEMBER));
                let says = fx::declare_envelope_decl_token(fx::decl_token(4, 0, Some(SHARED)));
                hand_in(&network, 1, MEMBER, &frame(0, says));
                turns.for_ms(PAST_LEASE_MS);
                let told = [(Put, SHARED.to_owned()), (Delete, SHARED.to_owned())];
                assert_eq!(taken(&heard), told, "CONTROL: {case}");
                assert_eq!(
                    token_asks_of(&network, 1),
                    [] as [u64; 0],
                    "CONTROL: {case}"
                );

                let mut next = match sent {
                    Sent::Nothing | Sent::BackBehindTheJoin => 1,
                    Sent::BackAndDropped | Sent::BackAheadOfTheJoin => 2,
                    Sent::AnotherLife => 0,
                };
                if sent == Sent::BackAheadOfTheJoin {
                    hand_in(&network, 1, MEMBER, &back(1));
                }
                hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                turns.for_ms(4 * crate::tests::group_stack::TURN_MS);
                let told = [(Put, SHARED.to_owned()), (Delete, SHARED.to_owned())];
                let told = match sent {
                    Sent::AnotherLife => &told[..0],
                    Sent::BackAheadOfTheJoin => &told[..],
                    _ => &told[..1],
                };
                assert_eq!(taken(&heard), told, "with the JOIN, {case}");
                if sent == Sent::BackBehindTheJoin {
                    hand_in(&network, 1, MEMBER, &back(1));
                    next = 2;
                    turns.for_ms(4 * crate::tests::group_stack::TURN_MS);
                    assert_eq!(taken(&heard), [(Delete, SHARED.to_owned())], "{case}");
                }

                // Unanswered for a lease, it is asked again each time as it was the first.
                for _ in 0..6 {
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                }
                let asked = token_asks_of(&network, 1);
                let misses = sent == Sent::BackAndDropped;
                assert_eq!(asked.len() > 1, misses, "{asked:?}, {case}");
                assert_eq!(asked.is_empty(), !misses, "{asked:?}, {case}");
                let to_say_again = again_asks_of(&network, 1);
                assert_eq!(to_say_again.is_empty(), !misses, "{case}");
                assert_eq!(taken(&heard), [], "till it answers, {case}");
                if misses {
                    turns.until("the ask it answers", || {
                        token_asks_of(&network, 1).len() > asked.len()
                    });
                }
                let all = *all_asked_of(&network, 1).last().expect("the ask");
                let holds: &[_] = if misses { &[(5, OF_TWO)] } else { &[] };
                let mut after = answer_all(&network, MEMBER, all, false, next.into(), holds);
                if sent == Sent::AnotherLife {
                    let says = fx::declare_envelope_decl_token(fx::decl_token(5, 0, Some(OF_TWO)));
                    hand_in(&network, 1, MEMBER, &frame(after, says));
                    after += 1;
                }
                turns.for_ms(BEAT_MS);
                let told = [(Put, OF_TWO.to_owned()), (Delete, SHARED.to_owned())];
                let told = match sent {
                    Sent::Nothing | Sent::BackBehindTheJoin | Sent::BackAheadOfTheJoin => {
                        &told[..0]
                    }
                    Sent::AnotherLife => &told[..1],
                    Sent::BackAndDropped => &told[..],
                };
                assert_eq!(taken(&heard), told, "by its word, {case}");

                let asked = token_asks_of(&network, 1).len();
                let after = u8::try_from(after).expect("a number of one byte");
                for _ in 0..8 {
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, after));
                }
                let asks = token_asks_of(&network, 1).len();
                assert_eq!(asks, asked, "answered, asked no more, {case}");
                assert_eq!(taken(&heard), [], "{case}");
                SessionDrive::close(&*session);
            }
        });
    }

    /// An ask for the tokens that stand is heard by the whole group, and a node that names keys by the
    /// numbers of a list it holds may leave the group for it, but in one form. So the tokens of a member
    /// the session lost by its lease are asked for in that form alone, whatever the node beside it said:
    /// where something of the member went unheard since. One that sent nothing meanwhile is known whole, and
    /// one begun again says its tokens itself: neither is asked. The token is told there again once: with
    /// the JOIN of a member that goes on in its life, and by the word of one begun again.
    /// The CONTROLs are the token told alive and gone, and the ask for the rest beside that for the tokens.
    /// Turned red by an ask for tokens in another form (`GroupAsk::Keyed`), or by one made of a node of
    /// which nothing is missing (`group_member.scxml`, `known.back`). Run under each seed of `SEEDS`.
    #[test]
    fn a_lost_members_tokens_are_asked_for_where_no_node_may_leave_for_it() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        const OTHER: u8 = 8;
        /// The number of a key in a list, which no member declares.
        const NUMBER: u16 = 40;
        /// Past the lease of [`member_config`].
        const PAST_LEASE_MS: u64 = 11_000;
        /// What was lost of it as it was silent past its lease.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Lost {
            Nothing,
            Number,
            Life,
        }
        /// What the node beside the member said.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Other {
            Absent,
            Nothing,
            HoldsByNumber,
            Numbers,
            TookItBack,
            Spells,
        }
        let frame = |at: u8, said| encode_frame_with_declare(at.into(), fx::stamped(said), true);
        let subscribes = |number, key| fx::declare(fx::decl_subscriber(6, number, key));
        let holds =
            |id, number, key| fx::declare_envelope_decl_token(fx::decl_token(id, number, key));
        let turn_ms = 4 * crate::tests::group_stack::TURN_MS;
        let cases = [Lost::Nothing, Lost::Number, Lost::Life]
            .into_iter()
            .flat_map(|lost| {
                [
                    Other::Absent,
                    Other::Nothing,
                    Other::HoldsByNumber,
                    Other::Numbers,
                    Other::TookItBack,
                    Other::Spells,
                ]
                .map(|other| (lost, other))
            });
        let cases: Vec<_> = cases.collect();
        each_seed(|seed| {
            for (lost, other) in cases.iter().copied() {
                let case = format!("{lost:?}, beside {other:?}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                turns.until("the ask as the session joins", || {
                    asks_of(&network, 1, true).len() == 1
                });
                hand_in(&network, 1, MEMBER, &beacon(MEMBER));
                hand_in(&network, 1, MEMBER, &frame(0, holds(4, 0, Some(SHARED))));
                if other != Other::Absent {
                    hand_in(&network, 1, OTHER, &beacon(OTHER));
                }
                let says = match other {
                    Other::Absent | Other::Nothing => vec![],
                    Other::HoldsByNumber => vec![holds(5, NUMBER, None)],
                    Other::Numbers => vec![subscribes(NUMBER, None)],
                    Other::TookItBack => vec![
                        holds(5, NUMBER, None),
                        fx::declare_envelope_undecl_token(fx::undecl_token(5)),
                    ],
                    Other::Spells => vec![subscribes(0, Some("demo/b"))],
                };
                let mut said = 0;
                for declare in says {
                    hand_in(&network, 1, OTHER, &frame(said, declare));
                    said += 1;
                }
                turns.for_ms(BEAT_MS);
                let of_shared = || {
                    let told = taken(&heard).into_iter();
                    let shared = told.filter(|(_, key)| key == SHARED);
                    shared.map(|(kind, _)| kind).collect::<Vec<_>>()
                };
                assert_eq!(of_shared(), [Put], "CONTROL: {case}");
                turns.for_ms(PAST_LEASE_MS);
                assert_eq!(of_shared(), [Delete], "CONTROL: {case}");
                let before = token_asks_of(&network, 1).len();
                let again = asks_to_say_again(&network, 1);
                let asked = asks_of(&network, 1, true).len();

                let next = match lost {
                    Lost::Nothing => 1,
                    Lost::Number => 2,
                    Lost::Life => 0,
                };
                hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                let goes_on = lost != Lost::Life;
                let misses = lost == Lost::Number;
                // A key said by a number of no key heard is a word unread, which asks as a loss does.
                let unread = matches!(
                    other,
                    Other::HoldsByNumber | Other::Numbers | Other::TookItBack
                );
                if misses {
                    turns.until("the ask for its tokens", || {
                        token_asks_of(&network, 1).len() > before
                    });
                } else {
                    turns.for_ms(turn_ms);
                }
                let of_life = |goes: bool| -> &[_] {
                    if goes {
                        &[Put]
                    } else {
                        &[]
                    }
                };
                assert_eq!(of_shared(), of_life(goes_on), "with the JOIN, {case}");
                // Both are heard on, and neither answers.
                for _ in 0..6 {
                    if other != Other::Absent {
                        hand_in(&network, 1, OTHER, &beacon_at(OTHER, said));
                    }
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                }
                let rest = asks_of(&network, 1, true).len();
                assert_eq!(rest > asked, misses || unread, "for the rest, {case}");
                let of_tokens = token_asks_of(&network, 1).len();
                assert_eq!(
                    of_tokens > before,
                    misses || unread,
                    "for its tokens, {case}"
                );
                if misses {
                    let ask = *token_asks_of(&network, 1).last().expect("one ask at least");
                    answer(&network, MEMBER, ask, next.into(), &[(4, SHARED)]);
                } else if !goes_on {
                    // A node beside it was silent as long, and is asked for as one that goes on.
                    if other == Other::Absent {
                        let of_tokens = token_asks_of(&network, 1).len();
                        assert_eq!(of_tokens, before, "its own word is waited for, {case}");
                        let since = asks_to_say_again(&network, 1);
                        assert_eq!(since, again, "its own word is waited for, {case}");
                    }
                    let says = frame(next, holds(4, 0, Some(SHARED)));
                    hand_in(&network, 1, MEMBER, &says);
                }
                turns.for_ms(BEAT_MS);
                assert_eq!(of_shared(), of_life(!goes_on), "by its word, {case}");
                let leaves_for = token_asks_one_leaves_for(&network, 1, NUMBER);
                assert_eq!(leaves_for, [] as [u64; 0], "{case}");
                SessionDrive::close(&*session);
            }
        });
    }

    /// A session that has a liveliness subscriber with history asks its group for the tokens held each
    /// time it joins it, beside a node that never declared anything too: one that is heard on and one
    /// that is silent since. The end of its own link ends no member, so a token a member said before is
    /// told there once: neither gone with the link, nor again with the member's JOIN or its answer. The
    /// CONTROLs are the token told alive, and gone with the member's lease. Turned red by a link's end that
    /// takes what the members declared (`EngineState::read_group_end`), or by a token told again though it
    /// stood. Run under each seed of `SEEDS`.
    #[test]
    fn a_history_has_a_members_token_once_over_the_end_of_its_own_link() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        const HEARD_ON: u8 = 8;
        const SILENT: u8 = 7;
        /// Past the lease of [`member_config`].
        const PAST_LEASE_MS: u64 = 11_000;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", true);
            turns.until("the subscriber's ask", || {
                token_asks_of(&network, 1).len() == 1
            });
            for node in [MEMBER, HEARD_ON, SILENT] {
                hand_in(&network, 1, node, &beacon(node));
            }
            let token = fx::decl_token(4, 0, Some(SHARED));
            let said = fx::stamped(fx::declare_envelope_decl_token(token));
            let said = encode_frame_with_declare(0, said, true);
            hand_in(&network, 1, MEMBER, &said);
            turns.for_ms(BEAT_MS);
            let told = || {
                let told = taken(&heard).into_iter();
                told.map(|(kind, _)| kind).collect::<Vec<_>>()
            };
            assert_eq!(told(), [Put], "CONTROL: seed {seed:#x}");

            let joins = network.joins_of(1);
            let asked = token_asks_of(&network, 1).len();
            network.cut(1);
            turns.until("the session to join its group again", || {
                network.joins_of(1) > joins
            });
            turns.until("the ask again", || token_asks_of(&network, 1).len() > asked);
            assert_eq!(told(), [], "with its link, seed {seed:#x}");
            hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, 1));
            hand_in(&network, 1, HEARD_ON, &beacon(HEARD_ON));
            turns.for_ms(BEAT_MS);
            assert_eq!(told(), [], "with the JOIN, seed {seed:#x}");
            let ask = *token_asks_of(&network, 1).last().expect("one more");
            answer(&network, MEMBER, ask, 1, &[(4, SHARED)]);
            turns.for_ms(BEAT_MS);
            assert_eq!(told(), [], "by its answer, seed {seed:#x}");
            turns.for_ms(PAST_LEASE_MS);
            assert_eq!(told(), [Delete], "CONTROL: with its lease, seed {seed:#x}");
            SessionDrive::close(&*session);
        });
    }

    /// A node that names keys by numbers alone and left the group for good holds back no ask for the
    /// tokens of a member lost later, and neither does one lost with the member: the member's token is
    /// told alive again, once, however long the node has been gone, whether the session's own link ended
    /// behind the member's lease or not. The group is asked in the one form such a node stays for, and so
    /// it is for a member that declared nothing it heard. The CONTROL is the token told alive and gone.
    /// Turned red by an ask held back beside such a node, or by one in another form (`GroupAsk::Keyed`).
    /// Run under each seed of `SEEDS`.
    #[test]
    fn a_node_gone_for_good_holds_back_no_lost_members_token() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        const LIST: u8 = 8;
        /// The number of a key in a list, which no member declares.
        const NUMBER: u16 = 40;
        /// Past the lease of [`member_config`].
        const PAST_LEASE_MS: u64 = 11_000;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Lost {
            Lease,
            LeaseThenOwnLink,
        }
        // How long the node is gone as the member is lost, where there is one; how it is lost, and whether
        // it holds a token.
        let cases = [
            (Some(0), Lost::Lease, true),
            (Some(0), Lost::LeaseThenOwnLink, true),
            (Some(30_000), Lost::Lease, true),
            (Some(30_000), Lost::LeaseThenOwnLink, true),
            (Some(120_000), Lost::Lease, true),
            (None, Lost::Lease, false),
            (None, Lost::LeaseThenOwnLink, false),
        ];
        each_seed(|seed| {
            for (gone_ms, lost, holds) in cases {
                let case = format!("gone {gone_ms:?} ms, {lost:?}, holds {holds}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                turns.until("the ask as the session joins", || {
                    asks_of(&network, 1, true).len() == 1
                });
                let ask = asks_of(&network, 1, true)[0];
                let tokens: &[(u64, &str)] = if holds { &[(4, SHARED)] } else { &[] };
                hand_in(&network, 1, MEMBER, &beacon(MEMBER));
                // Declared as it is made: one said in the answer stood before this subscriber, which
                // asked for none of those.
                if holds {
                    let token = fx::declare_envelope_decl_token(fx::decl_token(4, 0, Some(SHARED)));
                    let token = encode_frame_with_declare(0, fx::stamped(token), true);
                    hand_in(&network, 1, MEMBER, &token);
                }
                let next = answer(&network, MEMBER, ask, holds.into(), &[]);
                let next = u8::try_from(next).expect("a few frames");
                if gone_ms.is_some() {
                    let listens = fx::declare(fx::decl_subscriber(6, NUMBER, None));
                    let listens = encode_frame_with_declare(0, fx::stamped(listens), true);
                    hand_in(&network, 1, LIST, &beacon(LIST));
                    hand_in(&network, 1, LIST, &listens);
                }
                for _ in 0..gone_ms.unwrap_or(0) / BEAT_MS {
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                }
                turns.for_ms(BEAT_MS);
                let of_shared = || {
                    let told = taken(&heard).into_iter();
                    let shared = told.filter(|(_, key)| key == SHARED);
                    shared.map(|(kind, _)| kind).collect::<Vec<_>>()
                };
                let once = |kind| if holds { vec![kind] } else { vec![] };
                assert_eq!(of_shared(), once(Put), "CONTROL: {case}");
                turns.for_ms(PAST_LEASE_MS);
                if lost != Lost::Lease {
                    let joins = network.joins_of(1);
                    network.cut(1);
                    turns.until("the session to join its group again", || {
                        network.joins_of(1) > joins
                    });
                }
                turns.for_ms(BEAT_MS);
                assert_eq!(of_shared(), once(Delete), "CONTROL: {case}");
                let before = token_asks_of(&network, 1).len();

                // It sent something more, which was lost.
                let next = next + 1;
                for _ in 0..3 {
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                    turns.for_ms(BEAT_MS);
                }
                let of_tokens = token_asks_of(&network, 1);
                assert!(of_tokens.len() > before, "{case}");
                let ask = *of_tokens.last().expect("one more than before");
                answer(&network, MEMBER, ask, next.into(), tokens);
                turns.for_ms(BEAT_MS);
                assert_eq!(of_shared(), once(Put), "{case}");
                let leaves_for = token_asks_one_leaves_for(&network, 1, NUMBER);
                assert_eq!(leaves_for, [] as [u64; 0], "{case}");
                SessionDrive::close(&*session);
            }
        });
    }

    /// What a session asks its group leaves a member nothing to hold of it: every Interest is of what
    /// stands alone, whether the member ends its answer or answers none and is asked again, and so none is
    /// ended. A member that kept one for what is to come would say its declarations once more
    /// to a session gone by then. The CONTROLs are the asks. Turned red by an ask for what is to come
    /// too, or by an end told of one (`GroupFace::ask_returned`). Run under each seed of `SEEDS`.
    #[test]
    fn what_a_session_asks_its_group_leaves_a_member_nothing_to_hold() {
        use wz_session_core::network_message::NetworkMessage;
        const MEMBER: u8 = 9;
        each_seed(|seed| {
            for answers in [true, false] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let asked = || asks_of(&network, 1, true);
                turns.until("the ask as the session joins", || asked().len() == 1);
                // One that may hold what it said before it was met is asked for it.
                let first = if answers { 0 } else { 3 };
                hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, first));
                let next = if answers {
                    answer(&network, MEMBER, asked()[0], 0, &[])
                } else {
                    first.into()
                };
                for _ in 0..16 {
                    turns.for_ms(BEAT_MS);
                    let beacon = beacon_at(MEMBER, u8::try_from(next).unwrap());
                    hand_in(&network, 1, MEMBER, &beacon);
                }
                let asks = asked().len();
                assert!(
                    if answers { asks == 1 } else { asks > 4 },
                    "CONTROL: {asks} asks, it answers: {answers}"
                );
                for (_, datagram) in network.datagrams.lock().unwrap().iter() {
                    walk_datagram(datagram, |message| {
                        if let Some(NetworkMessage::Interest(asked)) = message {
                            let of = (asked.c(), asked.f());
                            assert_eq!(of, (true, false), "it answers: {answers}");
                        }
                    });
                }
                SessionDrive::close(&*session);
            }
        });
    }

    /// A member that never ends its answer to an ask of tokens, as one that holds none may not, is
    /// asked on and on where a liveliness subscriber stands, and no ask of the group beside it is of
    /// what is to come but the ones for the members to say their tokens again, one beside each ask for
    /// those that stand but the subscriber's own (`docs/group-token-knowledge.md`, rules 4 and 5). The
    /// CONTROLs are those, and the asks of tokens over four leases. Turned red by an ask for what is to come too, made after that of the tokens
    /// (`GroupFace::ask_returned`). Run under each seed of `SEEDS`.
    #[test]
    fn an_answer_of_tokens_never_ended_leaves_no_ask_for_what_is_to_come() {
        use wz_session_core::interest_build::interest_body;
        use wz_session_core::network_message::NetworkMessage;
        const MEMBER: u8 = 9;
        /// The JOINs of the member over four leases of [`member_config`].
        const BEACONS: usize = 32;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, _heard) = subscribe(&session, "demo/alive/**", true);
            // Of each Interest that asks but to say the tokens again: its id, whether of what is to
            // come, whether of tokens.
            let asked = || {
                let mut asked = Vec::new();
                for (from, datagram) in network.datagrams.lock().unwrap().iter() {
                    walk_datagram(datagram, |message| match message {
                        Some(NetworkMessage::Interest(ask))
                            if *from == 1
                                && (ask.c() || ask.f())
                                && !Ask::of(&ask).is_some_and(|ask| ask.again) =>
                        {
                            let body =
                                interest_body(&ask.header_c_or_f).expect("an ask has a body");
                            asked.push((ask.interest_id, ask.f(), body.to()));
                        }
                        _ => {}
                    });
                }
                asked
            };
            turns.until("the ask as the session joins", || {
                !asks_of(&network, 1, true).is_empty()
            });
            // Let go of at its lease and met past the number it had, so what it sent is unheard.
            hand_in(&network, 1, MEMBER, &beacon(MEMBER));
            turns.for_ms(11_000);
            for _ in 0..BEACONS {
                hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, 1));
                turns.for_ms(BEAT_MS);
            }
            let asked = asked();
            let of_tokens = asked
                .iter()
                .filter(|(_, future, tokens)| !future && *tokens);
            let of_tokens = of_tokens.count();
            assert!(of_tokens > 4, "CONTROL: {asked:?}");
            let again = again_asks_of(&network, 1).len();
            assert_eq!(again, of_tokens - 1, "CONTROL: {asked:?}");
            let to_come = asked.iter().filter(|(_, future, _)| *future);
            assert_eq!(to_come.count(), 0, "{asked:?}");
            SessionDrive::close(&*session);
        });
    }

    /// What a member declares and takes back after its answer to the session's ask is heard though
    /// nothing asked for it, as a member says each to its group unasked. The CONTROL is the filter no
    /// subscriber opens. Turned red by a declaration read only in answer to an ask. Run under each seed
    /// of `SEEDS`.
    #[cfg(feature = "push")]
    #[test]
    fn what_a_member_declares_after_its_answer_is_heard_with_its_end() {
        use wz_session_core::locality::Locality;
        const MEMBER: u8 = 9;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            turns.until("the ask as the session joins", || {
                !asks_of(&network, 1, true).is_empty()
            });
            hand_in(&network, 1, MEMBER, &beacon(MEMBER));
            let ask = asks_of(&network, 1, true)[0];
            let next = answer(&network, MEMBER, ask, 0, &[]);
            let filter = session
                .declare_write_filter(
                    wz_capi_port::FilterPlane::Subscribers,
                    "demo/later",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares a filter")
                .id;
            turns.for_ms(BEAT_MS);
            assert!(session.write_filter_active(filter), "CONTROL: none yet");
            let later = fx::stamped(fx::declare(fx::decl_subscriber(6, 0, Some("demo/later"))));
            let later = encode_frame_with_declare(next, later, true);
            hand_in(&network, 1, MEMBER, &later);
            turns.until("the member's later subscriber", || {
                !session.write_filter_active(filter)
            });
            let ended = fx::stamped(fx::declare(fx::undecl_subscriber(6)));
            let ended = encode_frame_with_declare(next + 1, ended, true);
            hand_in(&network, 1, MEMBER, &ended);
            turns.until("its end", || session.write_filter_active(filter));
            session.undeclare_write_filter(filter);
            SessionDrive::close(&*session);
        });
    }

    /// An ask that waits behind a JOIN is made once that left, though the member ended its answer to
    /// the one before meanwhile, which was made before it was met: here a member that stood before the
    /// session. The CONTROL is that ask alone, made as the session joined. Turned red by an end of that
    /// answer read as one of the ask to come (`group_member.scxml`, `answer.end`), or by an ask put off
    /// and not made (`answer_awaited`). Run under each seed of `SEEDS`.
    #[cfg(feature = "interest-answer")]
    #[test]
    fn an_ask_that_waits_for_a_join_is_made_though_the_last_is_answered_meanwhile() {
        const MEMBER: u8 = 9;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let asked = || asks_of(&network, 1, true);
            turns.until("the ask as the session joins", || asked().len() == 1);
            hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, 3));
            answer(&network, MEMBER, asked()[0], 3, &[]);
            assert_eq!(asked().len(), 1, "CONTROL: nothing is asked yet");
            turns.until("the ask behind the JOIN", || asked().len() == 2);
            SessionDrive::close(&*session);
        });
    }

    /// An answer that names a key by a number its member was not heard to say the key of is no whole
    /// one: the member is asked again at once, for its tokens ahead of the rest, and its token
    /// is told once it is named by its key, whether it reads the ask to say its own again or answers as
    /// zenoh-pico does (`docs/group-token-knowledge.md`, rows 1 and 7). It is asked but once. The CONTROL
    /// is an answer that names the key, after which nothing is asked. Turned red by a Final read as the end of a
    /// whole answer though a key of it is unknown (`MulticastDispatcher::word_unread`). Run under each seed of
    /// `SEEDS`.
    #[test]
    fn an_answer_that_names_a_key_by_an_unknown_number_is_asked_for_again() {
        use LivelinessSampleKind::Put;
        const MEMBER: u8 = 9;
        each_seed(|seed| {
            for (by_number, reads) in [(false, false), (true, true), (true, false)] {
                let case = format!("by a number {by_number}, reads {reads}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let asks = || asks_of(&network, 1, true);
                turns.until("the ask as the session joins", || asks().len() == 1);
                let ask = asks()[0];
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", true);
                turns.for_ms(50);
                let before = asks().len();
                let asked = || asks().split_off(before);
                hand_in(&network, 1, MEMBER, &beacon(MEMBER));
                let after = if by_number {
                    let token = fx::declare_envelope_decl_token_with_interest(
                        fx::decl_token(4, 7, None),
                        ask,
                    );
                    let datagram = encode_frame_with_declare(0, fx::stamped(token), true);
                    hand_in(&network, 1, MEMBER, &datagram);
                    answer(&network, MEMBER, ask, 1, &[]);
                    turns.until("the ask past the number", || asked().len() == 1);
                    assert_eq!(taken(&heard), [], "nothing is told of a key unknown");
                    let all = all_asked_of(&network, 1)[before];
                    assert!(
                        all.stand.is_some() && all.again.is_some(),
                        "{all:?}, {case}"
                    );
                    answer_all(&network, MEMBER, all, reads, 2, &[(4, SHARED)])
                } else {
                    answer(&network, MEMBER, ask, 0, &[(4, SHARED)])
                };
                let after = u8::try_from(after).unwrap();
                turns.until("the token", || !heard.lock().unwrap().is_empty());
                for _ in 0..8 {
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, after));
                }
                assert_eq!(taken(&heard), [(Put, SHARED.to_owned())], "{case}");
                assert_eq!(
                    asked().len(),
                    usize::from(by_number),
                    "asked no more, {case}"
                );
                SessionDrive::close(&*session);
            }
        });
    }

    /// A member met by a JOIN that says it had sent something is asked as it is met: for its subscribers
    /// and queryables alone where it may have stood before the session, and, met once the session stood,
    /// for the tokens that stand and to say its own again ahead of them, as it may have said some unheard
    /// (`docs/group-token-knowledge.md`, rows 3 and 10). One that answers is asked once; one that does
    /// not, as one of zenoh's rules answers none, four times: at once, then an eighth of the lease, three
    /// and nine past that. It is asked no more till something of it is missing again, which has it asked
    /// for its tokens as often. The CONTROL is that second time. Turned red by a member met past its first
    /// number held to say all it has from there on (`group_member.scxml`, `known.stood` and
    /// `known.hole`), or by a beat with another number of asks (`NoWay`). Run under each seed of
    /// `SEEDS`.
    #[test]
    fn a_member_that_may_hold_more_is_asked_a_beat_or_until_it_answers() {
        const FIRST: u8 = 8;
        const MEMBER: u8 = 9;
        /// Longer than the lease in which a member met is held to have stood before.
        const PAST_LEASE_MS: u64 = 11_000;
        const STEP_MS: usize = 50;
        /// An eighth of the lease of [`member_config`].
        const EIGHTH_MS: usize = 1_250;
        each_seed(|seed| {
            for (late, answers) in [(false, false), (false, true), (true, false), (true, true)] {
                let case = format!("late {late}, answers {answers}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                turns.until("the ask as the session joins", || {
                    asks_of(&network, 1, true).len() == 1
                });
                if late {
                    // The lease is counted from the first member met, which goes with it.
                    hand_in(&network, 1, FIRST, &beacon(FIRST));
                    turns.for_ms(PAST_LEASE_MS);
                }
                let mut next = 3;
                for missed in [false, true] {
                    let case = format!("missed {missed}, {case}");
                    next += 2 * u8::from(missed);
                    let of_tokens = usize::from(late || missed);
                    let made = || {
                        [
                            asks_of(&network, 1, true),
                            again_asks_of(&network, 1),
                            token_asks_of(&network, 1),
                        ]
                        .map(|asks| asks.len())
                    };
                    // The eighths of the lease after its JOIN at which it was asked.
                    let mut asked_at = Vec::new();
                    for at in (0..30 * EIGHTH_MS).step_by(STEP_MS) {
                        if at % (2 * EIGHTH_MS) == 0 {
                            hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next));
                        }
                        let before = made();
                        turns.for_ms(STEP_MS as u64);
                        let more = made();
                        if more == before {
                            continue;
                        }
                        let [rest, again, tokens] = before;
                        let one = [rest + 1, again + of_tokens, tokens + of_tokens];
                        assert_eq!(more, one, "{at} ms, {case}");
                        asked_at.push((at + STEP_MS) / EIGHTH_MS);
                        if answers {
                            let all = *all_asked_of(&network, 1).last().expect("the ask");
                            let after = answer_all(&network, MEMBER, all, false, next.into(), &[]);
                            next = u8::try_from(after).expect("a number of one byte");
                        }
                    }
                    let beat: &[usize] = if answers { &[0] } else { &[0, 1, 3, 9] };
                    assert_eq!(asked_at, beat, "{case}");
                }
                assert_eq!(taken(&heard), [], "{case}");
                assert_eq!(
                    asks_of(&network, 1, false),
                    [] as [u64; 0],
                    "none is to be ended, {case}"
                );
                SessionDrive::close(&*session);
            }
        });
    }

    /// A member whose JOINs say the life it is in answers whole, so it is asked on where a whole beat
    /// had no answer: twice as far apart each time, from one lease to eight, as a node whose table has no
    /// row for this one stands and answers nothing for as long as that is so. A hole has it asked as
    /// often as at first, and its answer ends the asks. The CONTROL is that answer. Turned red by a beat
    /// begun anew for each that had none (`group_member.scxml`, `NoWay`), and by asks past the beat that
    /// have no time (`member_node.rs`, `Hours::due_ms`). Run under each seed of `SEEDS`.
    #[cfg(feature = "multicast-beside-unicast")]
    #[test]
    fn a_member_that_says_its_life_and_answers_nothing_is_asked_further_apart_each_time() {
        use crate::tests::group_wire::saying_life;
        const MEMBER: u8 = 9;
        const LIFE: u32 = 7;
        const STEP_MS: usize = 50;
        /// An eighth of the lease of [`member_config`].
        const EIGHTH_MS: usize = 1_250;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, _heard) = subscribe(&session, "demo/alive/**", false);
            turns.until("the ask as the session joins", || {
                asks_of(&network, 1, true).len() == 1
            });
            let mut next = 3;
            for (changes, eighths, asked) in [
                (1, 132, &[0, 1, 3, 9, 17, 33, 65, 129][..]),
                (2, 20, &[0, 1, 3, 9, 17][..]),
            ] {
                let mut asked_at = Vec::new();
                for at in (0..eighths * EIGHTH_MS).step_by(STEP_MS) {
                    if at % (2 * EIGHTH_MS) == 0 {
                        let join = saying_life(beacon_at(MEMBER, next), LIFE, changes);
                        hand_in(&network, 1, MEMBER, &join);
                    }
                    let before = asks_of(&network, 1, true).len();
                    turns.for_ms(STEP_MS as u64);
                    let more = asks_of(&network, 1, true).len() - before;
                    asked_at.extend((0..more).map(|_| (at + STEP_MS) / EIGHTH_MS));
                }
                assert_eq!(asked_at, asked, "{changes} changes, seed {seed:#x}");
                next += 2;
            }
            let all = *all_asked_of(&network, 1).last().expect("the ask");
            let before = asks_of(&network, 1, true).len();
            let after = answer_all(&network, MEMBER, all, true, u64::from(next) - 2, &[]);
            let next = u8::try_from(after).expect("a number of one byte");
            for _ in 0..40 {
                let join = saying_life(beacon_at(MEMBER, next), LIFE, 2);
                hand_in(&network, 1, MEMBER, &join);
                turns.for_ms(2 * EIGHTH_MS as u64);
            }
            let asked = asks_of(&network, 1, true).len() - before;
            assert_eq!(asked, 0, "CONTROL: it answered, seed {seed:#x}");
            SessionDrive::close(&*session);
        });
    }

    /// A token a member says again with each of its JOINs is told once, whether the repeat answers no
    /// Interest, the initial one, this session's ask or its subscriber's, and one another member
    /// says on the same key, under the same id or its own, is told for that member. The same id said
    /// on another key is a token of its own, of a member that started again: it is told, and the one
    /// the id named is told gone where no other says its key, at once, or, said in an answer, once
    /// the answer ends without it: said again by another id before, it stood all along and is told
    /// of to nobody. The CONTROL is that key said by an id of its own once it was told gone. Turned red by a repeat of an id bound anew, or by the first key kept
    /// (`RemoteTokens::told_declared`). Run under each seed of `SEEDS`.
    #[test]
    fn a_token_a_member_says_again_with_each_join_is_told_once() {
        use crate::tests::warnings;
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        const NEXT: u8 = 10;
        const OTHER: &str = "demo/alive/other";
        /// The Interest a repeat answers.
        #[derive(Clone, Copy, Debug)]
        enum Answers {
            None,
            Initial,
            Ask,
            Subscriber,
        }
        each_seed(|seed| {
            warnings::keep();
            for (at, answers) in [
                Answers::None,
                Answers::Initial,
                Answers::Ask,
                Answers::Subscriber,
            ]
            .into_iter()
            .enumerate()
            {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                turns.until("the ask as the session joins", || {
                    !asks_of(&network, 1, true).is_empty()
                });
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", true);
                turns.for_ms(50);
                let asks = asks_of(&network, 1, true);
                let interest = match answers {
                    Answers::None => None,
                    Answers::Initial => Some(0),
                    Answers::Ask => asks.first().copied(),
                    Answers::Subscriber => token_asks_of(&network, 1).first().copied(),
                };
                assert_eq!(
                    interest.is_some(),
                    at != 0,
                    "CONTROL: {answers:?} was asked"
                );
                let says = |member: u8, frame: u64, id: u64, key: &str| {
                    let token = fx::decl_token(id, 0, Some(key));
                    let said = match interest {
                        Some(ask) => fx::declare_envelope_decl_token_with_interest(token, ask),
                        None => fx::declare_envelope_decl_token(token),
                    };
                    let datagram = encode_frame_with_declare(frame, fx::stamped(said), true);
                    hand_in(&network, 1, member, &datagram);
                };
                let shared = (Put, SHARED.to_owned());
                hand_in(&network, 1, MEMBER, &beacon(MEMBER));
                for frame in 0..6u8 {
                    says(MEMBER, frame.into(), 4, SHARED);
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, frame + 1));
                    turns.for_ms(BEAT_MS);
                }
                assert_eq!(taken(&heard), core::slice::from_ref(&shared), "{answers:?}");
                hand_in(&network, 1, NEXT, &beacon(NEXT));
                says(NEXT, 0, 4, SHARED);
                says(NEXT, 1, 5, SHARED);
                turns.for_ms(50);
                assert_eq!(taken(&heard), [shared.clone(), shared], "{answers:?}");
                drop(warnings::take());
                says(MEMBER, 6, 4, OTHER);
                turns.for_ms(50);
                let other = (Put, OTHER.to_owned());
                assert_eq!(taken(&heard), core::slice::from_ref(&other), "{answers:?}");
                says(MEMBER, 7, 4, OF_THREE);
                turns.for_ms(50);
                let mut told = vec![(Delete, OTHER.to_owned()), (Put, OF_THREE.to_owned())];
                let ends_later = matches!(answers, Answers::Ask | Answers::Subscriber);
                if ends_later {
                    told.remove(0);
                }
                assert_eq!(taken(&heard), told, "{answers:?}");
                let mut kept = warnings::take();
                kept.retain(|line| line.contains("again on another key"));
                assert_eq!(kept.len(), 0, "{kept:?}");
                says(MEMBER, 8, 6, OTHER);
                turns.for_ms(50);
                let anew = if ends_later { vec![] } else { vec![other] };
                assert_eq!(taken(&heard), anew, "{answers:?}");
                SessionDrive::close(&*session);
            }
        });
    }

    /// Where a member sends from after it opened its transport anew the `nth` time.
    fn moved_to(member: u8, nth: usize) -> String {
        format!("udp/192.0.2.{member}:{}", 50_000 + nth)
    }

    /// `member` opens its transport anew at its `nth` address: a JOIN of the first number, and each
    /// of `tokens` said again from that number on.
    fn opens_anew(network: &Network, member: u8, nth: usize, tokens: &[(u64, &str)]) {
        let from = moved_to(member, nth);
        hand_in_from(network, 1, &from, &beacon(member));
        for (frame, (id, key)) in (0..).zip(tokens) {
            let token = fx::declare_envelope_decl_token(fx::decl_token(*id, 0, Some(key)));
            let datagram = encode_frame_with_declare(frame, fx::stamped(token), true);
            hand_in_from(network, 1, &from, &datagram);
        }
    }

    /// A member that opens its transport anew at each JOIN it hears, as zenoh-pico does, sends from
    /// a new address each time and says its tokens again from its first number on: it is one member,
    /// and each token is told once and never gone, for longer than its lease. The CONTROL is another
    /// member's token on the same key, told for itself. Turned red by a member met at another
    /// address whose token is told for itself (`pinned::said_by_node`), or by its tokens
    /// asked for as it begins (`docs/group-token-knowledge.md`, rule 6), which would have it open anew again
    /// where two others' tokens have one id. Run under each seed of `SEEDS`.
    #[test]
    fn a_member_that_opens_its_transport_anew_has_its_tokens_told_once() {
        use LivelinessSampleKind::Put;
        const MEMBER: u8 = 9;
        const ANOTHER: u8 = 10;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", true);
            turns.for_ms(50);
            let own = token_asks_of(&network, 1);
            assert_eq!(own.len(), 1, "CONTROL: the subscriber's");
            for nth in 0..7 {
                opens_anew(&network, MEMBER, nth, &[(4, SHARED)]);
                turns.for_ms(2_500);
            }
            assert_eq!(taken(&heard), [(Put, SHARED.to_owned())]);
            assert_eq!(token_asks_of(&network, 1), own, "asked for none it says");
            opens_anew(&network, ANOTHER, 0, &[(4, SHARED)]);
            turns.for_ms(50);
            assert_eq!(taken(&heard), [(Put, SHARED.to_owned())], "CONTROL");
            SessionDrive::close(&*session);
        });
    }

    /// A token a member declares by its key alone, under the id `0`, is that member's as one it numbers
    /// is: another member's on the same key is another, each goes with its own member, and one said
    /// again at another address of its node is the same token, which its node takes back there and which
    /// stands while the node does at either (`docs/group-token-knowledge.md`, the end of an address). A build
    /// without `sourced-tokens` holds one token by a `0`, as zenoh-pico does, and the first said by it
    /// stands: another key by it is told of nothing and ends nothing. The CONTROL is each told alive. Turned red by a token held under no member
    /// (`MappingSpaces::sourced`), which stays as its member goes, or by one that stays at the address
    /// it was said at (`registry::name_entity`). Run under each seed of `SEEDS`.
    #[test]
    fn a_token_a_member_declares_by_its_key_is_that_members() {
        use LivelinessSampleKind::{Delete, Put};
        const MOVES: u8 = 9;
        const LEAVES: u8 = 10;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", true);
            turns.for_ms(50);
            opens_anew(&network, MOVES, 0, &[(0, SHARED), (0, OF_TWO)]);
            turns.for_ms(50);
            let held = |keys: [&str; 2]| {
                let held = if cfg!(feature = "sourced-tokens") {
                    2
                } else {
                    1
                };
                keys[..held]
                    .iter()
                    .map(|key| (Put, key.to_string()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(taken(&heard), held([SHARED, OF_TWO]), "CONTROL");
            opens_anew(&network, LEAVES, 0, &[(0, SHARED), (0, OF_THREE)]);
            turns.for_ms(50);
            assert_eq!(taken(&heard), held([SHARED, OF_THREE]), "the other's too");
            opens_anew(&network, MOVES, 1, &[(0, SHARED), (0, OF_TWO)]);
            turns.for_ms(50);
            assert_eq!(taken(&heard), [], "one node's, at whichever address");
            let from = moved_to(MOVES, 1);
            let (taken_back, ends) = if cfg!(feature = "sourced-tokens") {
                (
                    OF_TWO,
                    [
                        (LEAVES, 0, Some(OF_THREE)),
                        (MOVES, 1, None),
                        (MOVES, 0, Some(SHARED)),
                    ],
                )
            } else {
                let ends = [
                    (LEAVES, 0, Some(SHARED)),
                    (MOVES, 1, None),
                    (MOVES, 0, None),
                ];
                (SHARED, ends)
            };
            let back = fx::declare(fx::undecl_token_naming(0, 0, taken_back));
            let back = encode_frame_with_declare(2, fx::stamped(back), true);
            hand_in_from(&network, 1, &from, &back);
            turns.for_ms(50);
            assert_eq!(
                taken(&heard),
                [(Delete, taken_back.to_owned())],
                "taken back"
            );
            let mut close = [0u8; 8];
            let len = encode_multicast_close_into_slice(&mut close).expect("a close");
            for (member, nth, own) in ends {
                hand_in_from(&network, 1, &moved_to(member, nth), &close[..len]);
                turns.for_ms(50);
                let gone: Vec<_> = own
                    .map(|key| (Delete, key.to_owned()))
                    .into_iter()
                    .collect();
                assert_eq!(taken(&heard), gone, "with member {member}");
            }
            SessionDrive::close(&*session);
        });
    }

    /// What a member did not say again as it opened its transport anew is told gone by a lease after the
    /// address it said it at ended, and nothing else of it (`docs/group-token-knowledge.md`, row 11): the
    /// group is asked for nothing, as each thing it said since it began was heard (rule 6). What it did
    /// say again stands until the member goes. The CONTROLs are nothing told gone while the address it left
    /// is within its lease, and what stands told gone at last. Turned red by what a member declared taken
    /// for said at each of its addresses (`Duty::SweepFormer`), or by what it said at the one it
    /// left told gone with it. Run under each seed of `SEEDS`.
    #[test]
    fn what_a_member_does_not_say_again_as_it_opens_anew_is_told_gone() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        /// Four JOINs in the lease the member states.
        const JOIN_MS: u64 = 2_500;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", true);
            turns.for_ms(50);
            let own = token_asks_of(&network, 1);
            assert_eq!(own.len(), 1, "CONTROL: the subscriber's");
            opens_anew(&network, MEMBER, 0, &[(4, SHARED), (5, OF_TWO)]);
            turns.for_ms(JOIN_MS);
            assert_eq!(
                taken(&heard),
                [(Put, SHARED.to_owned()), (Put, OF_TWO.to_owned())]
            );
            let asked = asks_of(&network, 1, true);
            opens_anew(&network, MEMBER, 1, &[(4, SHARED)]);
            turns.for_ms(WITHIN_BEAT_MS);
            assert_eq!(taken(&heard), [], "CONTROL: within its lease");
            let from = moved_to(MEMBER, 1);
            for _ in 0..8 {
                hand_in_from(&network, 1, &from, &beacon_at(MEMBER, 1));
                turns.for_ms(JOIN_MS);
            }
            assert_eq!(taken(&heard), [(Delete, OF_TWO.to_owned())]);
            assert_eq!(token_asks_of(&network, 1), own, "for no token");
            assert_eq!(asks_of(&network, 1, true), asked, "nor for the rest");
            turns.for_ms(8 * JOIN_MS);
            assert_eq!(taken(&heard), [(Delete, SHARED.to_owned())], "CONTROL");
            SessionDrive::close(&*session);
        });
    }

    /// A node that starts anew at a new address under the zid it had gives its first ids to other
    /// keys: the token an id names now is told alive at once, and the one it named at the address it left
    /// is told gone with that address's lease, as a node numbers what it declares for each address apart
    /// (`docs/group-token-knowledge.md`, row 11). The CONTROLs are the id said on its own key, told of to
    /// nobody, and nothing told gone within that lease. Turned red by an id taken for its token at another
    /// address whatever its key (`pinned::said_by_node`), or by one address's id that takes the other's
    /// place (`wire_id::at_address`). Run under each seed of `SEEDS`.
    #[test]
    fn a_token_id_that_names_another_key_at_a_new_address_is_a_token_of_its_own() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", true);
            turns.for_ms(50);
            opens_anew(&network, MEMBER, 0, &[(4, SHARED), (5, OF_TWO)]);
            turns.for_ms(2_500);
            drop(taken(&heard));
            opens_anew(&network, MEMBER, 1, &[(4, OF_THREE), (5, OF_TWO)]);
            turns.for_ms(50);
            assert_eq!(taken(&heard), [(Put, OF_THREE.to_owned())]);
            let goes_on = |beacons: u8| {
                for _ in 0..beacons {
                    turns.for_ms(2_500);
                    let from = moved_to(MEMBER, 1);
                    hand_in_from(&network, 1, &from, &beacon_at(MEMBER, 2));
                }
            };
            goes_on(2);
            assert_eq!(taken(&heard), [], "CONTROL: within its lease");
            goes_on(6);
            let gone = (Delete, SHARED.to_owned());
            assert_eq!(taken(&heard), [gone], "once, and no other");
            SessionDrive::close(&*session);
        });
    }

    /// A member whose datagrams were lost for longer than its lease, and which is heard again, has
    /// its token told alive again, once, whether or not the subscriber asked for history: the
    /// token was told gone, and the member, which lost nothing, says it no more of itself. The key
    /// another member says all along is told neither gone nor alive. The number its first JOIN states
    /// says that nothing of it went unheard, so the session knows what it holds and asks nothing. It is so
    /// for each loss. The CONTROL is the token told gone. Turned red by a life that goes on told nothing of
    /// (`group_member.scxml`, `tell_held`), or by a silence taken for a hole (`known.back`). Run under
    /// each seed of `SEEDS`.
    #[test]
    fn a_member_lost_and_heard_again_has_its_token_told_alive_again_once() {
        use LivelinessSampleKind::{Delete, Put};
        each_seed(|seed| {
            for history in [false, true] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let (members, heard) = three_that_say(&turns, &network, history);
                for loss in 1..=2 {
                    network.unheard.lock().unwrap().push((2, 1));
                    turns.until("CONTROL: the token of the member not heard to go", || {
                        !heard.lock().unwrap().is_empty()
                    });
                    turns.for_ms(200);
                    assert_eq!(taken(&heard), [(Delete, OF_TWO.to_owned())], "loss {loss}");
                    let before = asks_of(&network, 1, true).len();
                    network.unheard.lock().unwrap().clear();
                    turns.until("the token of the member heard again", || {
                        !heard.lock().unwrap().is_empty()
                    });
                    turns.for_ms(1_000);
                    assert_eq!(
                        taken(&heard),
                        [(Put, OF_TWO.to_owned())],
                        "loss {loss}, history {history}"
                    );
                    let asks = asks_of(&network, 1, true).len();
                    assert_eq!(asks - before, 0, "nothing of it is missing");
                }
                for member in &members {
                    SessionDrive::close(&**member);
                }
            }
        });
    }

    /// A session whose own link to the group was lost, and which joined it again within its members'
    /// leases, is told of none of their tokens, gone or alive: the end of a link is no word of a member's,
    /// each of which was heard before and says its next number. It is so for each loss, whether or not the
    /// subscriber asked for history. The CONTROL is a member that leaves, whose key none else says is told
    /// gone. Turned red by a link's end that takes what the members declared
    /// (`EngineState::read_group_end`). Run under each seed of `SEEDS`.
    #[test]
    fn a_session_that_joins_its_group_again_is_told_of_no_token_that_stood_on() {
        use LivelinessSampleKind::Delete;
        each_seed(|seed| {
            for history in [false, true] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let (members, heard) = three_that_say(&turns, &network, history);
                for loss in 1..=2 {
                    let joins = network.joins_of(1);
                    network.cut(1);
                    turns.until("the session to join its group again", || {
                        network.joins_of(1) > joins
                    });
                    turns.for_ms(2_000);
                    assert_eq!(taken(&heard), [], "loss {loss}, history {history}");
                }
                let [first, second, third] = &members;
                SessionDrive::close(&**second);
                turns.until("CONTROL: the key of the one that left", || {
                    !heard.lock().unwrap().is_empty()
                });
                turns.for_ms(200);
                assert_eq!(taken(&heard), [(Delete, OF_TWO.to_owned())], "{history}");
                for member in [first, third] {
                    SessionDrive::close(&**member);
                }
            }
        });
    }

    /// The ask of a member heard again of which something is missing is one datagram, which the group may
    /// lose: it is asked again till it answers, and the token it declared meanwhile is told alive once. The
    /// one it held is told alive with its return. The CONTROL is nothing told of the other while the member
    /// hears nothing. Turned red by a return asked for once (`group_member.scxml`, `window.over`), or by a
    /// repeated answer told again. Run under each seed of `SEEDS`.
    #[test]
    fn a_member_heard_again_that_missed_the_ask_is_asked_again() {
        use LivelinessSampleKind::{Delete, Put};
        const MEANWHILE: &str = "demo/alive/meanwhile";
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let (members, heard) = three_that_say(&turns, &network, false);
            *network.unheard.lock().unwrap() = vec![(2, 1)];
            turns.until("CONTROL: the token of the member not heard to go", || {
                !heard.lock().unwrap().is_empty()
            });
            assert_eq!(taken(&heard), [(Delete, OF_TWO.to_owned())]);
            members[1]
                .declare_entity_on_wire(
                    MEANWHILE,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            turns.for_ms(200);
            let before = asks_of(&network, 1, true).len();
            // The member is heard again, and hears nothing of the first yet.
            *network.unheard.lock().unwrap() = vec![(1, 2)];
            turns.until("the token of the member that is back", || {
                !heard.lock().unwrap().is_empty()
            });
            turns.for_ms(300);
            let asked = asks_of(&network, 1, true).len();
            assert!(asked > before, "CONTROL: asked for");
            let held = [(Put, OF_TWO.to_owned())];
            assert_eq!(taken(&heard), held, "CONTROL: and answered by nobody");
            network.unheard.lock().unwrap().clear();
            turns.until("the token of the member asked again", || {
                !heard.lock().unwrap().is_empty()
            });
            turns.for_ms(200);
            let asked = asks_of(&network, 1, true).len();
            turns.for_ms(3_000);
            assert_eq!(taken(&heard), [(Put, MEANWHILE.to_owned())]);
            assert_eq!(
                asks_of(&network, 1, true).len(),
                asked,
                "heard whole, asked no more"
            );
            for member in &members {
                SessionDrive::close(&**member);
            }
        });
    }

    /// An answer of a member heard again that ends with one of its declarations lost is no whole
    /// one: its frames' numbers say so, and it is asked for again, what it held before told once
    /// (`docs/group-token-knowledge.md`, rows 1, 2 and 9). Nothing it did not say is told gone by that end,
    /// nor by the end of an answer to an ask before the last: the token it took back meanwhile is, by the
    /// answer heard whole (row 7), and the one it declared is told alive then. The CONTROL is the ask at
    /// the return. Turned red by a Final read as the end of a whole answer though a number before it is
    /// missing (`MulticastDispatcher::answer_end`), or by one that names an ask before the last
    /// (`GroupNotes::own_ask`). Run under each seed of `SEEDS`.
    #[test]
    fn a_returned_members_answer_with_a_declaration_lost_is_asked_for_again() {
        use LivelinessSampleKind::{Delete, Put};
        const MEMBER: u8 = 9;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
            hand_in(&network, 1, MEMBER, &says_two(MEMBER, 600, OF_TWO));
            let both = |kind| [SHARED, OF_TWO].map(|key: &str| (kind, key.to_owned()));
            let told = || {
                turns.until("the member's tokens", || heard.lock().unwrap().len() == 2);
                let mut told = taken(&heard);
                told.sort_by(|(_, a), (_, b)| a.cmp(b));
                told
            };
            assert_eq!(told(), both(Put), "CONTROL: told alive");
            assert_eq!(told(), both(Delete), "CONTROL: they go at its lease");
            // The asks after the one the session made as it joined.
            let asked = || all_asked_of(&network, 1).split_off(1);
            assert!(asked().is_empty(), "CONTROL: none before the return");
            // The number of the member's next frame, which its JOINs state: its frame 2 took the
            // second token back unheard.
            let next = std::cell::Cell::new(3u8);
            let hand = |number: u8, declare| {
                let datagram = encode_frame_with_declare(number.into(), fx::stamped(declare), true);
                hand_in(&network, 1, MEMBER, &datagram);
            };
            let end = fx::declare_envelope_decl_final_with_interest;
            // The frames of its answer to `asked` that are heard: its two tokens, and its two ends.
            let answer = |asked: Asked, frames: &[u8]| {
                let stand = asked.stand.expect("its tokens are asked for");
                let token = |of, key| {
                    let token = fx::decl_token(of, 0, Some(key));
                    fx::declare_envelope_decl_token_with_interest(token, stand)
                };
                for frame in frames {
                    let declare = match frame {
                        0 => token(4, SHARED),
                        1 => token(6, OF_THREE),
                        2 => end(stand),
                        _ => end(asked.rest),
                    };
                    hand(next.get() + frame, declare);
                }
                next.set(next.get() + 4);
            };
            hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next.get()));
            turns.until("CONTROL: the ask at the return", || asked().len() == 1);
            assert_eq!(told(), both(Put), "with its JOIN");
            answer(asked()[0], &[0, 2, 3]);
            let beats = |joins: usize| {
                for _ in 0..joins {
                    turns.for_ms(BEAT_MS);
                    hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, next.get()));
                }
            };
            beats(1);
            turns.until("the ask for the answer with a hole", || asked().len() == 2);
            // The end of the first ask's answer ends none of the second's.
            hand(next.get(), end(asked()[0].rest));
            next.set(next.get() + 1);
            beats(2);
            turns.until("the ask past another's end", || asked().len() == 3);
            assert_eq!(taken(&heard), [], "of no whole answer");
            answer(asked()[2], &[0, 1, 2, 3]);
            beats(8);
            let told = [(Put, OF_THREE.to_owned()), (Delete, OF_TWO.to_owned())];
            assert_eq!(taken(&heard), told);
            assert_eq!(asked().len(), 3, "heard whole, asked no more");
            SessionDrive::close(&*session);
        });
    }

    /// The tokens two nodes of zenoh-pico hold under one id, as each counts its own from one, are said
    /// again to each ask for those that stand, and a third such node opens its transport anew at them, at
    /// another address (`vendor/zenoh-pico/src/session/liveliness.c` @
    /// `ret = _z_keyexpr_equals(pkeyexpr, &ke) ? _Z_RES_OK : _Z_ERR_KEYEXPR_NOT_MATCH;`). A loss of one
    /// of the two has the group asked once, and the third is asked for no token that stands as it begins
    /// again: it opens anew once and stands, its token told of no second time
    /// (`docs/group-token-knowledge.md`, rule 6). The CONTROL is that it opened anew at that ask. Turned red
    /// by a node asked for them as it begins (`group_member.scxml`, `known.unknown`). Run under
    /// each seed of `SEEDS`.
    #[test]
    fn a_node_that_opens_anew_at_an_ask_is_not_asked_so_again() {
        use LivelinessSampleKind::Put;
        const STEP_MS: u64 = BEAT_MS / 2;
        const HOLDERS: [(u8, &str); 2] = [(8, SHARED), (9, OF_TWO)];
        const THIRD: u8 = 10;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
            let mut opened = 0;
            for (holder, key) in HOLDERS {
                opens_anew(&network, holder, 0, &[(1, key)]);
            }
            opens_anew(&network, THIRD, opened, &[(1, OF_THREE)]);
            let mut next = [1u8; 3];
            let mut answered = 0;
            // Four leases.
            for step in 0..64 {
                turns.for_ms(STEP_MS);
                for all in all_asked_of(&network, 1).split_off(answered) {
                    answered += 1;
                    for ((holder, key), next) in HOLDERS.into_iter().zip(&mut next) {
                        let from = moved_to(holder, 0);
                        let mut says = |declare| {
                            let number = u64::from(*next);
                            let said =
                                encode_frame_with_declare(number, fx::stamped(declare), true);
                            hand_in_from(&network, 1, &from, &said);
                            *next += 1;
                        };
                        if let Some(id) = all.stand {
                            let token = fx::decl_token(1, 0, Some(key));
                            says(fx::declare_envelope_decl_token_with_interest(token, id));
                            says(fx::declare_envelope_decl_final_with_interest(id));
                        }
                        says(fx::declare_envelope_decl_final_with_interest(all.rest));
                    }
                    if all.stand.is_some() {
                        // It hears both, and nothing more of the ask on the socket it lets go of.
                        opened += 1;
                        opens_anew(&network, THIRD, opened, &[(1, OF_THREE)]);
                        next[2] = 1;
                    } else {
                        let end = fx::declare_envelope_decl_final_with_interest(all.rest);
                        let end = encode_frame_with_declare(next[2].into(), fx::stamped(end), true);
                        hand_in_from(&network, 1, &moved_to(THIRD, opened), &end);
                        next[2] += 1;
                    }
                }
                if step == 8 {
                    // One frame of the second is lost, a value on a key nobody here hears.
                    next[1] += 1;
                }
                if step % 2 == 0 {
                    for ((member, nth), next) in
                        [(HOLDERS[0].0, 0), (HOLDERS[1].0, 0), (THIRD, opened)]
                            .into_iter()
                            .zip(next)
                    {
                        let from = moved_to(member, nth);
                        hand_in_from(&network, 1, &from, &beacon_at(member, next));
                    }
                }
            }
            assert_eq!(opened, 1, "at the ask for the loss alone, seed {seed:#x}");
            let told = [SHARED, OF_TWO, OF_THREE].map(|key| (Put, key.to_owned()));
            assert_eq!(taken(&heard), told, "seed {seed:#x}");
            SessionDrive::close(&*session);
        });
    }

    /// Two members lost together and heard again one after the other: the key both say, told gone
    /// with the last of them, is told alive with the first that returns and not with the second,
    /// each with its own key. The third's own losses are the same whether it lost the first too,
    /// so the ask reaches a member that has to admit the first again. The CONTROL is the three
    /// keys told gone. Turned red by a return told of a key while another member's row on it
    /// stands, or by one told of none (`DirectSink::said_beside`), and by an ask that leaves
    /// ahead of the JOIN its member admits the session by (`GroupTx::join_ahead`). Run under each
    /// seed of `SEEDS`.
    #[test]
    fn a_key_two_lost_members_say_is_told_alive_with_the_first_that_returns() {
        use LivelinessSampleKind::{Delete, Put};
        let sorted = |heard: &Heard| {
            let mut told = taken(heard);
            told.sort_by(|a, b| a.1.cmp(&b.1));
            told
        };
        let each = |kind: LivelinessSampleKind, keys: &[&str]| -> Vec<_> {
            keys.iter().map(|key| (kind, (*key).to_owned())).collect()
        };
        each_seed(|seed| {
            for both_ways in [false, true] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let (members, heard) = three_that_say(&turns, &network, false);
                {
                    let mut unheard = network.unheard.lock().unwrap();
                    unheard.extend([(2, 1), (3, 1)]);
                    if both_ways {
                        unheard.extend([(1, 2), (1, 3)]);
                    }
                }
                turns.until("CONTROL: the three keys to go", || {
                    heard.lock().unwrap().len() == 3
                });
                // Past the lease of the ones that hear the first no more, too.
                turns.for_ms(1_000);
                assert_eq!(
                    sorted(&heard),
                    each(Delete, &[SHARED, OF_THREE, OF_TWO]),
                    "both ways: {both_ways}"
                );
                for (returning, expected) in [(2, &[SHARED, OF_TWO][..]), (3, &[OF_THREE][..])] {
                    network
                        .unheard
                        .lock()
                        .unwrap()
                        .retain(|(from, to)| *from != returning && *to != returning);
                    turns.until("the returned member's own key", || {
                        heard.lock().unwrap().len() >= expected.len()
                    });
                    turns.for_ms(1_000);
                    assert_eq!(
                        sorted(&heard),
                        each(Put, expected),
                        "both ways: {both_ways}, member {returning}"
                    );
                }
                for member in &members {
                    SessionDrive::close(&**member);
                }
            }
        });
    }

    /// A key a member of the group says and a router at the end of a link says is told gone once,
    /// as the last of the two ends, whichever goes first: the first takes its own key alone. The
    /// CONTROLs are both nodes' own keys, alive before and gone with each. Turned red by a
    /// member's loss that asks the group's rows alone, or a link's that asks no group's
    /// (`still_said`), in a build whose links and groups are numbered apart (`link-sets`) too. Run
    /// under each seed of `SEEDS`, the clock standing still.
    #[cfg(feature = "multicast-beside-unicast")]
    #[test]
    fn a_key_a_member_and_a_link_say_is_told_gone_once_as_the_last_of_them_ends() {
        use crate::tests::sim::{Sim, SESSION_HOST, STAND_IN_AT};
        use crate::tests::world_group::open_member_under;
        use crate::tests::{CatchAll, Command};
        use std::net::{IpAddr, Ipv4Addr};
        use LivelinessSampleKind::Delete;
        const OF_LINK: &str = "demo/alive/link";
        const OF_MEMBER: &str = "demo/alive/member";
        let gone = |keys: &[&str]| -> Vec<_> {
            keys.iter().map(|key| (Delete, (*key).to_owned())).collect()
        };
        each_seed(|seed| {
            for link_first in [true, false] {
                let sim = Sim::new(seed);
                let router = sim.stand_in(CatchAll::None);
                let session = open_member_under(
                    &sim,
                    SESSION_HOST,
                    0xa1,
                    |config| config.set_dial([format!("udp/{STAND_IN_AT}")]),
                    |_| {},
                );
                let _turned = sim.beside(&session);
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
                let member = open_member_under(&sim, at, 0xc5, |_| {}, |_| {});
                let _member_turned = sim.beside(&member);
                for key in [SHARED, OF_MEMBER] {
                    member
                        .declare_entity_on_wire(
                            key,
                            WireKey::literal(),
                            None,
                            wz_capi_port::ListenerAsk::token(()),
                        )
                        .expect("the engine has liveliness");
                }
                router.send(Command::DeclareToken(4, SHARED));
                router.send(Command::DeclareToken(5, OF_LINK));
                let has = |own: &str| heard.lock().unwrap().iter().any(|(_, key)| key == own);
                sim.turns_until("CONTROL: both nodes' tokens", || {
                    has(OF_LINK) && has(OF_MEMBER)
                });
                sim.turns_to_rest();
                taken(&heard);
                let ends = |of_link: bool| {
                    let own = if of_link {
                        router.send(Command::Close);
                        OF_LINK
                    } else {
                        SessionDrive::close(&*member);
                        OF_MEMBER
                    };
                    sim.turns_until("the ended node's own key to go", || has(own));
                    sim.turns_to_rest();
                    (own, taken(&heard))
                };
                let (own, told) = ends(link_first);
                assert_eq!(told, gone(&[own]), "link first: {link_first}");
                let (own, told) = ends(!link_first);
                assert_eq!(told, gone(&[SHARED, own]), "link first: {link_first}");
                SessionDrive::close(&*session);
            }
        });
    }

    /// A node that is a member of the group and the peer of a link is handed once to a list of the
    /// session's nodes, as the peer, and again as the member once the link went; a link whose node
    /// announced itself a router is that of another list, which leaves the member. Turned red by a
    /// walk that hands each member whatever the links are (`wz_capi_port::each_known_node`). Run
    /// under each seed of `SEEDS`.
    #[cfg(all(feature = "multicast-beside-unicast", feature = "listen"))]
    #[test]
    fn a_member_a_link_reaches_too_is_listed_once() {
        use crate::tests::sim::{Sim, SESSION_HOST};
        use crate::tests::world_group::open_member_under;
        use crate::tests::{client_config, config_zid, listened};
        use std::net::{IpAddr, Ipv4Addr};
        use wz_capi_port::KnownNode;
        use wz_session_core::WhatAmI;
        const NODE: u8 = 0xc5;
        const THIRD: u8 = 0xd6;
        let host = |last| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        each_seed(|seed| {
            for role in [WhatAmI::Peer, WhatAmI::Router] {
                let sim = Sim::new(seed);
                let session = open_member_under(
                    &sim,
                    SESSION_HOST,
                    0xa1,
                    |config| {
                        config.max_faces = 1;
                        config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]);
                    },
                    |_| {},
                );
                let member = open_member_under(&sim, host(5), NODE, |_| {}, |_| {});
                let _member_turned = sim.beside(&member);
                let third = open_member_under(&sim, host(6), THIRD, |_| {}, |_| {});
                let _third_turned = sim.beside(&third);
                let endpoint = listened(&session).pop().expect("one port is bound");
                let _turned = sim.beside(&session);
                let link = sim.open_ip_on(
                    host(7),
                    client_config()
                        .with(|config| crate::CoopConfig {
                            whatami: role,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(NODE),
                            ..asks
                        })
                        .dial(vec![endpoint]),
                );
                let _link_turned = sim.beside(&link);
                sim.turns_until("CONTROL: a link and two members", || {
                    session.faces_up() == 1 && session.group_member_zids().len() == 2
                });
                let listed = || {
                    let (mut peers, mut members) = (Vec::new(), Vec::new());
                    wz_capi_port::each_known_node(&*session, |node| match node {
                        KnownNode::Peer(peer) => peers.push(peer.zid.as_slice()[0]),
                        KnownNode::GroupMember(zid) => members.push(zid.as_slice()[0]),
                    });
                    members.sort_unstable();
                    (peers, members)
                };
                let members = match role {
                    WhatAmI::Peer => vec![THIRD],
                    _ => vec![NODE, THIRD],
                };
                assert_eq!(listed(), (vec![NODE], members), "{role:?}");
                let reaches = |node, falls_back| {
                    wz_capi_port::SessionApi::reaches_node(&*session, node, falls_back)
                };
                assert!(reaches(&[NODE; 4], false), "{role:?}: by its link");
                assert!(reaches(&[NODE, NODE, NODE, NODE, 0], false), "padded");
                assert!(!reaches(&[THIRD; 4], false), "{role:?}: a member alone");
                assert!(reaches(&[THIRD; 4], true), "{role:?}: by its group");
                assert!(!reaches(&[NODE; 3], true), "{role:?}: another node");
                SessionDrive::close(&*link);
                sim.turns_until("the link's end", || session.faces_up() == 0);
                assert_eq!(listed(), (vec![], vec![NODE, THIRD]), "{role:?}: unlinked");
                assert!(!reaches(&[NODE; 4], false), "{role:?}: unlinked");
                assert!(reaches(&[NODE; 4], true), "{role:?}: by its group now");
                SessionDrive::close(&*third);
                SessionDrive::close(&*member);
                SessionDrive::close(&*session);
            }
        });
    }

    /// A walk of the peers goes on from the place of the peer before it, so it reads the table once
    /// whatever it holds: a link that came up behind it, in the place of one that ended, is no peer
    /// of that walk, and one that stands is read once. The CONTROL is the next walk, which reads the
    /// new link first. Turned red by a key that is not the place, as the face's id was, for which
    /// each peer read was a search of the whole table (`wz_capi_port::SessionApi::next_peer`). Run
    /// under each seed of `SEEDS`.
    #[cfg(feature = "listen")]
    #[test]
    fn a_walk_of_the_peers_goes_on_from_the_place_it_stood_at() {
        use crate::tests::sim::{Sim, SESSION_HOST};
        use crate::tests::world_group::open_member_under;
        use crate::tests::{client_config, config_zid, listened};
        use std::net::{IpAddr, Ipv4Addr};
        use wz_capi_port::SessionApi;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let session = open_member_under(
                &sim,
                SESSION_HOST,
                0xa1,
                |config| {
                    config.max_faces = 2;
                    config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]);
                },
                |_| {},
            );
            let endpoint = listened(&session).pop().expect("one port is bound");
            let _turned = sim.beside(&session);
            let dialled = |last: u8| {
                sim.open_ip_on(
                    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last)),
                    client_config()
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(last),
                            ..asks
                        })
                        .dial(vec![endpoint.clone()]),
                )
            };
            let next = |from| {
                SessionApi::next_peer(&*session, from)
                    .map(|(key, peer)| (key, peer.zid.as_slice()[0]))
            };
            let first = dialled(5);
            let _first_turned = sim.beside(&first);
            sim.turns_until("the first link", || session.faces_up() == 1);
            let second = dialled(6);
            let _second_turned = sim.beside(&second);
            sim.turns_until("the second link", || session.faces_up() == 2);
            let (at, node) = next(0).expect("the first link's peer");
            assert_eq!(node, 5);
            let (past, node) = next(at + 1).expect("the second link's peer");
            assert_eq!(node, 6);
            SessionDrive::close(&*first);
            sim.turns_until("the first link's end", || session.faces_up() == 1);
            let third = dialled(7);
            let _third_turned = sim.beside(&third);
            sim.turns_until("the third link", || session.faces_up() == 2);
            assert_eq!(next(past + 1), None, "seed {seed}: behind the walk");
            assert_eq!(next(0), Some((at, 7)), "CONTROL: seed {seed}: a new walk");
            SessionDrive::close(&*third);
            SessionDrive::close(&*second);
            SessionDrive::close(&*session);
        });
    }

    /// A token a node says over the group and over a link to it is told alive once and gone once,
    /// whichever of the two takes it back first. The node is two sessions of one zid, one in the
    /// group and one at the end of the link, whose ids begin at the token's. The CONTROLs
    /// are the link up, the one id and the second token of the link's session, which it alone says. Turned
    /// red by a member of a group read as another node than the peer of the link
    /// (`FaceGroups::node_at`, `FaceGroups::tag_at`). Run under each seed of `SEEDS`, the clock
    /// standing still.
    #[cfg(all(feature = "multicast-beside-unicast", feature = "listen"))]
    #[test]
    fn a_token_a_node_says_over_a_group_and_a_link_is_told_alive_once_and_gone_once() {
        use crate::tests::sim::{Sim, SESSION_HOST};
        use crate::tests::world_group::open_member_under;
        use crate::tests::{client_config, config_zid, listened};
        use std::net::{IpAddr, Ipv4Addr};
        use LivelinessSampleKind::{Delete, Put};
        const OF_LINK: &str = "demo/alive/link";
        const NODE: u8 = 0xc5;
        fn say<L: crate::CoopLinks + 'static, C: wz_runtime_coop::ClockSource + Clone + 'static>(
            engine: &crate::Session<L, C>,
            key: &str,
        ) -> EntityRow {
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness")
                .id
        }
        each_seed(|seed| {
            for link_first in [true, false] {
                let sim = Sim::new(seed);
                let session = open_member_under(
                    &sim,
                    SESSION_HOST,
                    0xa1,
                    |config| config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]),
                    |_| {},
                );
                let endpoint = listened(&session).pop().expect("one port is bound");
                let _turned = sim.beside(&session);
                let (_subscriber, heard) = subscribe(&session, "demo/alive/**", false);
                let at = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
                let member = open_member_under(&sim, at(5), NODE, |_| {}, |_| {});
                let _member_turned = sim.beside(&member);
                let link = sim.open_ip_on(
                    at(6),
                    client_config()
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(NODE),
                            ..asks
                        })
                        .dial(vec![endpoint]),
                );
                let _link_turned = sim.beside(&link);
                let has = |key: &str| heard.lock().unwrap().iter().any(|(_, held)| held == key);
                let of_member = say(&member, SHARED);
                sim.turns_until("CONTROL: the member's token", || has(SHARED));
                // The member asked its group as it joined, by an id of its own.
                link.entity_ids_from(member.entity_id_of(of_member));
                let of_link = say(&link, SHARED);
                assert_eq!(
                    link.entity_id_of(of_link),
                    member.entity_id_of(of_member),
                    "CONTROL: one id"
                );
                say(&link, OF_LINK);
                sim.turns_until("CONTROL: the link's own token", || has(OF_LINK));
                sim.turns_to_rest();
                let alive = [(Put, SHARED.to_owned()), (Put, OF_LINK.to_owned())];
                assert_eq!(taken(&heard), alive, "link first: {link_first}");
                let take_back = |by_link: bool| {
                    if by_link {
                        link.undeclare_entity(of_link);
                    } else {
                        member.undeclare_entity(of_member);
                    }
                    sim.turns_to_rest();
                    taken(&heard)
                };
                let gone = [(Delete, SHARED.to_owned())];
                assert_eq!(take_back(link_first), gone, "link first: {link_first}");
                assert_eq!(take_back(!link_first), [], "link first: {link_first}");
                SessionDrive::close(&*link);
                SessionDrive::close(&*member);
                SessionDrive::close(&*session);
            }
        });
    }

    /// A member lost at its lease and heard again while a router at the end of a link says one of
    /// its keys all along: a subscriber of every link hears the member's own key go and come, and
    /// nothing of the one the router says; one limited to the group, which hears no router, hears
    /// both go and both come, each once. The CONTROL is the tokens told alive. Turned red by a
    /// return that asks the group's rows alone, whatever another link says, or every link, whatever
    /// the subscriber hears (`still_said`). Run under each seed of `SEEDS`.
    #[cfg(all(feature = "multicast-beside-unicast", feature = "push"))]
    #[test]
    fn a_member_heard_again_beside_a_link_that_says_its_key_tells_it_by_the_links_each_hears() {
        use crate::tests::sim::{Sim, SESSION_HOST, STAND_IN_AT};
        use crate::tests::world_group::open_member_under;
        use crate::tests::{CatchAll, Command};
        use std::net::{IpAddr, Ipv4Addr};
        use LivelinessSampleKind::{Delete, Put};
        const OF_MEMBER: &str = "demo/alive/member";
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let session = open_member_under(
                &sim,
                SESSION_HOST,
                0xa1,
                |config| config.set_dial([format!("udp/{STAND_IN_AT}")]),
                |policy| {
                    #[cfg(feature = "link-sets")]
                    policy
                        .select_entity_link_restriction(
                            wz_session_core::policy::EntityLinkRestriction::On,
                        )
                        .expect("the test build's domain holds every value");
                    #[cfg(not(feature = "link-sets"))]
                    let _ = policy;
                },
            );
            let _turned = sim.beside(&session);
            let (_subscriber, every) = subscribe(&session, "demo/alive/**", false);
            #[cfg(feature = "link-sets")]
            let of_group = {
                use wz_session_core::link_restriction::{LinkRestriction, LinkSlot};
                let heard: Heard = Arc::default();
                let into = heard.clone();
                let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.kind, sample.keyexpr.to_owned()));
                });
                let group = LinkSlot::group(0).expect("the first group's").get();
                session
                    .declare_entity_on_link_set(
                        "demo/alive/**",
                        WireKey::literal(),
                        LinkRestriction::only([group]).unwrap(),
                        None,
                        wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink),
                    )
                    .expect("the session declares the subscriber on its set");
                heard
            };
            let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
            let brief = |config: &mut crate::tests::Stated| {
                let profile = &mut config.groups[0].profile;
                (profile.lease_ms, profile.join_interval_ms) = (1_500, 400);
            };
            let member = open_member_under(&sim, at, 0xc5, brief, |_| {});
            let member_turned = sim.beside(&member);
            router.send(Command::DeclareToken(4, SHARED));
            for key in [SHARED, OF_MEMBER] {
                member
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
            }
            let own = || {
                every
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(_, key)| key == OF_MEMBER)
            };
            // What the subscriber of the group alone heard since it was read last, in key order.
            let heard_of_group = |kind| {
                #[cfg(feature = "link-sets")]
                {
                    let mut told = taken(&of_group);
                    told.sort_by(|(_, one), (_, other)| other.cmp(one));
                    let both = [SHARED, OF_MEMBER].map(|key| (kind, key.to_owned()));
                    assert_eq!(told, both, "by the group alone");
                }
                #[cfg(not(feature = "link-sets"))]
                let _: LivelinessSampleKind = kind;
            };
            sim.turns_until("CONTROL: the member's tokens", own);
            sim.turns_to_rest();
            assert_eq!(every.lock().unwrap().len(), 3, "CONTROL: each node's");
            taken(&every);
            heard_of_group(Put);
            // The member stands still for longer than its lease, then goes on.
            drop(member_turned);
            sim.turns_with_time(10, "the member to be let go of at its lease", own);
            sim.turns_to_rest();
            assert_eq!(taken(&every), [(Delete, OF_MEMBER.to_owned())]);
            heard_of_group(Delete);
            let _member_turned = sim.beside(&member);
            sim.turns_with_time(10, "the member to be heard again", own);
            sim.turns_to_rest();
            assert_eq!(taken(&every), [(Put, OF_MEMBER.to_owned())]);
            heard_of_group(Put);
            SessionDrive::close(&*member);
            SessionDrive::close(&*session);
        });
    }

    /// A group joined again after its link was lost is asked again for the tokens the session's
    /// liveliness subscriber hears, once and on every key, by the turn of the group's row that steps the
    /// join again, and the subscriber's own key is asked for no second time (`docs/group-token-knowledge.md`,
    /// rules 3 and 4). The CONTROLs are the ask on that key at its declaration, and the join again.
    /// Turned red by a join again that asks the group nothing (`Groups::ask_group` not called by the
    /// look that finds it up), or by one that says the subscriber's ask again.
    #[test]
    fn a_group_joined_again_is_asked_again_for_a_liveliness_subscribers_tokens() {
        const KEY: &str = "demo/alive/again/**";
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.limits = crate::tests::rejoined_after(1);
        let member = open_member(&network, 1, config).expect("the member joins");
        let asked = || {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(from, datagram)| {
                    *from == 1 && datagram.windows(KEY.len()).any(|at| at == KEY.as_bytes())
                })
                .count()
        };
        let (_subscriber, _heard) = subscribe(&member, KEY, true);
        let asks = || token_asks_of(&network, 1).len();
        assert_eq!((asked(), asks()), (1, 1), "CONTROL: at its declaration");
        network.cut(1);
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!(
            network.joins_of(1),
            2,
            "CONTROL: the turn that reads the loss joins again"
        );
        // The ask leaves by the turn that steps the join again, or by a step after it that
        // writes what the turn staged.
        for _ in 0..3 {
            if asks() == 2 {
                break;
            }
            SessionDrive::read(&*member, false).expect("the session reads");
        }
        assert_eq!(asks(), 2, "the join again asks once more");
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!((asked(), asks()), (1, 2), "once only, and not on that key");
        SessionDrive::close(&*member);
    }
}

/// A liveliness get of the group: it asks the members which tokens they hold now, as zenoh-pico
/// asks one over whatever transport it holds, and each member ends its answer with a DeclFinal.
#[cfg(feature = "liveliness-get")]
mod alive_now {
    use std::sync::Arc;

    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, WireKey};

    use super::super::group_stack::WorldMember;
    use super::super::snapshot::{ask, keys};
    use super::{each_seed, member_config, Network, Turns, GROUP};
    use crate::EngineHold;

    /// Hold a token on `key` in `engine`.
    fn hold(engine: &EngineHold<WorldMember>, key: &str) {
        engine
            .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the engine has liveliness");
    }

    /// Turn the world until each of `members` lists every other.
    fn until_each_lists_the_others(turns: &Turns, members: &[EngineHold<WorldMember>]) {
        turns.until("each member to list the others", || {
            members
                .iter()
                .all(|member| member.group_member_zids().len() == members.len() - 1)
        });
    }

    /// A session of a group alone hears the tokens each of its members holds, and its get ends once
    /// every member ended its answer. The CONTROLs are the get asked while the group holds no
    /// member, which asks nobody and is over at once, and the token on a key it does not ask.
    /// Turned red by a get of tokens that asks its links alone (`beside` in
    /// `Session::issue_order`), or one owed fewer Finals than the group has members
    /// (`GroupFace::token_finals`).
    #[test]
    fn a_liveliness_get_is_answered_by_every_member_of_the_group() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let open = |member: u8| {
                turns
                    .open(&network, member, member_config(member, GROUP))
                    .expect("the member joins")
            };
            let asker = open(1);
            let (issued, leg) = ask(&asker, "demo/now/**", 0, None);
            assert_eq!(issued, Ok(0), "a group with no member is asked nothing");
            assert!(leg.lock().ended, "and the get is over");

            let members = [asker, open(2), open(3)];
            hold(&members[1], "demo/now/two");
            hold(&members[1], "demo/else/two");
            hold(&members[2], "demo/now/three");
            until_each_lists_the_others(&turns, &members);

            let (issued, leg) = ask(&members[0], "demo/now/**", 0, None);
            assert_eq!(issued, Ok(1), "one leg: the group's");
            assert!(!leg.lock().ended, "owed the Final of each member");
            turns.until("the get to end", || leg.lock().ended);
            assert_eq!(keys(&leg), ["demo/now/three", "demo/now/two"]);
            for member in &members {
                SessionDrive::close(&**member);
            }
        });
    }

    /// A token a node holds in the group and at the end of a link answers a get once, whether the get
    /// asks the link (a peer) or reads what the session knows of it (a client). The node is two
    /// sessions of one zid, one in the group and one at the end of the link, whose first entity is the
    /// token. The CONTROLs are the one id, the link's own token, and another member's token on the same
    /// key, handed for itself. Turned red by a get that keeps nothing of what it was handed
    /// (`Dispatch::admit_token`). Run under each seed of `SEEDS`, the clock standing still.
    #[cfg(all(feature = "multicast-beside-unicast", feature = "listen"))]
    #[test]
    fn a_token_a_node_holds_in_a_group_and_at_a_link_answers_a_get_once() {
        use crate::tests::sim::{Sim, SESSION_HOST};
        use crate::tests::world_group::open_member_under;
        use crate::tests::{client_config, config_zid, listened};
        use std::net::{IpAddr, Ipv4Addr};
        use wz_session_core::WhatAmI;
        const SHARED: &str = "demo/now/shared";
        const OF_LINK: &str = "demo/now/link";
        const NODE: u8 = 0xc5;
        fn say<L: crate::CoopLinks + 'static, C: wz_runtime_coop::ClockSource + Clone + 'static>(
            engine: &crate::Session<L, C>,
            key: &str,
        ) -> Option<u32> {
            let token = engine
                .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                .expect("the engine has liveliness");
            engine.entity_id_of(token.id)
        }
        super::super::sim::each_seed(|seed| {
            let roles: &[WhatAmI] = &[
                WhatAmI::Client,
                #[cfg(feature = "interest-answer")]
                WhatAmI::Peer,
            ];
            for &whatami in roles {
                let sim = Sim::new(seed);
                let session = open_member_under(
                    &sim,
                    SESSION_HOST,
                    0xa1,
                    |config| config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]),
                    |_| {},
                );
                let endpoint = listened(&session).pop().expect("one port is bound");
                let _turned = sim.beside(&session);
                let at = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
                let member = open_member_under(&sim, at(5), NODE, |_| {}, |_| {});
                let _member_turned = sim.beside(&member);
                let another = open_member_under(&sim, at(7), 0xd7, |_| {}, |_| {});
                let _another_turned = sim.beside(&another);
                let dials = client_config()
                    .with(|config| crate::CoopConfig { whatami, ..config })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(NODE),
                        ..asks
                    })
                    .dial(vec![endpoint]);
                let policy = crate::engine::resolve_policy(&dials);
                // A session answers its link's Interests where its policy says so.
                #[cfg(feature = "interest-answer")]
                let policy = {
                    let mut policy = policy;
                    policy
                        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
                        .expect("a build that carries the answer");
                    policy
                };
                let link = sim
                    .open_ip_keyed(at(6), dials, policy, crate::OpenKeyIds::none())
                    .expect("the link opens");
                let _link_turned = sim.beside(&link);
                let of_member = say(&member, SHARED);
                // The member asked its group as it joined, by an id of its own.
                link.entity_ids_from(of_member);
                assert_eq!(say(&link, SHARED), of_member, "CONTROL: one id");
                say(&link, OF_LINK);
                say(&another, SHARED);
                sim.turns_until("the two members and the link", || {
                    session.group_member_zids().len() == 2 && session.faces_up() == 1
                });
                sim.turns_to_rest();
                let (issued, leg) = ask(&session, "demo/now/**", 0, None);
                assert!(issued.is_ok(), "{whatami:?}: {issued:?}");
                sim.turns_to_rest();
                assert_eq!(keys(&leg), [OF_LINK, SHARED, SHARED], "{whatami:?}");
                assert!(leg.lock().ended, "{whatami:?}: every Final came");
                SessionDrive::close(&*link);
                SessionDrive::close(&*another);
                SessionDrive::close(&*member);
                SessionDrive::close(&*session);
            }
        });
    }

    /// Members that ask at once are each answered by the others alone: every one of them hears the
    /// answers to every Interest, each asked under an id of the asking session's own count. Turned
    /// red by members that count their ids alike
    /// (`wz_session_core::wire_id::RequestNames::entities_from`): a member then hears a token once
    /// for each member that asked, or ends at the Finals of another's.
    #[test]
    fn members_that_ask_for_tokens_at_once_are_each_answered_alone() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = [1, 2, 3].map(|member| {
                turns
                    .open(&network, member, member_config(member, GROUP))
                    .expect("the member joins")
            });
            let held = ["demo/now/one", "demo/now/two", "demo/now/three"];
            for (member, key) in members.iter().zip(held) {
                hold(member, key);
            }
            until_each_lists_the_others(&turns, &members);

            let legs = members.each_ref().map(|member| {
                let (issued, leg) = ask(member, "demo/now/**", 0, None);
                assert_eq!(issued, Ok(1), "one leg: the group's");
                leg
            });
            turns.until("every get to end", || {
                legs.iter().all(|leg| leg.lock().ended)
            });
            for (leg, own) in legs.iter().zip(held) {
                let mut others: Vec<&str> = held.into_iter().filter(|key| *key != own).collect();
                others.sort_unstable();
                assert_eq!(keys(leg), others, "asked by the member that holds {own}");
            }
            for member in &members {
                SessionDrive::close(&**member);
            }
        });
    }

    /// A get of tokens asks the members of a group told the session's entities, by each of
    /// zenoh-pico's two ways, and no member of one joined as zenoh joins a group, whose members
    /// answer no Interest. Turned red by a get that reads no dialect
    /// (`GroupDeclarations::asks_for_liveliness`): it stands until its deadline.
    #[test]
    fn a_liveliness_get_asks_no_group_joined_as_zenoh_joins_one() {
        each_seed(|seed| {
            for (told, asked) in [
                (GroupDeclarations::None, false),
                (GroupDeclarations::Subscribers, false),
                (GroupDeclarations::Entities, true),
                (GroupDeclarations::Mapped, true),
            ] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let mut config = member_config(1, GROUP);
                config.groups[0].declarations = told;
                let members = [
                    turns.open(&network, 1, config).expect("the first joins"),
                    turns
                        .open(&network, 2, member_config(2, GROUP))
                        .expect("the second joins"),
                ];
                hold(&members[1], "demo/now/two");
                until_each_lists_the_others(&turns, &members);
                let (issued, leg) = ask(&members[0], "demo/now/**", 0, None);
                assert_eq!(issued, Ok(usize::from(asked)), "{told:?}");
                if !asked {
                    assert!(leg.lock().ended, "{told:?}: over at once");
                }
                turns.until("the get to end", || leg.lock().ended);
                let expected: &[&str] = if asked { &["demo/now/two"] } else { &[] };
                assert_eq!(keys(&leg), expected, "{told:?}");
                for member in &members {
                    SessionDrive::close(&**member);
                }
            }
        });
    }
}

/// A group told the session's keyexprs and asked by its write filters
/// (`GroupDeclarations::Mapped`, zenoh-pico's multicast declarations).
mod mapped {
    use std::sync::Arc;
    use wz_capi_port::{PeerLists, SessionApi};

    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{FilterPlane, SessionDrive, WireKey};
    use wz_session_core::locality::Locality;

    use super::{
        each_seed, member_config, members_know_each_other, open_member, subscribe, world_put,
        Engine, EngineHold, Network, OpenError, Turns, WorldMember, GROUP, OPENING_JOINS,
        OPENING_MS,
    };

    /// A member of the group, told the session's keyexprs.
    fn open_mapped(network: &Arc<Network>, member: u8) -> Result<EngineHold<Engine>, OpenError> {
        open_member(network, member, mapped_config(member))
    }

    /// [`open_mapped`], the member stepped by `turns`.
    fn open_mapped_in(
        turns: &Turns,
        network: &Arc<Network>,
        member: u8,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        turns.open(network, member, mapped_config(member))
    }

    /// The config of a member told the session's keyexprs.
    fn mapped_config(member: u8) -> crate::tests::Stated {
        let mut config: crate::tests::Stated = member_config(member, GROUP);
        config.groups[0].declarations = GroupDeclarations::Mapped;
        config
    }

    /// A key expression held on a group told the session's keyexprs is declared on the group by
    /// the walk that declares it to the faces, from its row, and retracted from it by the walk
    /// that retracts it from the faces once its last hold goes: each leaves one datagram of the
    /// member's at once, the declaration naming the key. CONTROL: the declaration's datagram.
    /// Turned red by a fan-out that tells the faces alone: the group arm of `Replays::announce`
    /// (no datagram at the hold) or of `Replays::retract` (none at the let go) left out.
    #[test]
    fn a_key_held_and_let_go_is_declared_and_retracted_on_the_group_by_the_faces_walks() {
        let network = Arc::new(Network::default());
        let member = open_mapped(&network, 1).expect("the member joins");
        let sent = || -> Vec<Vec<u8>> {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(from, _)| *from == 1)
                .map(|(_, datagram)| datagram.clone())
                .collect()
        };
        let before = sent().len();
        let held = member
            .acquire_keyexpr("demo/mapped/held")
            .expect("a row is free");
        let declared = sent();
        assert_eq!(
            declared.len() - before,
            1,
            "CONTROL: the declaration left at once"
        );
        assert!(
            declared.last().is_some_and(|datagram| datagram
                .windows(b"demo/mapped/held".len())
                .any(|at| at == b"demo/mapped/held")),
            "the declaration names the key"
        );
        held.release(&*member);
        assert_eq!(
            sent().len() - before,
            2,
            "and the retraction left once the last hold went"
        );
        SessionDrive::close(&*member);
    }

    /// An entity named on the wire by a declaration and retracted by its id alone is retracted
    /// from the group by that declaration and the rest of its key, though the program let go of
    /// the declaration first and it goes with the entity's row: the form the key was named by is
    /// read off the facts the row handed as it went. No read task runs, so each datagram is
    /// written on this thread before the call returns. CONTROL: the announcement names the key by
    /// the declaration too. Turned red by a retraction that reads the key's form off the tables
    /// once the row and the declaration went (the whole key twice), or by `Retracting::wire_form`
    /// dropping the rest's length.
    #[test]
    fn an_entity_named_by_a_declaration_is_retracted_by_it_after_the_declaration_went() {
        use wz_capi_port::SubscriberSink;
        use wz_session_core::sink::SampleRef;

        let network = Arc::new(Network::default());
        let member = open_mapped(&network, 1).expect("the member joins");
        let sent = || -> Vec<Vec<u8>> {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(from, _)| *from == 1)
                .map(|(_, datagram)| datagram.clone())
                .collect()
        };
        let carries =
            |datagram: &Vec<u8>, bytes: &[u8]| datagram.windows(bytes.len()).any(|at| at == bytes);
        let held = member
            .acquire_keyexpr("demo/mapped/k")
            .expect("a row is free");
        let before = sent().len();
        let subscriber = member
            .declare_entity_on_wire(
                "demo/mapped/k/tail",
                WireKey::aliased_tail(crate::tests::held_mapping(&held), "/tail".len()),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares")
            .id;
        let announced = sent();
        assert_eq!(
            announced.len() - before,
            1,
            "CONTROL: the announcement left"
        );
        assert!(
            announced[before..]
                .iter()
                .all(|datagram| !carries(datagram, b"mapped/k/tail")),
            "CONTROL: the announcement names the key by the declaration"
        );
        held.release(&*member);
        assert_eq!(
            sent().len(),
            announced.len(),
            "the subscriber still holds the declaration"
        );
        member.undeclare_entity(subscriber);
        let retracted = sent();
        let told = &retracted[announced.len()..];
        assert!(
            told.iter().any(|datagram| carries(datagram, b"/tail")),
            "the retraction names the rest of the key"
        );
        let whole = told.iter().map(|datagram| {
            let at = datagram.windows(b"mapped/k/tail".len());
            at.filter(|bytes| *bytes == b"mapped/k/tail").count()
        });
        assert_eq!(
            whole.sum::<usize>(),
            1,
            "and the key by the declaration, whole in the entity's declaration ahead of it alone"
        );
        SessionDrive::close(&*member);
    }

    /// A retraction reaches the group under the key a link's retraction names, the one the
    /// declaring ABI retracts by, made literal as the group names it: a subscriber announced by the
    /// session's declaration of its prefix and retracted by its whole key leaves one datagram at
    /// its undeclaration, naming the whole key. CONTROL: the announcement names the key by the
    /// declaration, so the whole key is not in it. Turned red by a group that keeps a key of its
    /// own for a retraction (the key it was announced on).
    #[test]
    fn a_retraction_reaches_the_group_under_the_key_a_links_retraction_names() {
        use wz_session_core::declare_form::RetractionKey;
        use wz_session_core::sink::SampleRef;

        let network = Arc::new(Network::default());
        let member = open_mapped(&network, 1).expect("the member joins");
        let sent = || -> Vec<Vec<u8>> {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(from, _)| *from == 1)
                .map(|(_, datagram)| datagram.clone())
                .collect()
        };
        let whole = |datagram: &Vec<u8>| {
            datagram
                .windows(b"demo/mapped/told".len())
                .any(|at| at == b"demo/mapped/told")
        };
        let prefix = member
            .acquire_keyexpr("demo/mapped")
            .expect("a row is free");
        let before = sent().len();
        let subscriber = member
            .declare_entity_on_wire(
                "demo/mapped/told",
                WireKey::aliased_tail(crate::tests::held_mapping(&prefix), "/told".len()),
                Some(RetractionKey::literal()),
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    wz_capi_port::SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares")
            .id;
        let announced = sent();
        assert_eq!(
            announced.len() - before,
            1,
            "CONTROL: the announcement left"
        );
        assert!(
            announced.last().is_some_and(|datagram| !whole(datagram)),
            "CONTROL: the announcement names the key by its prefix's declaration"
        );
        member.undeclare_entity(subscriber);
        let retracted = sent();
        assert_eq!(
            retracted.len() - before,
            2,
            "the retraction left at the undeclaration"
        );
        assert!(
            retracted.last().is_some_and(whole),
            "the retraction names the whole key, as a link's does"
        );
        prefix.release(&*member);
        SessionDrive::close(&*member);
    }

    /// Whether a datagram `member` sent carries `bytes`.
    #[cfg(feature = "query")]
    fn carried(network: &Network, member: u8, bytes: &[u8]) -> bool {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .any(|(from, datagram)| {
                *from == member && datagram.windows(bytes.len()).any(|at| at == bytes)
            })
    }

    /// A get on a group told the session's keyexprs names its key by the declaration the group was
    /// told, as a put does: once the declaration has left, nothing the member sends carries the
    /// key's text again, the query included. A member that comes up asks for the keyexprs held and
    /// is answered from the table with each key's text, as zenoh-pico answers it
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `ret = _z_interest_send_decl_resource(zn, id, NULL, restr_key_opt);`), so the key is
    /// declared before the second comes up and the get waits for that answer, read off the
    /// datagrams: the members knowing each other says nothing of the ask that follows a JOIN. Run
    /// under each seed of `SEEDS`, every member stepped by the test's turns.
    #[cfg(feature = "query")]
    #[test]
    fn a_get_by_a_declared_keyexpr_names_its_key_by_the_declaration() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use wz_capi_port::ReplyCallback;
            use wz_session_core::join_decode::read_join;
            use wz_session_core::query_options::QueryOptions;
            use wz_session_core::reply_sink::ReplyRef;

            let network = Arc::new(Network::default());
            let first = open_mapped_in(&turns, &network, 1).expect("the first joins");
            let id = crate::tests::held_mapping(
                &first
                    .acquire_keyexpr("demo/mapped/q")
                    .expect("a session with ids left declares a keyexpr"),
            );
            // The first told the group the key while it was alone: what carries the key from the
            // first after this is its answer to the second's ask.
            network.datagrams.lock().unwrap().clear();
            let second = open_mapped_in(&turns, &network, 2).expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            turns.until("the first to answer the second's ask", || {
                carried(&network, 1, b"mapped/q")
            });
            network.datagrams.lock().unwrap().clear();

            let mut opts = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            opts.timeout_ms = 500;
            let issued = first.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/mapped/q",
                    &WireKey::aliased(id, None),
                    wz_capi_port::GetOf::Query(opts.ask()),
                ),
                None,
                ReplyCallback::shared(|_view: &ReplyRef<'_>| {}),
            );
            assert!(issued.is_ok(), "the get was asked");
            // The query is the first datagram after the clear that is more than a JOIN.
            turns.until("the query to leave", || {
                let sent = network.datagrams.lock().unwrap();
                let joins = |datagram: &[u8]| read_join(datagram).map_or(0, |(_, len)| len);
                (sent.iter()).any(|(from, datagram)| *from == 1 && joins(datagram) < datagram.len())
            });
            assert!(
                !carried(&network, 1, b"mapped/q"),
                "the query named its key by the declaration"
            );
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A member that joins late and asks for no key expression is told those that stand, and until it is
    /// a put names its key whole, as the member knows no id of it. The CONTROL is one that asks, whose
    /// answer tells it the key: a put behind it names the key by its id. Turned red by an id said to a
    /// member not told it (`GroupTx::owes_telling`), or by an ask that leaves the group taken as owed
    /// the keys (`GroupNotes::note_asked`). Run under each seed of `SEEDS`.
    #[cfg(all(feature = "push", feature = "interest-answer"))]
    #[test]
    fn a_put_names_its_key_whole_until_a_late_member_was_told_it() {
        use crate::tests::group_wire::{beacon, hand_in};
        use wz_session_core::frame_encode::encode_frame_with_interest;
        use wz_session_core::interest_build::{build_interest_propagated_as, InterestKinds};
        use wz_session_core::publish_options::PublishOptions;
        const KEY: &str = "demo/mapped/late";
        const LATE: u8 = 9;
        each_seed(|seed| {
            for asks in [false, true] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let member = open_mapped_in(&turns, &network, 1).expect("the member joins");
                let held = member
                    .acquire_keyexpr(KEY)
                    .expect("a session with ids left declares a keyexpr");
                let wire = WireKey::aliased(crate::tests::held_mapping(&held), None);
                turns.for_ms(300);
                // Whether the put's datagrams carry the key's text, those of the keys told left out.
                let put_whole = || {
                    network.datagrams.lock().unwrap().clear();
                    let opts = PublishOptions::put().with_locality(Locality::Remote);
                    member
                        .publish_on_wire_all(KEY, &wire, b"value", &opts)
                        .expect("a put the group carries");
                    let sent = network.datagrams.lock().unwrap();
                    let puts = sent
                        .iter()
                        .filter(|(_, sent)| sent.windows(5).any(|at| at == b"value"));
                    puts.map(|(_, sent)| sent.windows(KEY.len()).any(|at| at == KEY.as_bytes()))
                        .collect::<Vec<_>>()
                };
                assert_eq!(put_whole(), [false], "CONTROL: nobody is met");
                hand_in(&network, 1, LATE, &beacon(LATE));
                if asks {
                    let kinds = InterestKinds::KEYEXPRS;
                    let ask = build_interest_propagated_as(1, kinds, false, true, false, None)
                        .expect("an Interest the codec holds");
                    let ask = encode_frame_with_interest(0, ask, true);
                    hand_in(&network, 1, LATE, &ask);
                }
                network.datagrams.lock().unwrap().clear();
                turns.until("the member's JOIN to be answered", || {
                    !network.datagrams.lock().unwrap().is_empty()
                });
                assert_eq!(put_whole(), [!asks], "seed {seed:#x}, it asks: {asks}");
                turns.for_ms(300);
                assert_eq!(put_whole(), [false], "it was told, it asks: {asks}");
                held.release(&*member);
                SessionDrive::close(&*member);
            }
        });
    }

    /// A write filter's Interest ends on the group from the filter's row as it goes: one datagram
    /// leaves at the filter's declaration, its Interest, and one at its undeclaration, the Interest's
    /// Final by the id the row held, with no list of what asked the group kept beside the session's
    /// tables. No read task runs, so each datagram is written on this thread before the call
    /// returns. The CONTROL is the Interest's datagram. Turned red by an undeclaration that ends
    /// nothing on the groups (the filter's spent id left out of `Declarations::undo`'s change, or
    /// the `InterestEnds` arm of `GroupFace::tell`).
    #[test]
    fn a_filters_interest_ends_on_the_group_from_its_row_as_it_goes() {
        let network = Arc::new(Network::default());
        let member = open_mapped(&network, 1).expect("the member joins");
        let sent = || {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(from, _)| *from == 1)
                .count()
        };
        let before = sent();
        let filter = member
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/mapped/f",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares a filter")
            .id;
        assert_eq!(sent() - before, 1, "CONTROL: the filter's Interest left");
        member.undeclare_write_filter(filter);
        assert_eq!(sent() - before, 2, "and its Final at the undeclaration");
        SessionDrive::close(&*member);
    }

    /// A write filter asks the group for its members' subscribers, and the answer of a member
    /// whose subscriber was declared before this session joined, which it never heard announced,
    /// opens the filter: its matching status counts none until then. Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_write_filter_asks_the_group_and_a_members_answer_opens_it() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let second = open_mapped_in(&turns, &network, 2).expect("the second joins");
            let _heard = subscribe(&second, "demo/mapped/**");
            let first = open_mapped_in(&turns, &network, 1).expect("the first joins");
            members_know_each_other(&turns, &first, &second);

            let filter = first
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/mapped/a",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares a filter")
                .id;
            turns.until("the member's answer to open the filter", || {
                !first.write_filter_active(filter)
            });
            first.undeclare_write_filter(filter);
            SessionDrive::close(&*first);
            SessionDrive::close(&*second);
        });
    }

    /// What a member answered a filter's Interest with stands past that Interest and goes with the
    /// member's own retraction, as a member answers under the id it retracts by
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `_z_n_msg_make_declare(&n_msg, declaration, _z_optional_id_make_some(interest_id));`): the filter
    /// declared once the first went matches, and matches no more once the subscriber is taken back.
    /// Turned red by a member's answer let go of with its Interest, or by one its retraction leaves.
    #[test]
    fn what_a_member_answered_goes_with_the_members_own_retraction() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let second = open_mapped_in(&turns, &network, 2).expect("the second joins");
            let row = second
                .declare_entity_on_wire(
                    "demo/mapped/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        wz_capi_port::SubscriberSink::shared(
                            |_: &wz_session_core::sink::SampleRef<'_>| {},
                        ),
                    ),
                )
                .expect("the second declares its subscriber")
                .id;
            let first = open_mapped_in(&turns, &network, 1).expect("the first joins");
            members_know_each_other(&turns, &first, &second);
            let filter = || {
                let (plane, wire) = (FilterPlane::Subscribers, WireKey::literal());
                first
                    .declare_write_filter(
                        plane,
                        "demo/mapped/a",
                        &wire,
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares a filter")
                    .id
            };
            let ended = filter();
            turns.until("CONTROL: the member's answer to open the filter", || {
                !first.write_filter_active(ended)
            });
            first.undeclare_write_filter(ended);
            let after = filter();
            assert!(
                !first.write_filter_active(after),
                "the answer stands past its Interest, seed {seed:#x}"
            );
            second.undeclare_entity(row);
            turns.until("the member's retraction to shut the filter", || {
                first.write_filter_active(after)
            });
            SessionDrive::close(&*first);
            SessionDrive::close(&*second);
        });
    }

    /// Members that open together are heard by each other before any of their beacons is due: a
    /// member answers the JOIN of one it meets with its own, ahead of all it sends from there on,
    /// so the values the first puts as it meets the second come whole, though the second joined
    /// after the first's only beacon, and the first's filter opens by the second's subscriber. So do
    /// those it puts as it meets a third right behind its answer to the second. The
    /// CONTROL is the first's one JOIN before it meets the second. Turned red by an arrival answered
    /// with nothing, or by a JOIN left to the next step, which the puts go ahead of
    /// (`DirectSink::answer_arrival`), or by one a put does not take ahead for a member never met
    /// before (`GroupTx::join_met`). Run under each seed of `SEEDS`.
    #[test]
    fn what_a_member_sends_as_it_meets_one_that_joined_after_it_comes_whole() {
        const VALUES: u8 = 5;
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let open = |member| {
                turns
                    .open(&network, member, slow_config(member))
                    .expect("the member joins")
            };
            let (first, second) = (open(1), open(2));
            let heard = subscribe(&second, "demo/mapped/**");
            assert_eq!(network.beacons_of(1), 1, "CONTROL: the open's JOIN");
            turns.until("the first to meet the second", || {
                first.group_member_zids().len() == 1
            });
            let filter = first
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/mapped/a",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares a filter")
                .id;
            for value in 0..VALUES {
                world_put(&first, "demo/mapped/a", &[value]);
            }
            turns.until("the filter to open", || !first.write_filter_active(filter));
            turns.until("each value to come", || {
                heard.lock().unwrap().len() == usize::from(VALUES)
            });
            let values: Vec<Vec<u8>> = (0..VALUES).map(|value| vec![value]).collect();
            assert_eq!(*heard.lock().unwrap(), values);

            let third = open(3);
            let heard = subscribe(&third, "demo/mapped/**");
            turns.until("the first to meet the third", || {
                first.group_member_zids().len() == 2
            });
            for value in 0..VALUES {
                world_put(&first, "demo/mapped/a", &[value]);
            }
            turns.until("each value to come to the third", || {
                heard.lock().unwrap().len() == usize::from(VALUES)
            });
            assert_eq!(*heard.lock().unwrap(), values);
            first.undeclare_write_filter(filter);
            SessionDrive::close(&*first);
            SessionDrive::close(&*second);
            SessionDrive::close(&*third);
        });
    }

    /// The JOIN a member met is answered with stays owed while the group's socket has no room for
    /// it, and leaves once it has, not at the beacon a minute away. The CONTROL is the first, which
    /// met the second and could tell it nothing. Turned red by a refused JOIN taken for a sent one
    /// (`MulticastDispatcher::owe_join`, `GroupTx::own_sends`). Run under each seed of `SEEDS`.
    #[test]
    fn a_member_met_while_the_socket_is_full_is_answered_once_it_has_room() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let [first, second] = [1, 2].map(|member| {
                turns
                    .open(&network, member, slow_config(member))
                    .expect("the member joins")
            });
            // The answer as the second is met, then the one a step sends in its place.
            for refused in ["as it is met", "by a step"] {
                network.no_room.lock().unwrap().push(1);
                network.writable(1);
                turns.until("CONTROL: the first's JOIN to find no room", || {
                    network.no_room.lock().unwrap().is_empty()
                });
                assert_eq!(first.group_member_zids().len(), 1, "CONTROL: {refused}");
                assert_eq!(network.beacons_of(1), 1, "CONTROL: {refused}");
                assert!(second.group_member_zids().is_empty(), "{refused}");
            }
            network.writable(1);
            turns.until("the second to meet the first", || {
                second.group_member_zids().len() == 1
            });
            SessionDrive::close(&*first);
            SessionDrive::close(&*second);
        });
    }

    /// A member sends a JOIN for each member it meets and one ahead of its answer to the ask of each
    /// that joins behind it, at the most, and none for one it knows, so the answers of members that
    /// open together end. The CONTROL is each member's list of the others. Turned red by a JOIN of
    /// a known member answered (`MulticastDispatcher::take_owed_join`), or by one that calls for
    /// the next ask (`MulticastDispatcher::ask_due`). Run under each seed of `SEEDS`.
    #[test]
    fn the_joins_of_members_that_open_together_end() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = [1, 2, 3, 4].map(|member| {
                let mut config = slow_config(member);
                config.groups[0].declarations = GroupDeclarations::Entities;
                turns
                    .open(&network, member, config)
                    .expect("the member joins")
            });
            turns.until("CONTROL: each member to list the others", || {
                members
                    .iter()
                    .all(|member| member.group_member_zids().len() == 3)
            });
            turns.for_ms(OPENING_MS);
            let sent = || [1, 2, 3, 4].map(|member| network.beacons_of(member));
            let at_rest = sent();
            // Those of its opening, one for each of the three it meets, and one for each that joins
            // behind it.
            let most = [6, 5, 4, 3].map(|met| OPENING_JOINS + met);
            assert!(
                at_rest.iter().zip(most).all(|(sent, most)| *sent <= most),
                "{at_rest:?}"
            );
            turns.for_ms(2_000);
            assert_eq!(sent(), at_rest, "none is due within a minute");
            for member in &members {
                SessionDrive::close(&**member);
            }
        });
    }

    /// The config of a member told the session's keyexprs whose beacon is due once a minute.
    fn slow_config(member: u8) -> crate::tests::Stated {
        let mut config = mapped_config(member);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
        config
    }

    /// What a member's loss took back of its subscribers and its queryables is asked for with its
    /// tokens as it is heard again: a write filter of either plane, closed by the loss, opens
    /// again. The CONTROLs are each filter open before the loss and closed by it. Turned red by a
    /// return that asks for the tokens alone (`GroupFace::ask_returned`). Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_member_heard_again_opens_the_write_filters_its_loss_closed() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = open_mapped_in(&turns, &network, 1).expect("the first joins");
            let second = open_mapped_in(&turns, &network, 2).expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            let _heard = subscribe(&second, "demo/mapped/**");
            second
                .declare_entity_on_wire(
                    "demo/mapped/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&second, |_query, _out| {}),
                    ),
                )
                .expect("the engine has queryables in this build");
            let complete_required = false;
            let filters = [
                FilterPlane::Subscribers,
                FilterPlane::Queryables { complete_required },
            ]
            .map(|plane| {
                first
                    .declare_write_filter(
                        plane,
                        "demo/mapped/a",
                        &WireKey::literal(),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares a filter")
                    .id
            });
            let unmatched = || filters.map(|filter| first.write_filter_active(filter));
            turns.until("CONTROL: the filters to open", || {
                unmatched() == [false, false]
            });
            network.unheard.lock().unwrap().push((2, 1));
            turns.until("CONTROL: the loss to close them", || {
                unmatched() == [true, true]
            });
            network.unheard.lock().unwrap().clear();
            turns.until("the return to open them again", || {
                unmatched() == [false, false]
            });
            for filter in filters {
                first.undeclare_write_filter(filter);
            }
            SessionDrive::close(&*first);
            SessionDrive::close(&*second);
        });
    }

    /// A put names its key by the keyexpr the session declared, which a member that joined after
    /// the declaration learns by asking the group for its members' keyexprs as it comes up: the
    /// put reaches its subscriber. Run under each seed of `SEEDS`, every member stepped by the
    /// test's turns.
    #[test]
    fn a_put_by_a_declared_keyexpr_reaches_a_member_that_asked_for_it() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = open_mapped_in(&turns, &network, 1).expect("the first joins");
            let held = first
                .acquire_keyexpr("demo/mapped/b")
                .expect("a session with ids left declares a keyexpr");
            let id = crate::tests::held_mapping(&held);
            let second = open_mapped_in(&turns, &network, 2).expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            let heard = subscribe(&second, "demo/mapped/**");

            turns.until("a put by the declaration to reach the second", || {
                first
                    .publish_on_wire_all(
                        "demo/mapped/b",
                        &WireKey::aliased(id, None),
                        b"by-its-declaration",
                        &wz_session_core::publish_options::PublishOptions::put()
                            .with_locality(wz_session_core::locality::Locality::Remote),
                    )
                    .expect("a put the group carries");
                heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|payload| payload == b"by-its-declaration")
            });
            // A literal put still reaches it, by the same group.
            world_put(&first, "demo/mapped/c", b"by-its-literal");
            turns.until("a literal put to reach the second", || {
                heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|payload| payload == b"by-its-literal")
            });
            held.release(&*first);
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A member whose stack drops what it has no room for comes to hear what is put by the number of
    /// every key, though those declared take more datagrams than its stack holds: the keys it did not
    /// hear of are told it a datagram a step. Turned red by an answer written at once
    /// (`GroupTx::in_turn`), of which such a stack drops the same keys each time it is asked for.
    #[test]
    fn a_member_whose_stack_drops_hears_what_is_put_by_every_number() {
        use wz_session_core::publish_options::PublishOptions;
        const KEYS: usize = 100;
        const LAPS: u8 = 6;
        each_seed(|seed| {
            for batch in [1_040, 1_056] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let open = |member| {
                    let mut config = mapped_config(member);
                    config.groups[0].profile.batch_size = batch;
                    turns
                        .open(&network, member, config)
                        .expect("the member joins")
                };
                let (first, second) = (open(1), open(2));
                members_know_each_other(&turns, &first, &second);
                let heard = subscribe(&second, "demo/mapped/**");
                turns.for_ms(6_000);
                let key = |nth: usize| format!("demo/mapped/k{nth:03}");
                let held: Vec<_> = (0..KEYS)
                    .map(|nth| first.acquire_keyexpr(&key(nth)).expect("a row is free"))
                    .collect();
                let laps: Vec<usize> = (0..LAPS)
                    .map(|lap| {
                        for (nth, held) in held.iter().enumerate() {
                            let wire = WireKey::aliased(crate::tests::held_mapping(held), None);
                            first
                                .publish_on_wire_all(
                                    &key(nth),
                                    &wire,
                                    &[lap],
                                    &PublishOptions::put().with_locality(Locality::Remote),
                                )
                                .expect("a put the group carries");
                            turns.for_ms(1);
                        }
                        turns.for_ms(2_000);
                        let heard = heard.lock().unwrap();
                        heard.iter().filter(|of| ***of == [lap]).count()
                    })
                    .collect();
                assert_eq!(
                    laps[usize::from(LAPS / 2)..],
                    [KEYS; (LAPS - LAPS / 2) as usize],
                    "batches of {batch}, seed {seed:#x}: {laps:?}"
                );
                for held in held {
                    held.release(&*first);
                }
                SessionDrive::close(&*second);
                SessionDrive::close(&*first);
            }
        });
    }

    /// A member that asks the group for its keyexprs as it comes up has not admitted the member it
    /// asks yet, and drops a frame of a member it has not admitted: the answer reaches it because
    /// a JOIN of the member asked leaves between the ask and the answer. Read off the order the
    /// group's datagrams were sent in once the answer has left, not off how long it took. Turned
    /// red by an answer sent at once while the JOIN the ask asked for is left to the next step
    /// (`GroupTx::join_ahead` where the group's read answers a member). Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_members_ask_for_keyexprs_is_answered_behind_a_join_of_the_member_asked() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use wz_session_core::wire_const::T_MID_JOIN;

            let is_join =
                |datagram: &[u8]| datagram.first().is_some_and(|h| h & 0x1f == T_MID_JOIN);
            let carries = |datagram: &[u8]| datagram.windows(8).any(|at| at == b"mapped/e");
            let network = Arc::new(Network::default());
            let first = open_mapped_in(&turns, &network, 1).expect("the first joins");
            let held = first
                .acquire_keyexpr("demo/mapped/e")
                .expect("a session with ids left declares a keyexpr");
            // The first told the group the key while it was alone: no answer to an ask.
            network.datagrams.lock().unwrap().clear();
            let second = open_mapped_in(&turns, &network, 2).expect("the second joins");
            turns.until("the first to answer the second's ask", || {
                network
                    .datagrams
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(from, datagram)| *from == 1 && carries(datagram.as_slice()))
            });
            let sent = network.datagrams.lock().unwrap().clone();
            // The second's first datagram that is no beacon is the ask it sends as it comes up.
            let ask = sent
                .iter()
                .position(|(from, datagram)| *from == 2 && !crate::tests::is_beacon(datagram))
                .expect("the second asked");
            let answer = sent
                .iter()
                .position(|(from, datagram)| *from == 1 && carries(datagram.as_slice()))
                .expect("the first answered");
            assert!(ask < answer, "CONTROL: the answer follows the ask");
            assert!(
                sent.get(ask..answer).is_some_and(|between| between
                    .iter()
                    .any(|(from, datagram)| *from == 1 && is_join(datagram.as_slice()))),
                "a JOIN of the first lies between the second's ask and the first's answer"
            );
            held.release(&*first);
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A member whose group link was lost joins the group again with a join of its own, which asks
    /// the group for its members' keyexprs once more, behind that join's first JOIN: a member that
    /// still holds the old join's numbers takes nothing of the new one before its JOIN. Read off
    /// the order the datagrams were sent in once the ask was answered, not off how long it took.
    /// Turned red by an ask made before the join's link is up, spent there and reaching no one
    /// (`Groups::ask_group` called before the join is up), or one that leaves ahead of the join's
    /// first JOIN (`GroupTx::join_at_once` establishing the link before it). Run under each seed
    /// of `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_member_joined_again_asks_for_keyexprs_behind_its_first_join() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use wz_session_core::wire_const::T_MID_JOIN;

            let is_join =
                |datagram: &[u8]| datagram.first().is_some_and(|h| h & 0x1f == T_MID_JOIN);
            let carries = |datagram: &[u8]| datagram.windows(8).any(|at| at == b"mapped/r");
            let redialling = |member: u8| {
                let mut config: crate::tests::Stated = member_config(member, GROUP);
                config.groups[0].declarations = GroupDeclarations::Mapped;
                config.limits = crate::tests::rejoined_after(100);
                config
            };
            let network = Arc::new(Network::default());
            let first = turns
                .open(&network, 1, redialling(1))
                .expect("the first joins");
            let held = first
                .acquire_keyexpr("demo/mapped/r")
                .expect("a session with ids left declares a keyexpr");
            // The first told the group the key while it was alone: what carries the key from the
            // first after this is an answer to an ask.
            network.datagrams.lock().unwrap().clear();
            let second = turns
                .open(&network, 2, redialling(2))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            // The first join's ask is answered before the cut, so an answer read after it is the new
            // join's: knowing each other's JOIN says nothing of the ask that follows it.
            turns.until(
                "the first to answer the ask of the second's first join",
                || {
                    network
                        .datagrams
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|(member, datagram)| *member == 1 && carries(datagram.as_slice()))
                },
            );

            network.cut(2);
            // What the second sends from here on is its new join's: the old one's link is closed.
            let from = network.datagrams.lock().unwrap().len();
            // The first answers the first join's ask behind a JOIN of its own, which may leave after
            // the cut: only a datagram carrying the key after the new join's first one answers it.
            let new_join_and_answer = |sent: &[(u8, Vec<u8>)]| {
                let opened = sent.iter().position(|(member, _)| *member == 2)?;
                let answer = sent[opened..]
                    .iter()
                    .position(|(member, datagram)| *member == 1 && carries(datagram.as_slice()))?;
                Some((opened, opened + answer))
            };
            turns.until(
                "the first to answer the ask of the second's new join",
                || new_join_and_answer(&network.datagrams.lock().unwrap()[from..]).is_some(),
            );
            assert_eq!(network.joins_of(2), 2, "CONTROL: joined again");
            let sent = network.datagrams.lock().unwrap()[from..].to_vec();
            let (opened, answer) =
                new_join_and_answer(sent.as_slice()).expect("the first answered the new join");
            assert!(
                is_join(sent[opened].1.as_slice()),
                "the new join's first datagram is its JOIN"
            );
            assert!(opened < answer, "CONTROL: the answer follows the new join");
            held.release(&*first);
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// What the first member, joined again, answers a member that comes up: before its join ends
    /// it holds `demo/mapped/kept` and `demo/mapped/gone`; while the join has ended it lets
    /// `gone` go and declares `demo/mapped/new`, which no join tells the group then. The
    /// datagrams the first sent once the newcomer opened, up to the first JOIN behind the answer
    /// that carries `kept`: the answer is queued whole at the ask and drained in one go, so it has
    /// left by then.
    fn answer_after_a_join_again_with_keys_changed_while_ended(turns: &Turns) -> Vec<Vec<u8>> {
        use wz_capi_port::PeerLists;
        use wz_session_core::wire_const::T_MID_JOIN;

        let is_join = |datagram: &[u8]| datagram.first().is_some_and(|h| h & 0x1f == T_MID_JOIN);
        let carries_kept = |datagram: &[u8]| datagram.windows(11).any(|at| at == b"mapped/kept");
        let redialling = |member: u8| {
            let mut config: crate::tests::Stated = member_config(member, GROUP);
            config.groups[0].declarations = GroupDeclarations::Mapped;
            config.limits = crate::tests::rejoined_after(100);
            config
        };
        let network = Arc::new(Network::default());
        let first = turns
            .open(&network, 1, redialling(1))
            .expect("the first joins");
        let second = open_mapped_in(turns, &network, 2).expect("the second joins");
        members_know_each_other(turns, &first, &second);
        let kept = first
            .acquire_keyexpr("demo/mapped/kept")
            .expect("a session with ids left declares a keyexpr");
        let gone = first
            .acquire_keyexpr("demo/mapped/gone")
            .expect("a session with ids left declares a keyexpr");

        // The stack joins no group until the keys changed.
        network.cut_off(1);
        turns.until("the first's ended join to be read", || {
            first.group_member_zids().is_empty()
        });
        assert_eq!(network.joins_of(1), 1, "CONTROL: not joined again yet");
        gone.release(&*first);
        let new = first
            .acquire_keyexpr("demo/mapped/new")
            .expect("a session with ids left declares a keyexpr");
        network.cut_off.lock().unwrap().clear();
        turns.until("the first to join the group again", || {
            network.joins_of(1) == 2
        });

        let from = network.datagrams.lock().unwrap().len();
        let third = open_mapped_in(turns, &network, 3).expect("a newcomer joins");
        let answered = |sent: &[(u8, Vec<u8>)]| -> Option<Vec<Vec<u8>>> {
            let firsts: Vec<&Vec<u8>> = sent
                .iter()
                .filter(|(member, _)| *member == 1)
                .map(|(_, datagram)| datagram)
                .collect();
            let answer = firsts.iter().position(|d| carries_kept(d.as_slice()))?;
            let behind = firsts[answer..]
                .iter()
                .position(|d| is_join(d.as_slice()))?;
            Some(
                firsts[..=answer + behind]
                    .iter()
                    .map(|datagram| datagram.to_vec())
                    .collect(),
            )
        };
        turns.until("the first to answer the newcomer's ask", || {
            answered(&network.datagrams.lock().unwrap()[from..]).is_some()
        });
        let sent = answered(&network.datagrams.lock().unwrap()[from..])
            .expect("CONTROL: the first answered with the key it kept");
        kept.release(&*first);
        new.release(&*first);
        SessionDrive::close(&*third);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
        sent
    }

    /// A keyexpr a member declares while its join of the group has ended is in the answer it gives
    /// a member that asks once it is joined again: the answer is read from the session's keyexpr
    /// table at the ask. Turned red by an answer read from what the joins told the group, which a
    /// join that has ended skips (`GroupFace::tell` returning early). Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_key_declared_while_the_join_has_ended_is_answered_once_joined_again() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let sent = answer_after_a_join_again_with_keys_changed_while_ended(&turns);
            assert!(
                sent.iter()
                    .any(|datagram| datagram.windows(10).any(|at| at == b"mapped/new")),
                "the key declared while the join had ended is answered"
            );
        });
    }

    /// A keyexpr a member lets go while its join of the group has ended is not in the answer it
    /// gives a member that asks once it is joined again. Turned red by an answer read from what
    /// the joins told the group, which a join that has ended does not retract (`GroupFace::tell`
    /// returning early). Run under each seed of `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_key_let_go_while_the_join_has_ended_is_not_answered_once_joined_again() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let sent = answer_after_a_join_again_with_keys_changed_while_ended(&turns);
            assert!(
                !sent
                    .iter()
                    .any(|datagram| datagram.windows(11).any(|at| at == b"mapped/gone")),
                "the key let go while the join had ended is not answered"
            );
        });
    }
}

/// A put whose fragment chain finds its lane full part of the way: the session pushes a chain onto
/// the group's stage fragment by fragment, as the tokio engine's group producer pushes it, so a
/// chain whose lane stays full between two fragments is stopped by the drop marker, and the other
/// member drops what it had of it; and each JOIN the member sends advertises the sequence number
/// its socket takes next, not one numbered ahead of it.
///
/// Both behaviours it reads are the build's: the socket is held full while the put is made, which
/// returns only where the group's driver holds a frame the socket refused (`multicast-send-hold`,
/// the build's feature and the session's policy of that name on; under the policy off the send
/// waits on the socket until it takes the frame, as zenoh-pico's does, which
/// `tests::group_congested` reads), and the chain ends with the drop marker only where the session
/// sends the stop fragment (`tx-fragment-credit`; without it the chain ends where it was cut, as
/// zenoh-pico's does) and its link has a batch for it.
#[cfg(all(feature = "multicast-send-hold", feature = "tx-fragment-credit"))]
mod cut {
    use std::sync::atomic::AtomicBool;

    use wz_session_core::app_link_table::ProgramEvent;

    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::join_decode::decode_join;
    use wz_session_core::policy::MulticastSendHold;
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::session_init_params::TxQueueConf;

    use super::super::client_config;
    use super::super::group_stack::MemberStack;
    use super::*;

    /// A payload whose put is a chain of several more fragments than a lane of one batch holds.
    const LARGE: [u8; 12_000] = [0x6c; 12_000];
    /// The group's batch, which every fragment of a chain fits.
    const BATCH: usize = 2_048;
    /// Whether a link has a batch for a cut chain's marker behind the fragment its socket refused:
    /// its pipeline's, or a ring's of more than one. A ring of one batch has room for the marker
    /// only where it is longer than that fragment, as one laid out for a wider batch is.
    const MARKS_THE_CUT: bool = cfg!(wz_link_pipeline) || crate::arena::LINK_TX_SLOTS > 1;

    /// A member's stack whose group socket can be made full: while it is, the socket takes nothing
    /// and answers would-block; otherwise it is the member's stack. It keeps each datagram it
    /// takes, in order.
    struct Gated {
        stack: MemberStack,
        full: Arc<AtomicBool>,
        wire: Arc<Mutex<Vec<Vec<u8>>>>,
        link: Arc<Mutex<Option<LinkHandle>>>,
    }

    impl AppPort for Gated {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            let opened = self.stack.open(link, kind, locator);
            if matches!(opened, ProgramOpen::Up) {
                *self.link.lock().unwrap() = Some(link);
            }
            opened
        }

        fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            if self.full.load(Ordering::SeqCst) {
                return ProgramSend::WouldBlock;
            }
            self.wire.lock().unwrap().push(bytes.to_vec());
            self.stack.send(link, bytes)
        }

        fn close(&self, link: LinkHandle) {
            self.stack.close(link);
        }
    }

    /// A member over a [`Gated`] stack, whose pipeline's lanes hold two batches each, one for a
    /// chain and one for its stop, and whose group holds what its full socket refuses.
    struct GatedMember {
        engine: EngineHold<Engine>,
        transport: TransportHold,
        full: Arc<AtomicBool>,
        wire: Arc<Mutex<Vec<Vec<u8>>>>,
        link: Arc<Mutex<Option<LinkHandle>>>,
    }

    impl GatedMember {
        fn open(network: &Arc<Network>, member: u8) -> Self {
            Self::open_with(network, member, |_| {})
        }

        /// [`Self::open`], its config changed by `change` before the open.
        fn open_with(
            network: &Arc<Network>,
            member: u8,
            change: impl FnOnce(&mut crate::tests::Stated),
        ) -> Self {
            let own = Arc::new(Mutex::new(None));
            let full = Arc::new(AtomicBool::new(false));
            let wire = Arc::new(Mutex::new(Vec::new()));
            let link = Arc::new(Mutex::new(None));
            let transport = AppTransport::over_port(
                AppLinkTable::new(),
                Gated {
                    stack: MemberStack {
                        network: Arc::clone(network),
                        member,
                        transport: Arc::clone(&own),
                    },
                    full: Arc::clone(&full),
                    wire: Arc::clone(&wire),
                    link: Arc::clone(&link),
                },
                Some(crate::calling_thread),
            );
            *own.lock().unwrap() = Some(TransportHold::loose(&transport));
            let mut config = member_config(member, GROUP).with(|config| CoopConfig {
                tx_queue: TxQueueConf {
                    sizes: [2; Priority::NUM],
                    wait_before_drop_us: 20_000,
                    no_progress_us: None,
                    // Zenoh's queue, whose chains draw on the session's fragment budget
                    // (`TxQueueConf::fragment_credit`), which the test config's pico queue does not.
                    fragment_credit: true,
                    ..client_config().tx_queue
                },
                ..config
            });
            change(&mut config);
            let mut policy = crate::engine::resolve_policy(&config);
            // Both values are in the domain of a build that carries the hold, as this module's.
            policy
                .select_multicast_send_hold(MulticastSendHold::On)
                .expect("the build carries the hold");
            let engine = Engine::open_stated_under(
                app_links(SessionTransport::new(transport.clone(), &config.limits)),
                host::Clock,
                host::Entropy,
                config,
                policy,
            )
            .expect("the member joins");
            Self {
                engine,
                transport,
                full,
                wire,
                link,
            }
        }

        /// The stack takes datagrams again and says so.
        fn writable(&self) {
            open_gate(&self.full, &self.link, &self.transport);
        }
    }

    /// The gate of [`Gated`] takes datagrams again, and its transport is told the group's link
    /// is writable.
    fn open_gate(full: &AtomicBool, link: &Mutex<Option<LinkHandle>>, transport: &AppTransport) {
        full.store(false, Ordering::SeqCst);
        let link = link.lock().unwrap().expect("the group was joined");
        let _ = transport.event(link, ProgramEvent::Writable);
    }

    /// A reply a member's queryable makes while its group's socket is full and the group's link has
    /// no room left to keep it is refused to the queryable in its call (`ReplyError::NoRoom`), as
    /// a link's is, and the query's Final still leaves once the socket takes datagrams again, behind
    /// an Err that says the answer was cut: the get hears every reply answered `Ok`, which the link
    /// kept, and none refused. The CONTROL is
    /// a reply made with room, answered `Ok` and heard. Turned red by a group's reply answered
    /// `Ok` though it was dropped (`GroupPush::reply`).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_reply_the_groups_socket_has_no_room_for_is_refused_to_its_queryable() {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::query_sink::{AnswerParts, ReplyError};
        use wz_session_core::reply_sink::ReplyRef;

        /// What a get heard, its callback gone once the get is over.
        type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

        let network = Arc::new(Network::default());
        let first = open_member(&network, 1, member_config(1, GROUP)).expect("the first joins");
        SessionDrive::start_read_task(&*first).expect("the first's read task starts");
        // The datagram its full socket refuses is held for it, so a reply answered `Ok` leaves.
        let second = GatedMember::open(&network, 2);
        SessionDrive::start_read_task(&*second.engine).expect("the second's read task starts");
        let answers: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let into = Arc::clone(&answers);
        second
            .engine
            .declare_entity_on_wire(
                "demo/group/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&second.engine, move |query, out| {
                        // Past what the link keeps of a full socket: a batch of 2,048 B.
                        let replies = if query.keyexpr.ends_with("full") {
                            64
                        } else {
                            1
                        };
                        for at in 0..replies {
                            let payload = [at; 512];
                            let answered = out.send(AnswerParts::put(&payload));
                            let refused = answered.is_err();
                            into.lock().unwrap().push(answered);
                            if refused {
                                break;
                            }
                        }
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        until_members_know_each_other(&first, &second.engine);
        let ask = |keyexpr: &str| {
            let heard = Heard::default();
            let into = Arc::clone(&heard);
            let mut opts = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            // Past every wait below, so only the Final ends the get.
            opts.timeout_ms = 60_000;
            let issued = first.issue_get(
                &wz_capi_port::GetOrder::plain(
                    keyexpr,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(opts.ask()),
                ),
                None,
                ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                    into.lock().unwrap().push(view.payload.to_vec());
                }),
            );
            assert_eq!(issued, Ok(1), "one leg: the group");
            heard
        };

        let heard = ask("demo/group/room");
        until("the get with room to end", || {
            Arc::strong_count(&heard) == 1
        });
        assert_eq!(
            *heard.lock().unwrap(),
            [[0u8; 512].to_vec()],
            "CONTROL: heard"
        );
        assert_eq!(
            *answers.lock().unwrap(),
            [Ok(())],
            "CONTROL: a reply with room"
        );

        answers.lock().unwrap().clear();
        second.full.store(true, Ordering::SeqCst);
        let heard = ask("demo/group/full");
        until("the queryable to be refused a reply", || {
            answers.lock().unwrap().last().is_some_and(Result::is_err)
        });
        let answered = std::mem::take(&mut *answers.lock().unwrap());
        let (refused, went) = answered.split_last().expect("one answer at least");
        assert_eq!(
            *refused,
            Err(ReplyError::NoRoom),
            "after {} answered",
            went.len()
        );
        assert!(went.iter().all(Result::is_ok), "{answered:?}");
        second.writable();
        until("the get to end by its Final", || {
            Arc::strong_count(&heard) == 1
        });
        let kept = (0..went.len()).map(|at| [at as u8; 512].to_vec());
        let cut = wz_session_core::reply_stage::ReplyParts::CUT_PAYLOAD.to_vec();
        // The get hands out an Err as it comes, and holds the replies it consolidates to its end.
        assert_eq!(
            *heard.lock().unwrap(),
            [cut].into_iter().chain(kept).collect::<Vec<_>>(),
            "every reply answered Ok, none refused, and the Err of a cut answer were heard"
        );
        SessionDrive::close(&*second.engine);
        SessionDrive::close(&*first);
    }

    /// A group's Requests are never kept for room, so where its socket has no room for the Final of
    /// a Request refused for want of a row, the group keeps the Final (`owed_finals::OwedFinals`), and
    /// a Request refused while its places are taken has its Final dropped and counted as a reply the
    /// group's congestion drops. The CONTROL is every refused Request before that one, whose Final is
    /// kept and nothing counts dropped. Turned red by a Final past the places that is not counted
    /// (`GroupNotes::owes_end`), or one kept in the place of the first.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_refused_final_the_groups_row_has_no_place_for_is_counted_a_reply_drop() {
        use wz_capi_port::{QueryRow, QueryableSink, ReplyCallback};
        use wz_session_core::limit_binding::Quota;
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::query_sink::QueryRef;
        use wz_session_core::reply_sink::ReplyRef;

        let network = Arc::new(Network::default());
        let first = open_member(&network, 1, member_config(1, GROUP)).expect("the first joins");
        SessionDrive::start_read_task(&*first).expect("the first's read task starts");
        let second = GatedMember::open_with(&network, 2, |config| {
            config.limits = super::super::entity_tables::lowered(|l| {
                l.select_max_pending_finals(Quota::at_most(2))
            });
        });
        SessionDrive::start_read_task(&*second.engine).expect("the second's read task starts");
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = Arc::clone(&kept);
        let reach = crate::EngineHold::downgrade(&second.engine);
        second
            .engine
            .declare_entity_on_wire(
                "demo/group/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    QueryableSink::shared(
                        move |_query: &QueryRef<'_>,
                              row: QueryRow,
                              _queryable: wz_capi_port::QblId| {
                            let engine = reach.upgrade().expect("the session answering its query");
                            let held = engine.keep_query(row).expect("room to keep the query");
                            slot.lock().unwrap().extend(held);
                        },
                    ),
                ),
            )
            .expect("the engine has queryables in this build");
        until_members_know_each_other(&first, &second.engine);
        let ask = |keyexpr: &str| {
            let mut opts = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            opts.timeout_ms = 3_000;
            first.issue_get(
                &wz_capi_port::GetOrder::plain(
                    keyexpr,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(opts.ask()),
                ),
                None,
                ReplyCallback::shared(|_view: &ReplyRef<'_>| {}),
            )
        };
        assert_eq!(ask("demo/group/a"), Ok(1), "one leg: the group");
        assert_eq!(ask("demo/group/b"), Ok(1), "one leg: the group");
        until("the second to keep two queries", || {
            kept.lock().unwrap().len() == 2
        });

        second.full.store(true, Ordering::SeqCst);
        let before = second.engine.group_drops();
        let answered = |count: usize| {
            until("the refused query's Final to be kept or dropped", || {
                second
                    .engine
                    .takes
                    .refusals_answered
                    .load(Ordering::Relaxed)
                    == count
            });
        };
        assert_eq!(ask("demo/group/c"), Ok(1), "one leg: the group");
        answered(1);
        assert_eq!(
            second.engine.group_drops(),
            before,
            "CONTROL: the first refused Final is sent or waits in the group's row"
        );
        // The group's stage takes a Final while it has room of its own; once it holds what the
        // socket refused, a refused Final is kept, and one after as many as are finds no place.
        let places = crate::engine::owed_finals::OWED_FINALS;
        let mut asked = 1;
        while second.engine.group_drops() == before && asked < 2 * places {
            asked += 1;
            assert_eq!(
                ask(&format!("demo/group/r{asked}")),
                Ok(1),
                "one leg: the group"
            );
            answered(asked);
        }
        assert_eq!(
            second.engine.queries_refused(),
            asked as u64,
            "each one refused"
        );
        assert_eq!(
            second.engine.group_drops(),
            before + 1,
            "one refused Final the group had no place for, of {asked} refused"
        );
        assert!(asked > places, "a place for each before it");

        second.writable();
        let rows: Vec<QueryRow> = kept.lock().unwrap().drain(..).collect();
        for row in rows {
            second.engine.release_query(row);
        }
        SessionDrive::close(&*second.engine);
        SessionDrive::close(&*first);
    }

    /// Whether `wire` holds a datagram that carries `payload`.
    fn carried(wire: &Mutex<Vec<Vec<u8>>>, payload: &[u8]) -> bool {
        wire.lock()
            .unwrap()
            .iter()
            .any(|datagram| datagram.windows(payload.len()).any(|at| at == payload))
    }

    /// Under the policy on, a put whose frame the group's socket refused, made by a thread that is
    /// not the reader, marks the group's row due at once, so the reader, whose wait reads the
    /// row's due, offers the frame again on the group's tick and not at the next beacon a minute
    /// away. CONTROL: before the put the row is due at that beacon, and the put's frame is held,
    /// not sent nor dropped. Turned red by a put that leaves its group's row due as it was
    /// (`GroupTx::send`).
    #[test]
    fn a_put_whose_frame_the_socket_refused_marks_its_groups_row_due_at_once() {
        let network = Arc::new(Network::default());
        let first = GatedMember::open_with(&network, 1, |config| {
            config.groups[0].profile.lease_ms = 180_000;
            config.groups[0].profile.join_interval_ms = 60_000;
        });
        let row_due = || {
            first
                .engine
                .group_row_and_rejoin_due_us()
                .expect("the group's row")
                .0
        };
        let at_the_beacon = row_due();
        first.full.store(true, Ordering::SeqCst);
        let sent = first.engine.publish_on_wire_all(
            "demo/group/held",
            &WireKey::literal(),
            b"held-by-the-driver",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        assert!(sent.is_ok(), "the put is taken: {sent:?}");
        assert!(
            !carried(&first.wire, b"held-by-the-driver"),
            "CONTROL: the put's frame is not sent while the socket is full"
        );
        assert_eq!(
            first.engine.group_congestion_drops(),
            crate::tests::group_congested::counted(0),
            "CONTROL: the put's frame is held, not dropped"
        );
        let marked = row_due();
        assert!(
            marked.saturating_add(30_000_000) < at_the_beacon,
            "the row is due at once, not at the beacon: {marked} against {at_the_beacon}"
        );
        SessionDrive::close(&*first.engine);
    }

    /// Under the policy on, a declaration the group is told, whose frame the group's socket refused,
    /// marks the group's row due at once, as a put's does, so the reader offers the frame again on
    /// the group's tick and not at the next beacon a minute away, whichever form the operation
    /// tells the group in: a plan's leg to the row or a try of the row's send place. CONTROL: the
    /// declaration's frame is not on the wire while the socket is full. Turned red by a tell that
    /// leaves its group's row due as it was (`GroupTx::send`).
    #[test]
    fn a_declaration_whose_frame_the_socket_refused_marks_its_groups_row_due_at_once() {
        let network = Arc::new(Network::default());
        let first = GatedMember::open_with(&network, 1, |config| {
            config.groups[0].profile.lease_ms = 180_000;
            config.groups[0].profile.join_interval_ms = 60_000;
        });
        let row_due = || first.engine.group_row_due_us().expect("the group's row");
        let at_the_beacon = row_due();
        first.full.store(true, Ordering::SeqCst);
        let wrote = first.wire.lock().unwrap().len();
        let _heard = subscribe(&first.engine, "demo/group/told");
        assert_eq!(
            first.wire.lock().unwrap().len(),
            wrote,
            "CONTROL: nothing leaves on the wire while the socket is full"
        );
        let marked = row_due();
        assert!(
            marked.saturating_add(30_000_000) < at_the_beacon,
            "the row is due at once, not at the beacon: {marked} against {at_the_beacon}"
        );
        SessionDrive::close(&*first.engine);
    }

    /// What a group's session sends of its own keeps its order on the wire: the open's JOIN before
    /// any frame, a frame the full socket refused before the JOIN that fell due behind it, whose
    /// numbers that JOIN advertises, and at the close what an open batch window holds, then the
    /// Close, last. No read task runs, so each step is one this thread makes. CONTROL: the refused
    /// frame and the window's are on no wire before the step that owes them. Turned red by a send
    /// place that offers a Close ahead of what its batch holds (`send_place::PlaceState::send_unframed`).
    /// The refused frame's place ahead of the JOIN is kept by the step's offer and by the place.
    #[test]
    fn a_groups_own_sends_keep_their_order_at_the_open_behind_a_full_socket_and_at_the_close() {
        use wz_session_core::wire_const::{T_MID_CLOSE, T_MID_JOIN};

        let network = Arc::new(Network::default());
        let first = GatedMember::open(&network, 1);
        let engine: &Engine = &first.engine;
        // Where the first datagram `of` names left, in the order the socket took them.
        let at = |from: usize, of: &dyn Fn(&[u8]) -> bool| {
            first
                .wire
                .lock()
                .unwrap()
                .iter()
                .skip(from)
                .position(|datagram| of(datagram))
                .map(|at| at + from)
        };
        let of_kind = |mid: u8| {
            move |datagram: &[u8]| datagram.first().is_some_and(|head| head & 0x1f == mid)
        };
        let holding = |payload: &'static [u8]| {
            move |datagram: &[u8]| datagram.windows(payload.len()).any(|at| at == payload)
        };
        let blocking_put = |payload: &[u8]| {
            let sent = engine.publish_on_wire_all(
                "demo/group/ordered",
                &WireKey::literal(),
                payload,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            assert!(sent.is_ok(), "the put is taken: {sent:?}");
        };
        assert_eq!(
            at(0, &of_kind(T_MID_JOIN)),
            Some(0),
            "the open's JOIN is the first datagram of the session"
        );

        first.full.store(true, Ordering::SeqCst);
        blocking_put(b"refused-first");
        assert_eq!(
            at(0, &holding(b"refused-first")),
            None,
            "CONTROL: the full socket took no frame"
        );
        let before = first.wire.lock().unwrap().len();
        // Past the member's beacon interval (`member_config`), so the next step owes a JOIN too.
        std::thread::sleep(Duration::from_millis(150));
        first.writable();
        until("the JOIN that fell due behind the refused frame", || {
            SessionDrive::read(engine, false).expect("the session reads");
            at(before, &of_kind(T_MID_JOIN)).is_some()
        });
        let frame = at(before, &holding(b"refused-first")).expect("the refused frame left");
        assert!(
            Some(frame) < at(before, &of_kind(T_MID_JOIN)),
            "the refused frame left before the JOIN that advertises its number"
        );

        assert_eq!(engine.batch_all(BatchStep::Start), 1, "the group's window");
        blocking_put(b"in-the-window");
        assert_eq!(
            at(0, &holding(b"in-the-window")),
            None,
            "CONTROL: the window holds the put"
        );
        SessionDrive::close(engine);
        let window = at(0, &holding(b"in-the-window")).expect("the window was flushed");
        let close = at(0, &of_kind(T_MID_CLOSE)).expect("the Close left");
        assert!(window < close, "what the window held left before the Close");
        assert_eq!(
            close + 1,
            first.wire.lock().unwrap().len(),
            "the Close is the last datagram of the session"
        );
    }

    /// A JOIN asked from a thread that is not the reader, while the read task holds the reader's
    /// seat, leaves at once: the call sends it through the group's row's send place, and not at
    /// the next beacon a minute away. CONTROL: the opening's JOINs alone have left once the reader
    /// waits. Turned red by a call that leaves the JOIN to a step of the group's session
    /// (`Session::send_join_on_groups` asking the session's cells, or `GroupTx::join_or_owe` with
    /// no `join_at_once`), the reader then asleep until the beacon.
    #[test]
    fn a_join_asked_while_the_read_task_waits_leaves_at_once() {
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        // The reader's wait is bounded by what is due alone.
        config.idle_wait_ms = u32::MAX;
        let member = quiet_member_under(&network, config);
        let polls = member.takes.polls.load(Ordering::SeqCst);
        SessionDrive::start_read_task(&*member).expect("the member's read task starts");
        // Nothing is due before the beacon a minute away.
        until("the reader to wait on its inputs", || {
            member.takes.polls.load(Ordering::SeqCst) > polls
        });
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS,
            "CONTROL: the opening's JOINs alone have left"
        );
        assert_eq!(
            member.send_join_on_groups(),
            Ok(1),
            "the one group is asked"
        );
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS + 1,
            "the JOIN left inside the call, not at the next beacon"
        );
        SessionDrive::close(&*member);
    }

    /// How many JOINs the socket took.
    fn joins_on(wire: &Mutex<Vec<Vec<u8>>>) -> usize {
        wire.lock()
            .unwrap()
            .iter()
            .filter(|datagram| decode_join(datagram).is_some())
            .count()
    }

    /// The fragments of `datagrams`, in order: each one's sequence number, whether more follows
    /// it and whether it is the drop marker.
    fn fragments_on(datagrams: &Mutex<Vec<Vec<u8>>>) -> Vec<(u64, bool, bool)> {
        datagrams
            .lock()
            .unwrap()
            .iter()
            .filter_map(|datagram| match parse_inbound(datagram) {
                Ok(InboundFrame::Fragment {
                    sn, more, markers, ..
                }) => Some((sn, more, markers.dropped)),
                _ => None,
            })
            .collect()
    }

    /// The sequence number of a datagram on the reliable channel: a frame's, or a fragment's, behind the
    /// JOIN it may begin with, as an ask for what stands lies behind one.
    fn reliable_sn(datagram: &[u8]) -> Option<u64> {
        let join = wz_session_core::join_decode::read_join(datagram);
        match parse_inbound(&datagram[join.map_or(0, |(_, len)| len)..]) {
            Ok(InboundFrame::Frame {
                reliable: true, sn, ..
            })
            | Ok(InboundFrame::Fragment {
                reliable: true, sn, ..
            }) => Some(sn),
            _ => None,
        }
    }

    /// Under the policy on, the first member's socket is full when it puts a chain: the socket
    /// refuses the first fragment, which the driver holds in its slot, and the next finds no room
    /// behind it for the whole of the put's wait, so the chain is cut with the drop marker, held
    /// behind the fragment, and the put counted as a congestion drop. Once the socket takes
    /// datagrams again, the held fragment and the marker leave and the second member drops the
    /// chain: it hears the put that follows and never the large one. A link of one batch
    /// ([`MARKS_THE_CUT`]) may have no room beside the held fragment, so its chain ends there with
    /// no marker. The marker leaves out the number of the fragment that did not leave, since a member
    /// may read no marker and finds the cut by it; with no marker the next frame carries it. Every
    /// JOIN the
    /// first sent advertises the sequence number of the next reliable datagram its socket took,
    /// the one asked for while the socket was full among them.
    #[test]
    fn a_chain_the_lane_has_no_room_for_is_cut_with_the_drop_marker_and_dropped() {
        let network = Arc::new(Network::default());
        let second = open_member(&network, 2, member_config(2, GROUP)).expect("the second joins");
        SessionDrive::start_read_task(&*second).expect("the second's read task starts");
        let heard = subscribe(&second, "demo/group/**");
        // The first's JOIN at its open admits it at the second, which reads its frames from then.
        let first = GatedMember::open(&network, 1);
        until("the second to list the first", || {
            second.group_member_zids() == [vec![1u8; 4]]
        });

        first.full.store(true, Ordering::SeqCst);
        let sent = first.engine.publish_on_wire_all(
            "demo/group/large",
            &WireKey::literal(),
            &LARGE,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        );
        assert_eq!(
            sent,
            Err(FanoutError::HeldConduit),
            "pico's queue tells of a drop"
        );
        assert_eq!(
            first.engine.group_congestion_drops(),
            crate::tests::group_congested::counted(1),
            "the chain found no room for a fragment"
        );
        #[cfg(feature = "link-facts")]
        assert_eq!(
            wz_capi_port::SessionApi::session_link_counts(&*first.engine).messages_lost_this_life,
            1,
            "the session counts the message its group's link lost"
        );

        // A JOIN asked while the socket is full waits for it, behind what the writer holds, and
        // leaves at the group's next step once the socket takes datagrams again: the put after it
        // waits for it, since the put writes what is staged itself.
        assert_eq!(first.engine.send_join_on_groups(), Ok(1));
        let joins_in_the_cut = joins_on(&first.wire);
        first.writable();
        SessionDrive::start_read_task(&*first.engine).expect("the first's read task starts");
        until("the JOIN asked during the cut to leave", || {
            joins_on(&first.wire) > joins_in_the_cut
        });
        put_beside_the_reads(&first.engine, "demo/group/small", b"after-the-cut");
        until("the second to hear the put after the cut", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|payload| payload == b"after-the-cut")
        });
        assert!(
            !heard
                .lock()
                .unwrap()
                .iter()
                .any(|payload| payload.len() == LARGE.len()),
            "the second dropped the chain that was cut"
        );
        SessionDrive::close(&*first.engine);
        SessionDrive::close(&*second);

        let wire = first.wire.lock().unwrap().clone();
        // The chain as the socket took it: fragments that say more follows, then the marker.
        let fragments = fragments_on(&first.wire);
        let marked = fragments.last().is_some_and(|(_, _, dropped)| *dropped);
        let run = if MARKS_THE_CUT || marked {
            let (marker, run) = fragments
                .split_last()
                .expect("the chain's fragments were sent");
            assert!(
                marker.2 && marker.1,
                "the chain ends with the drop marker: {fragments:?}"
            );
            assert_eq!(
                Some(marker.0),
                run.last().map(|last| last.0 + 2),
                "the marker leaves the fragment that did not its number: {fragments:?}"
            );
            run
        } else {
            let mut numbers = wire.iter().filter_map(|sent| reliable_sn(sent));
            let of_chain = numbers.by_ref().nth(fragments.len().saturating_sub(1));
            assert_eq!(
                numbers.next(),
                of_chain.map(|last| last + 1),
                "the frame after the cut chain carries the number of the fragment that did not \
                 leave: {fragments:?}"
            );
            &fragments[..]
        };
        assert!(
            !run.is_empty() && run.iter().all(|(_, more, dropped)| *more && !*dropped),
            "{fragments:?}"
        );
        assert!(
            run.len() < LARGE.len() / BATCH,
            "the chain was cut, not sent whole: {fragments:?}"
        );
        assert!(
            run.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1),
            "one sequence number after another: {fragments:?}"
        );

        let mut joins = 0;
        for (at, datagram) in wire.iter().enumerate() {
            let Some(join) = decode_join(datagram) else {
                continue;
            };
            if let Some(next) = wire[at..].iter().find_map(|sent| reliable_sn(sent)) {
                assert_eq!(
                    join.next_sn_reliable, next,
                    "the JOIN at {at} advertises the next reliable datagram written"
                );
                joins += 1;
            }
        }
        assert!(
            joins >= 2,
            "the JOIN of the open and the one asked during the cut: {joins}"
        );
    }
}

/// What wakes a read of a session that holds a group: the group's next datagram, which the read
/// waits on beside the session's links, and the group's session being due with nothing arriving,
/// and nothing else.
mod woken {
    use wz_capi_port::SessionApi;
    use wz_runtime_coop::ClockSource;

    use super::*;

    /// A clock that stands still, far from where it started.
    #[derive(Clone)]
    struct Stopped;

    impl ClockSource for Stopped {
        fn now_us(&self) -> u64 {
            1_000_000_000_000
        }
    }

    /// A member's stack alone on the group: it joins [`GROUP`] and keeps each datagram its session
    /// sends, with the thread that sent it; what the members send is what the test hands in.
    #[derive(Default)]
    struct Alone {
        sent: Mutex<Vec<Vec<u8>>>,
        threads: Mutex<Vec<std::thread::ThreadId>>,
        link: Mutex<Option<LinkHandle>>,
    }

    struct AlonePort(Arc<Alone>);

    impl AppPort for AlonePort {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            if kind != AppLinkKind::Group || locator != GROUP {
                return ProgramOpen::Refused;
            }
            *self.0.link.lock().unwrap() = Some(link);
            ProgramOpen::Up
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            self.0.sent.lock().unwrap().push(bytes.to_vec());
            self.0
                .threads
                .lock()
                .unwrap()
                .push(std::thread::current().id());
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, _link: LinkHandle) {}
    }

    /// A member whose beacon is due ten hours after its open and whose read waits at most
    /// `idle_wait_ms` for input, alone on the group over a stack of its own, on `clock`.
    fn open_alone<C: ClockSource + Clone + 'static>(
        clock: C,
        idle_wait_ms: u32,
    ) -> (EngineHold<Session<AppLinks, C>>, Arc<Alone>, TransportHold) {
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 108_000_000;
        config.groups[0].profile.join_interval_ms = 36_000_000;
        config.idle_wait_ms = idle_wait_ms;
        let stack = Arc::new(Alone::default());
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            AlonePort(Arc::clone(&stack)),
            Some(crate::calling_thread),
        );
        let links = app_links(SessionTransport::new(transport.clone(), &config.limits));
        let engine =
            Session::open_stated(links, clock, host::Entropy, config).expect("the member joins");
        (engine, stack, transport)
    }

    /// With nothing arriving and a clock that does not move, each read waits its whole idle wait
    /// on the group's socket and on the session's next beacon, which such a clock never reaches:
    /// the reads do not spin.
    #[test]
    fn a_quiet_group_on_a_stopped_clock_is_not_read_without_end() {
        let (member, _stack, _transport) = open_alone(Stopped, 100);
        let started = Instant::now();
        let mut reads = 0usize;
        while started.elapsed() < Duration::from_millis(600) {
            SessionDrive::read(&*member, false).expect("the session is open");
            reads += 1;
        }
        assert!(reads <= 20, "{reads} reads in 600 ms: a read did not wait");
        SessionDrive::close(&*member);
    }

    /// A read with nothing due waits on the group's socket: no tick ends it, and the datagram handed
    /// in does. Its idle wait and its next beacon are far past any run, so nothing else ends it.
    /// Turned red by a read that ends before the datagram came; one the datagram does not wake never
    /// ends.
    #[test]
    fn a_datagram_handed_in_wakes_a_read_that_waits_on_the_group() {
        let (member, stack, transport) = open_alone(host::Clock, u32::MAX);
        let link = stack.link.lock().unwrap().expect("the group was joined");
        // A session opens with its Close and JOIN, the JOIN once more by itself, and the beacons
        // close behind them, each due by itself: the reads that send them end at those dues, and
        // the read this test times begins behind the last.
        let opening = 2 + usize::from(wz_session_core::multicast_dispatch::JOINS_BEGUN);
        until("the session to send its opening", || {
            SessionDrive::read(&*member, false).expect("the session is open");
            stack.sent.lock().unwrap().len() >= opening
        });
        // CONTROL: no due ends the read this test times, so only the datagram can.
        #[cfg(any(
            feature = "multicast-send-hold",
            all(feature = "app-transport", feature = "liveliness")
        ))]
        {
            let due_us = member.group_row_due_us().expect("the group's row");
            let left_us = due_us.saturating_sub(host::Clock.now_us());
            assert!(
                left_us > 60_000_000,
                "CONTROL: nothing is due within a minute, but something is {left_us} us on"
            );
        }
        let waits_before = member.takes.polls.load(Ordering::SeqCst);
        let reading = {
            let member = member.clone();
            std::thread::spawn(move || {
                SessionDrive::read(&*member, false).expect("the session is open");
                Instant::now()
            })
        };
        // The datagram is handed in once the read made its wait on the inputs, however long its
        // thread takes to reach it.
        until("the read to wait on its inputs", || {
            member.takes.polls.load(Ordering::SeqCst) > waits_before
        });
        let handed_in = Instant::now();
        transport
            .received(link, &[0u8; 4], Some(source(9).as_str()))
            .expect("handed in");
        until("the read to end", || reading.is_finished());
        let returned = reading.join().expect("the read");
        assert!(
            returned >= handed_in,
            "the read returned {:?} before the datagram came",
            handed_in.duration_since(returned)
        );
        SessionDrive::close(&*member);
    }

    /// Ten puts on the group are ten datagrams, each written by the putting thread before its put
    /// returns, with one take of the session a put and no read run: nothing waits for a step of
    /// the group, or for a read to wake, to leave, as zenoh-pico's put writes a multicast message
    /// on its caller's thread.
    #[test]
    fn a_put_on_the_group_is_written_by_the_putting_thread_before_it_returns() {
        let (member, stack, _transport) = open_alone(host::Clock, 5_000);
        let here = std::thread::current().id();
        let sent_before = stack.sent.lock().unwrap().len();
        let takes_before = member.takes.core.load(Ordering::SeqCst);
        for at in 0..10u8 {
            let payload = [b'p', at];
            put(&member, "demo/group/now", &payload);
            let sent = stack.sent.lock().unwrap();
            assert_eq!(
                sent.len(),
                sent_before + usize::from(at) + 1,
                "put {at} was written before it returned"
            );
            assert!(sent
                .last()
                .is_some_and(|datagram| datagram.ends_with(&payload)));
        }
        assert!(
            stack.threads.lock().unwrap()[sent_before..]
                .iter()
                .all(|thread| *thread == here),
            "every one on the putting thread"
        );
        assert_eq!(
            member.takes.core.load(Ordering::SeqCst) - takes_before,
            10,
            "one take of the session a put"
        );
        SessionDrive::close(&*member);
    }

    /// A read that waits over the session's links after a read waited in a group's receive names
    /// the group's input to that wait again first, once, and the reads after it name nothing, as no
    /// read waited in the receive since. CONTROL: the reads before any read waited in a receive
    /// name nothing. Turned red by a wait over the links made with the input left out of it
    /// (`Session::pump_wait` without its `rest_groups_on_their_input`), which on Winsock waits
    /// on an event no datagram sets, or by one that names it again at every wait.
    #[test]
    fn a_wait_over_the_links_after_one_in_a_groups_receive_names_the_groups_input_once() {
        use std::sync::atomic::Ordering::SeqCst;
        let (member, _stack, _transport) = open_alone(host::Clock, 1);
        let rested = || member.takes.group_inputs_rested.load(SeqCst);
        for _ in 0..3 {
            SessionDrive::read(&*member, false).expect("the session is open");
        }
        assert_eq!(rested(), 0, "CONTROL: no read waited in a receive");
        member.owe_group_inputs();
        SessionDrive::read(&*member, false).expect("the session is open");
        assert_eq!(rested(), 1, "the one group's input named again");
        for _ in 0..3 {
            SessionDrive::read(&*member, false).expect("the session is open");
        }
        assert_eq!(rested(), 1, "named once, not at every wait");
        SessionDrive::close(&*member);
    }

    /// A read that waits in its group's receive asks after each datagram whether the session owes
    /// it a turn of its own, off the session's due word with no take of the session's lock, at any
    /// reading of the clock; a closed session owes the read its end, asked with no take either.
    /// Turned red by an ask that takes the session's lock where the word is read with nothing held
    /// (`Session::read_owed` through `Session::live`), one take a datagram, which a put of
    /// another thread then waits behind; in the one-lock form too, whose word is the target's
    /// atomic word.
    #[test]
    fn a_waiting_reads_ask_for_a_turn_takes_no_lock() {
        use std::sync::atomic::Ordering::SeqCst;
        let (member, _stack, _transport) = open_alone(host::Clock, 5_000);
        // A put lets the session go, which writes its due.
        put(&member, "demo/group/now", b"due");
        let takes = member.takes.core.load(SeqCst);
        let now_us = host::Clock.now_us();
        for at in [0, now_us, u64::MAX] {
            let _ = member.group_read_owed(at);
        }
        assert!(
            member.group_read_owed(u64::MAX),
            "every due has come by the end of the clock"
        );
        assert_eq!(
            member.takes.core.load(SeqCst),
            takes,
            "no take of the session's lock"
        );
        SessionDrive::close(&*member);
        let takes = member.takes.core.load(SeqCst);
        assert!(
            member.group_read_owed(0),
            "a closed session owes the read its end"
        );
        assert_eq!(member.takes.core.load(SeqCst), takes, "asked with no take");
    }

    /// A publisher's bare put through its write filter, on a session whose one transport is a
    /// group, goes to the group the plain way its filter's row keeps: it is answered as sent, its
    /// datagram is written before the put returns, with one take of the session and no key named
    /// in the session's tables. CONTROL: a put whose filter's row keeps no plain way is answered
    /// `NotPlain`. Turned red by a put on the groups that
    /// answers `NotPlain` for the general publish to send the put again (`Session::put_on_faces`
    /// without its put on the groups of a session whose faces rest), which takes the session twice, or by one that names the key in the session's tables.
    #[test]
    fn a_bare_put_through_its_filter_reaches_the_group_the_plain_way() {
        use std::sync::atomic::Ordering::SeqCst;
        let (member, stack, _transport) = open_alone(host::Clock, 5_000);
        let hold = member
            .acquire_keyexpr("demo/group/plain")
            .expect("a session with ids left declares a keyexpr");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        // Each filter is declared on the key's own declaration, which its row names its puts by.
        let declare = || {
            member
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/group/plain",
                    &wire,
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id
        };
        let bare = declare();
        assert_eq!(
            member.put_bare(bare, b"general"),
            wz_capi_port::FilteredPut::NotPlain,
            "CONTROL: a row that keeps no plain way"
        );
        let filter = declare();
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        member.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        let sent_before = stack.sent.lock().unwrap().len();
        let (takes, namings) = (
            member.takes.core.load(SeqCst),
            member.takes.namings.load(SeqCst),
        );
        assert!(
            matches!(
                member.put_bare(filter, b"plain"),
                wz_capi_port::FilteredPut::Sent(Ok(_))
            ),
            "the bare put is sent the plain way"
        );
        assert_eq!(
            member.takes.core.load(SeqCst) - takes,
            1,
            "one take of the session for the put"
        );
        assert_eq!(
            member.takes.namings.load(SeqCst),
            namings,
            "no key named in the session's tables"
        );
        let sent = stack.sent.lock().unwrap();
        assert_eq!(
            sent.len(),
            sent_before + 1,
            "one datagram, written before it returned"
        );
        assert!(sent
            .last()
            .is_some_and(|datagram| datagram.ends_with(b"plain")));
        drop(sent);
        drop(hold);
        SessionDrive::close(&*member);
    }

    /// Whether `datagram` carries `payload` anywhere in it.
    fn carries(datagram: &[u8], payload: &[u8]) -> bool {
        datagram
            .windows(payload.len())
            .any(|window| window == payload)
    }

    /// Inside a batch window a put on the group is held, not written: the flush writes the
    /// window's puts as one datagram and keeps the window open; an express put takes the window's
    /// frame with it at once; the stop writes what is left and closes the window, after which a
    /// put is written by itself again. Every write is the calling thread's.
    #[test]
    fn inside_a_batch_window_a_put_on_the_group_is_written_at_the_flush() {
        let (member, stack, _transport) = open_alone(host::Clock, 5_000);
        let sent = || stack.sent.lock().unwrap().clone();
        let before = sent().len();
        assert_eq!(
            member.batch_all(BatchStep::Start),
            1,
            "the group opens a window"
        );
        put(&member, "demo/group/a", b"batched-first");
        put(&member, "demo/group/b", b"batched-second");
        assert_eq!(sent().len(), before, "the window holds both");

        assert_eq!(member.batch_all(BatchStep::Flush), 1);
        let flushed = sent();
        assert_eq!(flushed.len(), before + 1, "one datagram for both");
        let frame = flushed.last().expect("the window's frame");
        assert!(carries(frame, b"batched-first") && frame.ends_with(b"batched-second"));

        put(&member, "demo/group/c", b"batched-third");
        assert_eq!(sent().len(), before + 1, "the window is still open");
        member
            .publish_on_wire_all(
                "demo/group/d",
                &WireKey::literal(),
                b"express",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_express(true),
            )
            .expect("a put the group carries");
        let expressed = sent();
        assert_eq!(
            expressed.len(),
            before + 2,
            "the express put takes the window's frame with it"
        );
        let frame = expressed.last().expect("the express frame");
        assert!(carries(frame, b"batched-third") && frame.ends_with(b"express"));

        put(&member, "demo/group/e", b"batched-fourth");
        assert_eq!(sent().len(), before + 2, "held again");
        assert_eq!(member.batch_all(BatchStep::Stop), 1);
        let stopped = sent();
        assert_eq!(stopped.len(), before + 3, "the stop writes what is left");
        assert!(stopped
            .last()
            .is_some_and(|datagram| datagram.ends_with(b"batched-fourth")));

        put(&member, "demo/group/f", b"unbatched");
        let after = sent();
        assert_eq!(
            after.len(),
            before + 4,
            "a closed window holds nothing back"
        );
        assert!(after
            .last()
            .is_some_and(|datagram| datagram.ends_with(b"unbatched")));
        let here = std::thread::current().id();
        assert!(
            stack.threads.lock().unwrap()[before..]
                .iter()
                .all(|thread| *thread == here),
            "every write the calling thread's"
        );
        SessionDrive::close(&*member);
    }

    /// A batch window around a put on a session whose one transport is a group, as a pico program
    /// opens and closes one around each put: the doors' ask of a transport and the window's start
    /// and stop take the session's lock not once, and the put takes it once, its datagram written
    /// at the stop; in the one-lock form, whose every place the session's lock keeps, the start
    /// and the stop each take it for the faces and again for the group's row. CONTROL: the datagram. Turned red by an ask that
    /// takes the session for a transport its groups hold for its life
    /// (`Session::has_transport` through `live`), or a step that takes it to read faces none
    /// of which is up (`Session::batch_all`), or a stop that takes it to learn the group owes no
    /// link a wait (`Session::batch_written`).
    #[test]
    fn a_batch_window_around_a_put_on_the_group_takes_the_session_for_the_put_alone() {
        use std::sync::atomic::Ordering::SeqCst;
        let (member, stack, _transport) = open_alone(host::Clock, 5_000);
        let base = stack.sent.lock().unwrap().len();
        let takes = member.takes.core.load(SeqCst);
        member.takes.live_sites.lock().clear();
        member.takes.track_sites.store(true, SeqCst);
        assert!(
            wz_capi_port::SessionApi::has_transport(&*member),
            "its group is its transport"
        );
        assert_eq!(
            member.batch_all(BatchStep::Start),
            1,
            "the group opens a window"
        );
        put(&member, "demo/group/window", b"one");
        assert_eq!(stack.sent.lock().unwrap().len(), base, "held in the window");
        assert_eq!(member.batch_all(BatchStep::Stop), 1);
        assert!(
            stack
                .sent
                .lock()
                .unwrap()
                .get(base)
                .is_some_and(|datagram| datagram.ends_with(b"one")),
            "CONTROL: written at the stop"
        );
        let doors = if cfg!(wz_one_lock) { 4 } else { 0 };
        member.takes.track_sites.store(false, SeqCst);
        let sites = std::mem::take(&mut *member.takes.live_sites.lock());
        assert_eq!(
            member.takes.core.load(SeqCst) - takes,
            1 + doors,
            "the put's one take, and the doors' only where the session's lock keeps the row: {sites:?}"
        );
        SessionDrive::close(&*member);
        assert!(
            !wz_capi_port::SessionApi::has_transport(&*member),
            "a closed session holds none"
        );
    }

    /// Puts of one size inside a batch window leave as full frames, as zenoh-pico's overflow sends
    /// its batch: each frame is written by the putting thread in the put it has no room for, before
    /// that put returns, with one take of the session a put and no read; a put that finds room
    /// writes nothing. N puts are N over what a frame of the group's datagram holds, rounded up,
    /// datagrams, where each put alone was a datagram of its own.
    #[test]
    fn inside_a_batch_window_puts_on_the_group_leave_one_datagram_a_full_frame() {
        let (member, stack, _transport) = open_alone(host::Clock, 5_000);
        let sent = || stack.sent.lock().unwrap().clone();
        let payload = |at: usize| format!("{at:08}").into_bytes();
        let key = "demo/group/thr";
        let budget = usize::from(profile().batch_size.min(UDP_GROUP_DATAGRAM));
        assert_eq!(
            member.batch_all(BatchStep::Start),
            1,
            "the group opens a window"
        );

        // The bytes one put adds to a frame, and the frame's head: a frame of one and one of two.
        let base = sent().len();
        put(&member, key, &payload(0));
        assert_eq!(member.batch_all(BatchStep::Flush), 1);
        put(&member, key, &payload(1));
        put(&member, key, &payload(2));
        assert_eq!(member.batch_all(BatchStep::Flush), 1);
        let calibration = sent();
        assert_eq!(calibration.len(), base + 2);
        let (one, two) = (calibration[base].len(), calibration[base + 1].len());
        let each = two - one;
        let head = one - each;
        let fits = (budget - head) / each;
        assert!(
            fits > 1,
            "a frame of the group's batch holds several such puts"
        );

        let base = sent().len();
        let takes = member.takes.core.load(Ordering::SeqCst);
        let puts = 2 * fits + 3;
        for at in 0..puts {
            put(&member, key, &payload(at));
            assert_eq!(sent().len() - base, at / fits, "written by put {at}");
        }
        assert_eq!(
            member.takes.core.load(Ordering::SeqCst) - takes,
            puts,
            "one take of the session a put"
        );
        assert_eq!(member.batch_all(BatchStep::Stop), 1);
        let frames = sent().split_off(base);
        assert_eq!(frames.len(), puts.div_ceil(fits));
        for (at, frame) in frames.iter().enumerate() {
            let first = at * fits;
            let last = (first + fits).min(puts) - 1;
            assert_eq!(frame.len(), head + (last + 1 - first) * each, "frame {at}");
            assert!(carries(frame, &payload(first)) && frame.ends_with(&payload(last)));
        }
        assert!(
            head + (fits + 1) * each > budget,
            "a full frame has no room for one more"
        );
        let here = std::thread::current().id();
        assert!(
            stack.threads.lock().unwrap()[base..]
                .iter()
                .all(|thread| *thread == here),
            "every write the putting thread's"
        );

        // CONTROL: with the window closed each put is a datagram of its own.
        let base = sent().len();
        for at in 0..3 {
            put(&member, key, &payload(at));
        }
        assert_eq!(sent().len() - base, 3);
        SessionDrive::close(&*member);
    }
}

/// What a member sends is read where its datagram lies, record by record, as a link's frames are:
/// a beacon and a frame in one datagram both reach the session, a member's declarations are kept
/// apart from another member's of the same id, and a datagram whose walk the host stopped is read
/// on from where it stopped.
mod in_place {
    use std::sync::Arc;

    use wz_capi_port::{FilterPlane, SessionDrive, WireKey};
    use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_push};
    use wz_session_core::handshake_encode::encode_multicast_close_into_slice;
    use wz_session_core::locality::Locality;
    use wz_session_core::push_build::build_push_literal;
    use wz_session_core_test_support as fx;

    use super::{member_config, open_member, subscribe, until, Network, GROUP};
    use crate::tests::group_wire::{beacon, hand_in, params};

    /// One reliable frame numbered `sn` whose records are a Put of `b"x"` on each of `keys`, in
    /// order: the first record's frame with the records of the others behind it. A frame numbered
    /// below 128 with no extension has a head of two bytes, which is what is taken off the others.
    fn frame_of_puts(sn: u64, keys: &[&str]) -> Vec<u8> {
        assert!(sn < 128, "a head of two bytes");
        let mut frame = Vec::new();
        for (at, key) in keys.iter().enumerate() {
            let one =
                encode_frame_with_push(sn, build_push_literal(key, b"x").expect("a put"), true);
            frame.extend_from_slice(if at == 0 { &one } else { &one[2..] });
        }
        frame
    }

    /// Two members that number their subscribers alike reach the session as two: each one's
    /// declaration, read where its datagram lies behind the member's beacon, opens its own filter,
    /// the second does not take the first's place, and the first's departure retracts its own
    /// declaration and nothing else.
    #[test]
    fn two_members_declarations_of_one_id_read_in_place_stay_apart() {
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        SessionDrive::start_read_task(&*session).expect("the read task starts");
        let filter = |key: &str| {
            session
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id
        };
        let (on_a, on_b) = (filter("demo/scoped/a"), filter("demo/scoped/b"));
        assert!(
            session.write_filter_active(on_a) && session.write_filter_active(on_b),
            "CONTROL: no member holds a subscriber yet"
        );

        for (member, key) in [(9u8, "demo/scoped/a"), (8, "demo/scoped/b")] {
            let mut datagram = beacon(member);
            datagram.extend_from_slice(&encode_frame_with_declare(
                0,
                fx::stamped(fx::declare(fx::decl_subscriber(2, 0, Some(key)))),
                true,
            ));
            hand_in(&network, 1, member, &datagram);
        }
        until("each member's subscriber to open its filter", || {
            !session.write_filter_active(on_a) && !session.write_filter_active(on_b)
        });

        let mut close = [0u8; 8];
        let len = encode_multicast_close_into_slice(&mut close).expect("a close");
        hand_in(&network, 1, 9, &close[..len]);
        until("the leaving member's subscriber to be retracted", || {
            session.write_filter_active(on_a)
        });
        assert!(
            !session.write_filter_active(on_b),
            "the member that stayed keeps its subscriber of the same id"
        );
        SessionDrive::close(&*session);
    }

    /// A frame of several samples behind a member's beacon is delivered whole, in order and once
    /// each, however many of its records the delivery lane takes at a time.
    #[test]
    fn a_frame_of_several_samples_from_a_member_is_delivered_whole_and_in_order() {
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        SessionDrive::start_read_task(&*session).expect("the read task starts");
        let heard = subscribe(&session, "demo/kept/**");
        let keys = ["demo/kept/a", "demo/kept/b", "demo/kept/c"];
        let mut datagram = beacon(7);
        datagram.extend_from_slice(&frame_of_puts(0, &keys));
        hand_in(&network, 1, 7, &datagram);
        until("the three samples", || heard.lock().unwrap().len() >= 3);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(
            heard.lock().unwrap().len(),
            3,
            "each sample once: a datagram read on is not read again from its start"
        );
        SessionDrive::close(&*session);
    }

    /// A compressing group's batches cross between this engine and the session core's other form
    /// of a group, whose every frame leaves over a link that wraps it (`transport_tx::GroupTx`) and
    /// whose loop reads with `dispatch_multicast_inbound_reassembling`, as the engine over tokio
    /// runs one. What a member here wrote, its beacons and a put, read by that walk admits the
    /// member and hands the put; a beacon and a frame as that form writes them, the frame in a
    /// batch of its own, reach a subscriber here. The CONTROLs are that walk as a plain group's
    /// member, which finds no put in what the member wrote, and the same frame bare, which a
    /// member here drops. Turned red by a send place that wraps its batch otherwise than
    /// `compress_batch` does (`SendPlace::offer_batch`), or a walk that reads a compressing
    /// group's datagram as it lies (`unwrap_batch`).
    #[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
    #[test]
    fn a_compressing_groups_batches_cross_between_this_engine_and_the_link_form() {
        use core::net::SocketAddr;
        use wz_session_core::compression::{compress_batch, BATCH_HEADER_COMPRESSION};
        use wz_session_core::driver_loop::IterationEvent;
        use wz_session_core::judged::{DataArm, JudgedFacts, JudgedKey, JudgedKind};
        use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher};
        use wz_session_core::multicast_join::encode_join;
        use wz_session_core::multicast_params::MulticastParams;
        use wz_session_core::multicast_rx::{
            dispatch_multicast_inbound_reassembling, GroupDatagram,
        };
        use wz_session_core::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};
        use wz_session_core::sn::{mask_from_res, MulticastTxConduits};

        use super::{put_beside_the_reads, until_members_know_each_other};

        /// The puts the link form's walk is handed out of `written`, every datagram one member
        /// sent, as a member of a group that compresses or of one that does not, and how many
        /// members it admitted.
        fn read_by_the_link_form(
            written: &[Vec<u8>],
            compression: bool,
        ) -> (usize, Vec<(String, usize)>) {
            let local = MulticastParams {
                compression,
                ..params(3)
            };
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            assert!(dispatcher.create().open());
            assert!(!dispatcher.notify_link_ready().release());
            let mut reasm: ReassemblyDispatcher<4, 4096> =
                ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
            let mut puts = Vec::new();
            for datagram in written {
                dispatch_multicast_inbound_reassembling(
                    &mut dispatcher,
                    &mut reasm,
                    &local,
                    GroupDatagram {
                        bytes: datagram.as_slice(),
                        src: SocketAddr::from(([192, 0, 2, 1], 7447)),
                        now_ms: 1_000,
                    },
                    &mut |event| {
                        if let IterationEvent::InPlace(record) = event {
                            let facts = JudgedFacts::of_record(&record);
                            if let (
                                JudgedKind::Push(DataArm::Put),
                                Some(JudgedKey::Wire {
                                    suffix: Some(key), ..
                                }),
                            ) = (facts.kind(), facts.key())
                            {
                                puts.push((key.to_owned(), facts.payload_len()));
                            }
                        }
                    },
                    &(),
                );
            }
            (dispatcher.active_peers(), puts)
        }

        let network = Arc::new(Network::default());
        let config = |member| {
            let mut config = member_config(member, GROUP);
            for group in &mut config.groups {
                group.profile.compression = true;
            }
            config
        };
        let first = open_member(&network, 1, config(1)).expect("the first joins");
        let second = open_member(&network, 2, config(2)).expect("the second joins");
        SessionDrive::start_read_task(&*first).expect("the first's read task starts");
        SessionDrive::start_read_task(&*second).expect("the second's read task starts");
        until_members_know_each_other(&first, &second);
        let heard = subscribe(&second, "demo/crossed/**");

        let out = b"from the send place, ".repeat(24);
        put_beside_the_reads(&first, "demo/crossed/out", &out);
        until("the second member to hear the put", || {
            heard.lock().unwrap().contains(&out)
        });
        let written: Vec<Vec<u8>> = network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(member, _)| *member == 1)
            .map(|(_, datagram)| datagram.clone())
            .collect();
        assert!(
            written.iter().any(|datagram| {
                datagram
                    .first()
                    .is_some_and(|header| header & BATCH_HEADER_COMPRESSION != 0)
            }),
            "CONTROL: one of the first's batches is one lz4 shortened"
        );
        let (members, puts) = read_by_the_link_form(&written, true);
        assert_eq!(members, 1, "the link form admits the first from its beacon");
        assert!(
            puts.contains(&("demo/crossed/out".to_owned(), out.len())),
            "and is handed its put: {puts:?}"
        );
        let (_, puts) = read_by_the_link_form(&written, false);
        assert!(
            puts.is_empty(),
            "CONTROL: read as a plain group's, they hold no put: {puts:?}"
        );

        let squeezing = MulticastParams {
            compression: true,
            ..params(9)
        };
        hand_in(
            &network,
            2,
            9,
            &encode_join(
                &squeezing,
                &MulticastTxConduits::new(mask_from_res(squeezing.seq_num_res)),
            ),
        );
        let frame_of = |payload: &[u8]| {
            encode_frame_with_push(
                0,
                build_push_literal("demo/crossed/in", payload).expect("a put"),
                true,
            )
        };
        // Both frames are numbered 0: had the bare one been read, the batch behind it would be
        // a number the member already took, and dropped.
        let (bare, inbound) = (
            b"a frame with no batch around it, ".repeat(16),
            b"from the link, ".repeat(32),
        );
        hand_in(&network, 2, 9, &frame_of(&bare));
        let batch = compress_batch(&frame_of(&inbound));
        assert_ne!(
            batch[0] & BATCH_HEADER_COMPRESSION,
            0,
            "CONTROL: lz4 shortens this frame"
        );
        hand_in(&network, 2, 9, &batch);
        until("the second member to hear the link form's put", || {
            heard.lock().unwrap().contains(&inbound)
        });
        assert!(
            !heard.lock().unwrap().contains(&bare),
            "CONTROL: a frame with no batch around it is dropped"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }

    /// A burst of a member's datagrams is read by one read, in one step of the group's session
    /// that reads up to the deploy's bound of them, and the links are moved once at most for it,
    /// as one receive of a link's is read: a step of a group moves no face's link, and the read
    /// looks at the faces' lives once, which moves a link only where one is due or brought
    /// something. Turned red by a read that leaves the datagrams after the first to the next read
    /// (a bound of one handed to the group's step in `Session::group_step`), or by one that
    /// moves the links once a datagram.
    #[test]
    fn a_burst_of_a_members_datagrams_moves_the_links_once() {
        const FRAMES: u64 = 8;
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let heard = subscribe(&session, "demo/burst/**");
        // The member is admitted, and the session's group running, before the burst.
        let mut first = beacon(7);
        first.extend_from_slice(&frame_of_puts(0, &["demo/burst/0"]));
        hand_in(&network, 1, 7, &first);
        for _ in 0..200 {
            if !heard.lock().unwrap().is_empty() {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1,
            "CONTROL: the member's first put"
        );
        for sn in 1..=FRAMES {
            hand_in(
                &network,
                1,
                7,
                &frame_of_puts(sn, &[&format!("demo/burst/{sn}")]),
            );
        }
        let polls = session.link_polls();
        SessionDrive::read(&*session, false).expect("the session reads");
        assert_eq!(
            heard.lock().unwrap().len(),
            1 + FRAMES as usize,
            "every datagram of the burst, by the one read"
        );
        assert!(
            session.link_polls() - polls <= 1,
            "one move of the links at most for the burst"
        );
        SessionDrive::close(&*session);
    }

    /// A read of a member that dials nothing steps the group's row where its walk reaches it, and
    /// looks at no face: the dial role's rests and its life's entry does not come, the session's
    /// bookkeeping being the session's own entry, served at the pass's end. The group is stepped at
    /// the reading of the look before its step, its row's own, as a face's pump is stepped at its
    /// look's (`Session::row_step`). Each frame handed in is delivered by the read after it.
    /// CONTROL: the member's first put. Turned red by a read that looks at the resting face for
    /// the bookkeeping.
    #[test]
    fn a_read_steps_the_groups_row_in_its_walk_at_the_reading_of_the_look_before_it() {
        use std::sync::atomic::Ordering::SeqCst;
        const FRAMES: u64 = 4;
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let heard = subscribe(&session, "demo/walked/**");
        let mut first = beacon(7);
        first.extend_from_slice(&frame_of_puts(0, &["demo/walked/0"]));
        hand_in(&network, 1, 7, &first);
        for _ in 0..200 {
            if !heard.lock().unwrap().is_empty() {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1,
            "CONTROL: the member's first put"
        );
        let turns = session.takes.face_turns.load(SeqCst);
        for sn in 1..=FRAMES {
            hand_in(
                &network,
                1,
                7,
                &frame_of_puts(sn, &[&format!("demo/walked/{sn}")]),
            );
            SessionDrive::read(&*session, false).expect("the session reads");
            assert_eq!(
                heard.lock().unwrap().len(),
                1 + sn as usize,
                "frame {sn} delivered by the read after it"
            );
        }
        assert_eq!(
            session.takes.face_turns.load(SeqCst) - turns,
            0,
            "no look at the resting face for the session's bookkeeping"
        );
        SessionDrive::close(&*session);
    }

    /// A group's row is turned by the one turn of every row (`Session::row_turn`)
    /// where the read's walk of the rows reaches it, whether groups lie beside links or the
    /// session's transport is its group: each read of a member that dials nothing turns the
    /// group's row once and no face's, the dial role's resting and the session's bookkeeping being its own entry's, the
    /// two counted apart. CONTROL: every frame's sample is delivered (`over_member_samples`).
    /// Turned red by a turn of the group's row by a body of its own, which the one turn's count
    /// does not see (`Takes::group_row_turns` at none), or by a turn that counts a group's row as
    /// a face's (`Takes::face_turns` moved).
    #[test]
    fn every_row_a_read_walks_is_turned_by_the_one_row_turn() {
        use std::sync::atomic::Ordering::SeqCst;
        assert_eq!(
            over_member_samples(|takes| takes.group_row_turns.load(SeqCst)),
            4,
            "the group's row turned once a read, by the one turn of a row"
        );
        assert_eq!(
            over_member_samples(|takes| takes.face_turns.load(SeqCst)),
            0,
            "no face's row turned, the group's not counted as a face's"
        );
    }

    /// A group's reads are walked by the walk every face's reads are walked by (`FaceRead::walk`,
    /// through `StepReads`): each of a member's datagrams a read reads is a unit that walk took.
    /// CONTROL: every frame's sample is delivered (`over_member_samples`). Turned red by a group's
    /// step that reads its datagrams by a loop of its own (`GroupStep::step` called from
    /// `GroupPlace::step`), which the walk's count does not see (`Takes::group_walk_units` at none).
    #[test]
    fn a_groups_reads_are_walked_by_the_faces_walk() {
        use std::sync::atomic::Ordering::SeqCst;
        assert_eq!(
            over_member_samples(|takes| takes.group_walk_units.load(SeqCst)),
            4,
            "each read's one datagram a unit of the face's walk"
        );
    }

    /// A read of a session whose transport is its group takes a burst of a member's datagrams in
    /// one pass of the pump, the read every session's is: each datagram is a unit of the group's
    /// walk, the session's own bookkeeping is served once for the read and not once a datagram,
    /// one wait is gathered, the group's row is turned once, and the walk meets two rows at most,
    /// the dial role's place and the group's (`GROUP_PLACE`). CONTROL: every frame's sample is
    /// delivered, by the one read. Turned red by a read that passes the rows again for each
    /// datagram (`Takes::pass_gathers` past one), a walk past the two places
    /// (`Takes::face_passes`), or a read that serves the session once a datagram.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    #[test]
    fn a_group_sessions_read_takes_a_burst_in_one_pass_of_two_rows() {
        use std::sync::atomic::Ordering::SeqCst;
        const FRAMES: u64 = 4;
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let heard = subscribe(&session, "demo/carried/**");
        let mut first = beacon(7);
        first.extend_from_slice(&frame_of_puts(0, &["demo/carried/0"]));
        hand_in(&network, 1, 7, &first);
        for _ in 0..200 {
            if !heard.lock().unwrap().is_empty() {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1,
            "CONTROL: the member's first put"
        );
        for sn in 1..=FRAMES {
            hand_in(
                &network,
                1,
                7,
                &frame_of_puts(sn, &[&format!("demo/carried/{sn}")]),
            );
        }
        let takes = &session.takes;
        let (units, gathers, passes, turns, services) = (
            takes.group_walk_units.load(SeqCst),
            takes.pass_gathers.load(SeqCst),
            takes.face_passes.load(SeqCst),
            takes.group_row_turns.load(SeqCst),
            session.services(),
        );
        SessionDrive::read(&*session, false).expect("the session reads");
        assert_eq!(
            heard.lock().unwrap().len(),
            1 + FRAMES as usize,
            "CONTROL: every frame's sample, by the one read"
        );
        assert_eq!(
            takes.group_walk_units.load(SeqCst) - units,
            FRAMES as usize,
            "each datagram a unit of the group's walk"
        );
        assert!(
            session.services() - services <= 1,
            "the session's bookkeeping served once for the read at most"
        );
        assert_eq!(
            takes.pass_gathers.load(SeqCst) - gathers,
            1,
            "one wait gathered for the read"
        );
        assert_eq!(
            takes.group_row_turns.load(SeqCst) - turns,
            1,
            "the group's row turned once"
        );
        let walked = takes.face_passes.load(SeqCst) - passes;
        assert!(
            walked <= 2,
            "the walk meets the group's place and at most the dial role's: {walked}"
        );
        SessionDrive::close(&*session);
    }

    /// A read that does not wait in the group's receive steps the group by the run of no wait
    /// (`GroupStep::waits_until` with no time to wait), whose outcome is the step of a burst: the one
    /// read takes every datagram the group holds, up to the pump's bound, each a unit of the walk,
    /// and waits in the group's receive for none. CONTROL: every frame's sample, by the one read.
    /// Turned red by a run of no wait that waits (`Takes::group_run_waits` moved), that reads
    /// one datagram of the burst, or that reads none.
    #[test]
    fn a_read_that_does_not_wait_takes_the_groups_burst_by_a_run_of_no_wait() {
        use std::sync::atomic::Ordering::SeqCst;
        const FRAMES: u64 = 4;
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let heard = subscribe(&session, "demo/no-wait/**");
        let mut first = beacon(7);
        first.extend_from_slice(&frame_of_puts(0, &["demo/no-wait/0"]));
        hand_in(&network, 1, 7, &first);
        for _ in 0..200 {
            if !heard.lock().unwrap().is_empty() {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1,
            "CONTROL: the member's first put"
        );
        for sn in 1..=FRAMES {
            hand_in(
                &network,
                1,
                7,
                &frame_of_puts(sn, &[&format!("demo/no-wait/{sn}")]),
            );
        }
        let takes = &session.takes;
        let (units, waits) = (
            takes.group_walk_units.load(SeqCst),
            takes.group_run_waits.load(SeqCst),
        );
        SessionDrive::read(&*session, false).expect("the session reads");
        assert_eq!(
            heard.lock().unwrap().len(),
            1 + FRAMES as usize,
            "CONTROL: every frame's sample, by the one read"
        );
        assert_eq!(
            takes.group_walk_units.load(SeqCst) - units,
            FRAMES as usize,
            "the burst read by the one run, each datagram a unit of its walk"
        );
        assert_eq!(
            takes.group_run_waits.load(SeqCst),
            waits,
            "a run of no wait waits in the group's receive for nothing"
        );
        SessionDrive::close(&*session);
    }

    /// A member's datagrams of one sample each, `FRAMES` of them after the member's first, read by
    /// the program's reads: the change `count` reads off the session's counts across them. CONTROL:
    /// every frame's sample is delivered.
    fn over_member_samples(count: fn(&crate::engine::Takes) -> usize) -> usize {
        const FRAMES: u64 = 4;
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let heard = subscribe(&session, "demo/held/**");
        let mut first = beacon(7);
        first.extend_from_slice(&frame_of_puts(0, &["demo/held/0"]));
        hand_in(&network, 1, 7, &first);
        for _ in 0..200 {
            if !heard.lock().unwrap().is_empty() {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1,
            "CONTROL: the member's first put"
        );
        let before = count(&session.takes);
        for sn in 1..=FRAMES {
            hand_in(
                &network,
                1,
                7,
                &frame_of_puts(sn, &[&format!("demo/held/{sn}")]),
            );
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1 + FRAMES as usize,
            "CONTROL: every frame's sample"
        );
        let moved = count(&session.takes) - before;
        SessionDrive::close(&*session);
        moved
    }

    /// The member a group's walk names ahead of each datagram's records is handed with the lock the
    /// group's step is made under held across it: a stream of samples from one member lets that
    /// lock go for no event. Turned red by a step that lets its lock go and takes it again around
    /// an event no plane reads (`DirectSink::hand` without its `passed_over` return), one release
    /// and one take of the session's lock a datagram.
    #[test]
    fn a_members_datagrams_let_the_steps_lock_go_for_no_event() {
        assert_eq!(
            over_member_samples(|takes| takes
                .group_events_let_go
                .load(std::sync::atomic::Ordering::SeqCst)),
            0,
            "no event of a sample's datagram let the step's lock go"
        );
    }

    /// A member's Push is handed under the hold the group's step is made under, which its hand
    /// lets go of before the subscriber's callback: no sample lets the step's lock go and takes
    /// the session again for its own hand. Turned red by a Push handed as every other record is
    /// (`DirectSink::record_under_hold` handing none), one release and one take a sample.
    #[test]
    fn a_members_push_is_handed_under_the_steps_hold() {
        assert_eq!(
            over_member_samples(|takes| takes
                .group_records_let_go
                .load(std::sync::atomic::Ordering::SeqCst)),
            0,
            "no sample let the step's lock go for its hand"
        );
    }

    /// A run of waits in a group's receive takes the session's lock once a datagram it reads, and
    /// once for the step's end: the walk of a datagram takes it, the datagram's Push lets it go
    /// for its callback, and the next wait holds nothing. CONTROL: every frame's sample, each by a
    /// unit of the run's walks. Turned red by a step that takes the lock again after a record or a
    /// wait for nothing that reads under it (`DirectSink::record`, `GroupHand::waiting`),
    /// two takes a datagram.
    #[test]
    fn a_run_of_waits_takes_the_sessions_lock_once_a_datagram() {
        use std::sync::atomic::Ordering::SeqCst;
        const FRAMES: u64 = 4;
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let heard = subscribe(&session, "demo/waited/**");
        let mut first = beacon(7);
        first.extend_from_slice(&frame_of_puts(0, &["demo/waited/0"]));
        hand_in(&network, 1, 7, &first);
        for _ in 0..200 {
            if !heard.lock().unwrap().is_empty() {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1,
            "CONTROL: the member's first put"
        );
        let takes = &session.takes;
        let (units, retakes) = (
            takes.group_walk_units.load(SeqCst),
            takes.group_retakes.load(SeqCst),
        );
        let frames: Arc<std::sync::Mutex<Vec<Vec<u8>>>> = Arc::new(std::sync::Mutex::new(
            (1..=FRAMES)
                .rev()
                .map(|sn| frame_of_puts(sn, &[&format!("demo/waited/{sn}")]))
                .collect(),
        ));
        // A run ends early where a timer of the session's fell due meanwhile, and another goes on.
        let mut runs = 0;
        while !frames.lock().unwrap().is_empty() {
            let (network, frames) = (network.clone(), frames.clone());
            session
                .reading_a_group_run(move || {
                    let Some(frame) = frames.lock().unwrap().pop() else {
                        return false;
                    };
                    hand_in(&network, 1, 7, &frame);
                    true
                })
                .expect("the member's group holds its session and no read holds its slot");
            runs += 1;
        }
        assert_eq!(
            heard.lock().unwrap().len(),
            1 + FRAMES as usize,
            "CONTROL: every frame's sample"
        );
        assert_eq!(
            takes.group_walk_units.load(SeqCst) - units,
            FRAMES as usize,
            "CONTROL: each datagram a unit of the runs' walks"
        );
        assert_eq!(
            takes.group_retakes.load(SeqCst) - retakes,
            FRAMES as usize + runs,
            "one take a datagram and one for each step's end"
        );
        SessionDrive::close(&*session);
    }

    /// A member's declaration is handed under the hold the group's step is made under, which the
    /// Declare's arm takes over and lets go of before it calls out (`DirectSink::take_session`):
    /// the record takes the session's lock no time of its own. CONTROL: the declaration reached
    /// the session, whose write filter on its key it shuts. Turned red by a step that lets its hold
    /// go around the record for the arm to take the session itself, one release and one take a
    /// record.
    #[test]
    fn a_members_declaration_is_handed_under_the_steps_hold() {
        use std::sync::atomic::Ordering::SeqCst;
        use wz_session_core::driver_loop::RecordKind;

        const KEY: &str = "demo/held-declare/a";
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let filter = session
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        assert!(
            session.write_filter_active(filter),
            "CONTROL: no member holds a subscriber yet"
        );
        let takes = &session.takes;
        let declares = takes.record_hands[RecordKind::Declare as usize].load(SeqCst);
        let mut datagram = beacon(7);
        datagram.extend_from_slice(&encode_frame_with_declare(
            0,
            fx::stamped(fx::declare(fx::decl_subscriber(2, 0, Some(KEY)))),
            true,
        ));
        hand_in(&network, 1, 7, &datagram);
        for _ in 0..200 {
            if !session.write_filter_active(filter) {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert!(
            !session.write_filter_active(filter),
            "CONTROL: the member's subscriber shut the filter"
        );
        assert!(
            takes.record_hands[RecordKind::Declare as usize].load(SeqCst) > declares,
            "CONTROL: the declaration was handed"
        );
        assert_eq!(
            takes.record_holds[RecordKind::Declare as usize].load(SeqCst),
            0,
            "a member's declaration took the session's lock of its own"
        );
        SessionDrive::close(&*session);
    }

    /// A JOIN asked of a session no read is under way on leaves inside the call, through the group's
    /// row's send place, with no read: no face and no group's row is turned for it. CONTROL: the
    /// open's first turn of the row sent the first JOIN. Turned red by a call that leaves the JOIN
    /// to a read (`Session::send_join_on_groups` asking the session's next step), or that reads to
    /// send it.
    #[test]
    fn a_join_asked_with_no_read_under_way_leaves_inside_the_call_by_the_rows_place() {
        use std::sync::atomic::Ordering::SeqCst;
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
        let member = open_member(&network, 1, config).expect("the member joins");
        assert_eq!(
            network.beacons_of(1),
            1,
            "CONTROL: the open's first turn of the group's row"
        );
        let turns = member.takes.face_turns.load(SeqCst);
        let group_turns = member.takes.group_row_turns.load(SeqCst);
        assert_eq!(
            member.send_join_on_groups(),
            Ok(1),
            "the one group is asked"
        );
        assert_eq!(network.beacons_of(1), 2, "the JOIN left inside the call");
        assert_eq!(
            (
                member.takes.face_turns.load(SeqCst) - turns,
                member.takes.group_row_turns.load(SeqCst) - group_turns
            ),
            (0, 0),
            "by no read: no face and no group's row was turned"
        );
        SessionDrive::close(&*member);
    }

    /// A group joined at the open has its session opened by its join and its first JOIN sent by the
    /// open's one turn of the group's row, which looks at the row once before its step and once
    /// after it. CONTROL: the stack was asked to join once. Turned red by a join that leaves its
    /// session unopened (`DirectIo::open_join` not asked by the look that joined), whose first JOIN then
    /// waits for a read, by a look made again for the opening (`join_answered`), or by an open that
    /// turns a row more than once.
    #[test]
    fn a_group_joined_at_the_open_is_built_and_stepped_by_one_turn_of_its_row() {
        use std::sync::atomic::Ordering::SeqCst;
        let network = Arc::new(Network::default());
        let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        assert_eq!(
            network.joins_of(1),
            1,
            "CONTROL: the stack was asked to join once"
        );
        assert_eq!(
            member.takes.group_row_turns.load(SeqCst),
            1,
            "the open turned the group's row once"
        );
        assert_eq!(
            network.beacons_of(1),
            1,
            "and that turn built the join's session, which sent its first JOIN"
        );
        assert_eq!(
            member.takes.group_looks.load(SeqCst),
            2,
            "the turn looked at the row before its step and after it"
        );
        SessionDrive::close(&*member);
    }

    /// A member whose group link is lost has its group joined again as a link lost is dialled
    /// again: the turn of the group's row that steps the lost session reads its end, joins the
    /// group again, opens the new join's session in the row and steps it, whose first step sends
    /// its JOIN, all by one read. CONTROL: the stack is asked to join once by the open, and the read
    /// after finds nothing lost. Turned red by a turn that leaves the join again to a pass over the
    /// groups after the walk (the life's look out of the row's, `Session::look`), or one that
    /// does not turn the row again for the join it opened (`Session::group_turn`): the read then
    /// sends no JOIN.
    #[test]
    fn a_lost_group_is_joined_again_and_stepped_by_the_turn_that_reads_its_end() {
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
        let member = open_member(&network, 1, config).expect("the member joins");
        assert_eq!(network.joins_of(1), 1, "CONTROL: joined once by the open");
        let beacons = network.beacons_of(1);
        network.cut(1);
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!(network.joins_of(1), 2, "the turn joins again");
        assert_eq!(
            network.beacons_of(1) - beacons,
            1,
            "and steps the new join's session, which sends its first JOIN"
        );
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!(network.joins_of(1), 2, "CONTROL: nothing is lost after");
        SessionDrive::close(&*member);
    }

    /// A read a callback of a group's record makes reads nothing, though the read under way holds
    /// no face's slot while it steps the group: it holds the slot of the group's row across the
    /// row's records, and a read tries every row it reaches before it waits, the groups' among
    /// them. So no face is turned inside a call, no call runs inside another, the session answers
    /// open, and each record is handed out once, in order. Turned red by a read whose entry tries
    /// the faces' rows alone (`PumpRows::read_rows` without the groups'): the callback's read
    /// then turns the dial role's face inside the call.
    #[test]
    fn a_read_from_a_callback_of_a_groups_record_turns_no_face() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::atomic::Ordering::SeqCst;
        use std::sync::Mutex;

        use wz_capi_port::SubscriberSink;
        use wz_session_core::sink::SampleRef;

        const KEYS: [&str; 3] = ["demo/inner/a", "demo/inner/b", "demo/inner/c"];
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let got: Arc<Mutex<Vec<String>>> = Arc::default();
        let inner: Arc<Mutex<Vec<(bool, usize)>>> = Arc::default();
        let depth = Arc::new(AtomicUsize::new(0));
        let deepest = Arc::new(AtomicUsize::new(0));
        let hold = crate::EngineHold::downgrade(&session);
        session
            .declare_entity_on_wire(
                "demo/inner/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let got = Arc::clone(&got);
                    let inner = Arc::clone(&inner);
                    let depth = Arc::clone(&depth);
                    let deepest = Arc::clone(&deepest);
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let now = depth.fetch_add(1, SeqCst) + 1;
                        deepest.fetch_max(now, SeqCst);
                        got.lock().unwrap().push(sample.keyexpr.to_owned());
                        if let Some(engine) = hold.upgrade() {
                            let turns = engine.takes.face_turns.load(SeqCst);
                            let open = SessionDrive::read(&*engine, false).is_ok();
                            let turned = engine.takes.face_turns.load(SeqCst) - turns;
                            inner.lock().unwrap().push((open, turned));
                        }
                        depth.fetch_sub(1, SeqCst);
                    })
                }),
            )
            .expect("a session with ids left declares");
        let mut datagram = beacon(7);
        datagram.extend_from_slice(&frame_of_puts(0, &KEYS));
        hand_in(&network, 1, 7, &datagram);
        for _ in 0..200 {
            if got.lock().unwrap().len() >= KEYS.len() {
                break;
            }
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        for _ in 0..4 {
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        assert_eq!(deepest.load(SeqCst), 1, "a call ran inside another's read");
        assert_eq!(
            *inner.lock().unwrap(),
            [(true, 0); KEYS.len()],
            "each callback's read answered open and turned no face"
        );
        assert_eq!(
            *got.lock().unwrap(),
            KEYS.map(str::to_owned),
            "each record handed out once, in order"
        );
        SessionDrive::close(&*session);
    }

    /// A callback of a group's record keeps the hold of every link's transmit: the step hands no
    /// record after it and answers as one of the holding thread, and the steps after the let go hand
    /// the rest of the datagram, once each and in order. Turned red by a group's step that reads on
    /// past the call (`DirectSink::takes_another`), whose answers wait for its own thread's hold.
    #[cfg(wz_transmit_hold)]
    #[test]
    fn a_groups_record_whose_callback_keeps_the_hold_is_the_last_of_its_step() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

        use wz_capi_port::{StepRefused, SubscriberSink};
        use wz_session_core::sink::SampleRef;

        const KEYS: [&str; 3] = ["demo/kept/a", "demo/kept/b", "demo/kept/c"];
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        // The records handed, a digit each in the order they came: the place of its key, from 1.
        let handed = Arc::new(AtomicUsize::new(0));
        let (into, reach) = (Arc::clone(&handed), crate::EngineHold::downgrade(&session));
        session
            .declare_entity_on_wire(
                "demo/kept/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let place = KEYS.iter().position(|key| *key == sample.keyexpr);
                        let digit = place.expect("a key of the datagram") + 1;
                        into.store(into.load(SeqCst) * 10 + digit, SeqCst);
                        if digit == 1 {
                            let engine = reach.upgrade().expect("the session of its callback");
                            assert_eq!(SessionDrive::hold_transmit(&*engine, true, 0), Ok(()));
                        }
                    }),
                ),
            )
            .expect("a session with ids left declares");
        let mut datagram = beacon(7);
        datagram.extend_from_slice(&frame_of_puts(0, &KEYS));
        hand_in(&network, 1, 7, &datagram);
        let refused = (0..200).find_map(|_| SessionDrive::step_once(&*session, 0).err());
        assert_eq!(refused, Some(StepRefused::ReadUnderWay));
        assert_eq!(handed.load(SeqCst), 1, "no record after the call");
        assert_eq!(SessionDrive::hold_transmit(&*session, false, 0), Ok(()));
        for _ in 0..200 {
            if handed.load(SeqCst) >= 100 {
                break;
            }
            SessionDrive::step_once(&*session, 0).expect("the session steps");
        }
        assert_eq!(handed.load(SeqCst), 123, "each record once, in order");
        SessionDrive::close(&*session);
    }

    /// A member's datagrams of samples hand none of the face's tables out to a write: the member
    /// the walk names ahead of each datagram's records is read by no plane and is not dispatched,
    /// so a stream of samples leaves every answer read off the peers' declarations standing and
    /// owes the read no bookkeeping. Turned red by a sink that dispatches that name as a record
    /// (`DirectSink::event` without its `IterationEvent::MulticastSource` return), which counts a
    /// write of the face's tables once a datagram.
    #[test]
    fn a_members_samples_write_none_of_the_faces_tables() {
        const FRAMES: u64 = 8;
        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let heard = subscribe(&session, "demo/unwritten/**");
        let read_until = |count: usize| {
            for _ in 0..200 {
                if heard.lock().unwrap().len() >= count {
                    break;
                }
                SessionDrive::read(&*session, false).expect("the session reads");
            }
        };
        // The member is admitted, which writes its face's tables, before the samples are counted.
        let mut first = beacon(7);
        first.extend_from_slice(&frame_of_puts(0, &["demo/unwritten/0"]));
        hand_in(&network, 1, 7, &first);
        read_until(1);
        assert_eq!(
            heard.lock().unwrap().len(),
            1,
            "CONTROL: the member's first put"
        );
        let written = session.faces_written();
        for sn in 1..=FRAMES {
            hand_in(
                &network,
                1,
                7,
                &frame_of_puts(sn, &[&format!("demo/unwritten/{sn}")]),
            );
        }
        read_until(1 + FRAMES as usize);
        assert_eq!(
            heard.lock().unwrap().len(),
            1 + FRAMES as usize,
            "CONTROL: every datagram's sample"
        );
        assert_eq!(
            session.faces_written(),
            written,
            "a member's samples handed the face's tables out to a write"
        );
        SessionDrive::close(&*session);
    }

    /// What a member sends is counted with the session's transports (`transport-stats`): the
    /// datagram's bytes once, its two transport messages (the member's beacon and its frame) and
    /// each record of the frame once, whatever the walks its delivery took.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn what_a_member_sends_is_counted_in_the_sessions_transport_stats() {
        use wz_session_core::stats::{DirectionReport, StatMedium};

        let network = Arc::new(Network::default());
        let session = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        SessionDrive::start_read_task(&*session).expect("the read task starts");
        let heard = subscribe(&session, "demo/counted/**");
        assert_eq!(
            session.transport_stats().rx,
            DirectionReport::default(),
            "CONTROL: no member has sent anything"
        );
        let keys = ["demo/counted/a", "demo/counted/b", "demo/counted/c"];
        let mut datagram = beacon(7);
        datagram.extend_from_slice(&frame_of_puts(0, &keys));
        hand_in(&network, 1, 7, &datagram);
        until("the three samples", || heard.lock().unwrap().len() >= 3);
        until("the three records counted", || {
            session.transport_stats().rx.n_msgs_total() >= 3
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let rx = session.transport_stats().rx;
        assert_eq!(rx.bytes, datagram.len(), "the datagram's bytes, once");
        assert_eq!(rx.t_msgs, 2, "the beacon and the frame");
        assert_eq!(rx.n_msgs_on(StatMedium::Net), 3, "each put once");
        SessionDrive::close(&*session);
    }

    /// Below the engine: the group's receive over a datagram its transport keeps. A host with room
    /// for no other stops the walk before the next message, and with room for one record stops it
    /// before the next record; each walk goes on from where the last stopped, the frame admitted
    /// by its sequence number once, until the datagram is read whole. A build with the transport
    /// counters walks it lent too, and counts each transport message and each record once, against
    /// the member that sent it, however many walks it took.
    #[test]
    fn a_kept_group_datagram_is_read_on_from_where_the_host_stopped() {
        use core::net::SocketAddr;
        use wz_session_core::driver_loop::{EventSink, InPlaceRecord, IterationEvent};
        use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher, TableRef};
        use wz_session_core::multicast_rx::dispatch_multicast_inbound_kept;
        use wz_session_core::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};
        use wz_session_core::wire_const::T_MID_KEEP_ALIVE;
        use wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed;

        /// The keys of the Puts it was handed, how many more records it takes, and how many keys it
        /// held each time it was told a frame's records were handed.
        struct Host {
            keys: Vec<String>,
            room: usize,
            ended: Vec<usize>,
        }

        impl EventSink for Host {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn record(&mut self, record: InPlaceRecord<'_, '_>) {
                if let Some(push) = record.push() {
                    let (_, suffix, _) = id_suffix_and_space_viewed(&push.keyexpr.body);
                    self.keys.push(suffix.unwrap_or_default().to_owned());
                }
                self.room = self.room.saturating_sub(1);
            }

            fn takes_another(&mut self) -> bool {
                self.room > 0
            }

            fn end_records(&mut self) {
                self.ended.push(self.keys.len());
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        /// The transport messages it was told of, and the member each lent record came from.
        #[cfg(feature = "transport-stats")]
        #[derive(Default)]
        struct Counted {
            transport: core::cell::Cell<usize>,
            records: core::cell::RefCell<Vec<Vec<u8>>>,
        }

        #[cfg(feature = "transport-stats")]
        impl wz_session_core::multicast_stats::MulticastStatsRecorder for Counted {
            fn transport_message_received(&self) {
                self.transport.set(self.transport.get() + 1);
            }

            fn network_record_received(
                &self,
                zid: &[u8],
                _priority: wz_session_core::qos::Priority,
                _class: &wz_session_core::stats::NetworkStatsClass,
            ) {
                self.records.borrow_mut().push(zid.to_vec());
            }
        }

        #[cfg(feature = "transport-stats")]
        let counted = &Counted::default();
        #[cfg(not(feature = "transport-stats"))]
        let counted = &();

        let keys = ["demo/kept/a", "demo/kept/b", "demo/kept/c"];
        let mut datagram = beacon(9);
        datagram.push(T_MID_KEEP_ALIVE);
        datagram.extend_from_slice(&frame_of_puts(0, &keys));
        let from = SocketAddr::from(([192, 0, 2, 9], 7447));
        let local = params(1);
        let group = || {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            assert!(dispatcher.create().open());
            assert!(!dispatcher.notify_link_ready().release());
            let reasm: ReassemblyDispatcher<4, 4096> =
                ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
            (dispatcher, reasm)
        };

        let (mut dispatcher, mut reasm) = group();
        let mut host = Host {
            keys: Vec::new(),
            room: 0,
            ended: Vec::new(),
        };
        let mut walk = |host: &mut Host, resume| {
            dispatch_multicast_inbound_kept(
                &mut TableRef::of(&mut dispatcher),
                &mut reasm,
                &local,
                wz_session_core::multicast_rx::GroupDatagram {
                    bytes: &datagram,
                    src: from,
                    now_ms: 1_000,
                },
                wz_session_core::multicast_rx::GroupWalk {
                    resume,
                    may_stop: true,
                },
                host,
                counted,
            )
        };
        let stopped = walk(&mut host, None);
        assert!(
            stopped.is_some(),
            "stopped after the beacon, before the next message"
        );
        assert!(host.keys.is_empty());
        host.room = 1;
        let stopped = walk(&mut host, stopped);
        assert!(stopped.is_some(), "stopped after one record");
        assert_eq!(host.keys, ["demo/kept/a"]);
        host.room = 1;
        let stopped = walk(&mut host, stopped);
        assert!(stopped.is_some());
        assert_eq!(
            host.keys,
            ["demo/kept/a", "demo/kept/b"],
            "the next record, its frame not refused as one seen"
        );
        host.room = usize::MAX;
        let stopped = walk(&mut host, stopped);
        assert_eq!(stopped, None, "read whole");
        assert_eq!(host.keys, keys);
        // Each walk of the frame ends its records once, after the last it handed; the walk that
        // stopped before the frame handed none and ends none.
        assert_eq!(host.ended, [1, 2, 3]);
        #[cfg(feature = "transport-stats")]
        {
            assert_eq!(
                counted.transport.get(),
                3,
                "the beacon, the keep-alive and the frame, the frame once over its three walks"
            );
            assert_eq!(
                *counted.records.borrow(),
                [[9u8; 4]; 3],
                "each Put lent once, against the member that sent it"
            );
        }

        // CONTROL: a transport that keeps nothing has its datagram read whole at once.
        let (mut dispatcher, mut reasm) = group();
        let mut whole = Host {
            keys: Vec::new(),
            room: 0,
            ended: Vec::new(),
        };
        #[cfg(feature = "transport-stats")]
        let counted = &Counted::default();
        let stopped = dispatch_multicast_inbound_kept(
            &mut TableRef::of(&mut dispatcher),
            &mut reasm,
            &local,
            wz_session_core::multicast_rx::GroupDatagram {
                bytes: &datagram,
                src: from,
                now_ms: 1_000,
            },
            wz_session_core::multicast_rx::GroupWalk {
                resume: None,
                may_stop: false,
            },
            &mut whole,
            counted,
        );
        assert_eq!(stopped, None);
        assert_eq!(whole.keys, keys);
        #[cfg(feature = "transport-stats")]
        {
            assert_eq!(counted.transport.get(), 3);
            assert_eq!(counted.records.borrow().len(), 3, "each Put lent once");
        }
    }
}

/// A member of a group puts by an id of the dictionary its session holds, takes back what it
/// declared under it and puts by it again: the first put is on the key the member declared, or the
/// dictionary's where it was heard to declare none, and the next is dropped, as the put on a literal key
/// after it shows: a node that took a number back numbers its keys itself, for its life. The CONTROL is an
/// id the dictionary does not name. Turned red by a retraction after which the dictionary names a key of
/// that member's (`PeerList::may_hold`), or by a key kept for the id past the declaration it was read
/// from. Run under each seed of `SEEDS`, the session stepped by the test's turns.
#[cfg(all(feature = "shared-key-ids", feature = "push"))]
#[test]
fn an_id_a_member_takes_back_names_no_key_of_the_dictionary() {
    use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_push};
    use wz_session_core::policy::KeyWireForm;
    use wz_session_core::push_build::{build_push_aliased, build_push_literal};
    use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};
    use wz_session_core_test_support as fx;

    use super::group_wire::{beacon, hand_in};

    const NAMED: &str = "demo/dictionary/key";
    const OWN: &str = "demo/member/key";
    const BEFORE: &[u8] = b"before";
    const AFTER: &[u8] = b"after";
    each_seed(|seed| {
        for (id, declared, own, named) in [
            (41, None, vec![], vec![BEFORE]),
            (41, Some(OWN), vec![BEFORE], vec![]),
            (7, Some(OWN), vec![BEFORE], vec![]),
        ] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let ids = KeyIds::new([(41, NAMED)]).expect("a valid dictionary");
            let session = turns
                .open_holding(
                    &network,
                    1,
                    member_config(1, GROUP),
                    crate::OpenKeyIds::new(KeyIdsAtOpen {
                        holders: Default::default(),
                        ids: Some(ids),
                        links: vec![(GROUP.to_owned(), KeyWireForm::Shared)],
                    }),
                )
                .expect("the member joins");
            let (on_own, on_named) = (subscribe(&session, OWN), subscribe(&session, NAMED));
            let mark = subscribe(&session, "demo/mark");
            hand_in(&network, 1, 9, &beacon(9));
            let mut sn = 0u64;
            if let Some(key) = declared {
                let declare = fx::stamped(fx::declare(fx::decl_kexpr(id.into(), key)));
                hand_in(
                    &network,
                    1,
                    9,
                    &encode_frame_with_declare(sn, declare, true),
                );
                sn += 1;
            }
            let by_id = |value| build_push_aliased(id, None, value).expect("a put by the id");
            let retract = fx::stamped(fx::declare(fx::undecl_kexpr(id.into())));
            let literal = build_push_literal("demo/mark", b"mark").expect("a put by the key");
            for frame in [
                encode_frame_with_push(sn, by_id(BEFORE), true),
                encode_frame_with_declare(sn + 1, retract, true),
                encode_frame_with_push(sn + 2, by_id(AFTER), true),
                encode_frame_with_push(sn + 3, literal, true),
            ] {
                hand_in(&network, 1, 9, &frame);
            }
            turns.until("the put on the literal key", || {
                !mark.lock().unwrap().is_empty()
            });
            assert_eq!(
                *on_own.lock().unwrap(),
                own,
                "on the member's own key, {declared:?} declared under {id} (seed {seed:#x})"
            );
            assert_eq!(
                *on_named.lock().unwrap(),
                named,
                "on the dictionary's key, {declared:?} declared under {id} (seed {seed:#x})"
            );
            SessionDrive::close(&*session);
        }
    });
}

/// A member's put by an id it never declared names the dictionary's key in a group of either form: the
/// form says how the session names what it sends. The CONTROLs are the put on a literal key after it,
/// and the session that holds no dictionary, which hears that one alone. Turned red by a group's
/// face that reads the dictionary as its form says, or by one never told it (`FaceLinks::link_tables`).
#[cfg(all(feature = "shared-key-ids", feature = "push"))]
#[test]
fn an_undeclared_id_names_the_dictionarys_key_in_a_group_of_either_form() {
    use wz_session_core::frame_encode::encode_frame_with_push;
    use wz_session_core::policy::KeyWireForm;
    use wz_session_core::push_build::{build_push_aliased, build_push_literal};
    use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};

    use super::group_wire::{beacon, hand_in};

    const NAMED: &str = "demo/dictionary/key";
    each_seed(|seed| {
        for (form, held) in [
            (KeyWireForm::Shared, true),
            (KeyWireForm::Declared, true),
            (KeyWireForm::Declared, false),
        ] {
            let expected = if held {
                vec![b"by-id".to_vec()]
            } else {
                vec![]
            };
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let ids = held.then(|| KeyIds::new([(41, NAMED)]).expect("a valid dictionary"));
            let session = turns
                .open_holding(
                    &network,
                    1,
                    member_config(1, GROUP),
                    crate::OpenKeyIds::new(KeyIdsAtOpen {
                        holders: Default::default(),
                        ids,
                        links: vec![(GROUP.to_owned(), form)],
                    }),
                )
                .expect("the member joins");
            let on_named = subscribe(&session, NAMED);
            let mark = subscribe(&session, "demo/mark");
            hand_in(&network, 1, 9, &beacon(9));
            let by_id = build_push_aliased(41, None, b"by-id").expect("a put by the id");
            let literal = build_push_literal("demo/mark", b"mark").expect("a put by the key");
            for (sn, push) in (0u64..).zip([by_id, literal]) {
                hand_in(&network, 1, 9, &encode_frame_with_push(sn, push, true));
            }
            turns.until("the put on the literal key", || {
                !mark.lock().unwrap().is_empty()
            });
            assert_eq!(
                *on_named.lock().unwrap(),
                expected,
                "a group under {form:?}, held: {held} (seed {seed:#x})"
            );
            SessionDrive::close(&*session);
        }
    });
}

/// The keyexprs the members of a group declare, read member by member (`multicast-declarations`):
/// two members number their keyexprs from the same counter, as two zenoh-pico sessions do, and
/// each one's keys reach the session as that member declared them.
#[cfg(feature = "multicast-declarations")]
mod member_keyexprs {
    use std::sync::Arc;

    use wz_capi_port::{FilterPlane, SessionDrive, WireKey};
    use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_push};
    use wz_session_core::handshake_encode::encode_multicast_close_into_slice;
    use wz_session_core::locality::Locality;
    use wz_session_core::push_build::build_push_aliased;
    use wz_session_core_test_support as fx;

    use super::{each_seed, member_config, subscribe, Network, Turns, GROUP};
    use crate::tests::group_wire::{beacon, hand_in};

    /// The two members, and the key each declares under the keyexpr id 1.
    const MEMBERS: [(u8, &str); 2] = [(9, "demo/alias/a"), (8, "demo/alias/b")];

    /// Each of [`MEMBERS`] comes to member 1's session behind its beacon, with its key declared
    /// under the id 1 in its frame numbered 0.
    fn declare_one_id_for_two_keys(network: &Network) {
        for (member, key) in MEMBERS {
            let mut datagram = beacon(member);
            datagram.extend_from_slice(&encode_frame_with_declare(
                0,
                fx::stamped(fx::declare(fx::decl_kexpr(1, key))),
                true,
            ));
            hand_in(network, 1, member, &datagram);
        }
    }

    /// Each member puts by the id 1, the payload its own key: each put reaches the subscriber of
    /// the key its member declared, and only that one. Run under each seed of `SEEDS`, every
    /// member stepped by the test's turns.
    #[test]
    fn a_put_by_a_members_id_reaches_the_key_that_member_declared() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let on_a = subscribe(&session, "demo/alias/a");
            let on_b = subscribe(&session, "demo/alias/b");
            declare_one_id_for_two_keys(&network);
            for (member, key) in MEMBERS {
                let push = build_push_aliased(1, None, key.as_bytes()).expect("a put by the id");
                hand_in(&network, 1, member, &encode_frame_with_push(1, push, true));
            }
            turns.until("each member's put on its own key", || {
                !on_a.lock().unwrap().is_empty() && !on_b.lock().unwrap().is_empty()
            });
            assert!(
                on_a.lock()
                    .unwrap()
                    .iter()
                    .all(|payload| payload == b"demo/alias/a"),
                "the subscriber of the first member's key heard only that member's put"
            );
            assert!(
                on_b.lock()
                    .unwrap()
                    .iter()
                    .all(|payload| payload == b"demo/alias/b"),
                "the subscriber of the second member's key heard only that member's put"
            );
            SessionDrive::close(&*session);
        });
    }

    /// Each member declares a subscriber by the id 1: each opens the session's write filter on the
    /// key its own member declared. Run under each seed of `SEEDS`, every member stepped by the
    /// test's turns.
    #[test]
    fn a_subscriber_by_a_members_id_opens_the_filter_on_the_key_that_member_declared() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let filter = |key: &str| {
                session
                    .declare_write_filter(
                        FilterPlane::Subscribers,
                        key,
                        &WireKey::literal(),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id
            };
            let (on_a, on_b) = (filter("demo/alias/a"), filter("demo/alias/b"));
            assert!(
                session.write_filter_active(on_a) && session.write_filter_active(on_b),
                "CONTROL: no member holds a subscriber yet"
            );
            declare_one_id_for_two_keys(&network);
            for (member, _) in MEMBERS {
                let subscriber = fx::stamped(fx::declare(fx::decl_subscriber(2, 1, None)));
                hand_in(
                    &network,
                    1,
                    member,
                    &encode_frame_with_declare(1, subscriber, true),
                );
            }
            turns.until(
                "each member's subscriber to open the filter on its own key",
                || !session.write_filter_active(on_a) && !session.write_filter_active(on_b),
            );
            SessionDrive::close(&*session);
        });
    }

    /// The first member leaves after both declared a subscriber under the id 2: its subscriber
    /// goes with it, handed to the session as the undeclaration it would have sent, so the write
    /// filter on its key closes again, while the member that stays keeps the filter on its own key
    /// open. Turned red by a departure that hands the session nothing of what the member declared
    /// (`DirectSink::retract_rows`), or that retracts the other member's subscriber of one id.
    /// Run under each seed of `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_member_that_leaves_takes_its_subscriber_and_the_other_keeps_its_own() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let filter = |key: &str| {
                session
                    .declare_write_filter(
                        FilterPlane::Subscribers,
                        key,
                        &WireKey::literal(),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id
            };
            let (on_a, on_b) = (filter("demo/alias/a"), filter("demo/alias/b"));
            declare_one_id_for_two_keys(&network);
            for (member, _) in MEMBERS {
                let subscriber = fx::stamped(fx::declare(fx::decl_subscriber(2, 1, None)));
                hand_in(
                    &network,
                    1,
                    member,
                    &encode_frame_with_declare(1, subscriber, true),
                );
            }
            turns.until("CONTROL: each member's subscriber opens its filter", || {
                !session.write_filter_active(on_a) && !session.write_filter_active(on_b)
            });
            let [(leaving, _), _] = MEMBERS;
            let mut close = [0u8; 8];
            let len = encode_multicast_close_into_slice(&mut close).expect("a close");
            hand_in(&network, 1, leaving, &close[..len]);
            turns.until("the leaving member's subscriber goes with it", || {
                session.write_filter_active(on_a)
            });
            assert!(
                !session.write_filter_active(on_b),
                "the staying member's subscriber of the same id keeps its filter open"
            );
            SessionDrive::close(&*session);
        });
    }

    /// The first member leaves after both declared the id 1: what it declared goes with it, and
    /// the member that stays keeps its own declaration of the same id, so its put by the id still
    /// reaches the key it declared, and only that one. Run under each seed of `SEEDS`, every
    /// member stepped by the test's turns.
    #[test]
    fn a_member_that_leaves_takes_its_keyexprs_and_the_other_keeps_its_own() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let on_a = subscribe(&session, "demo/alias/a");
            let on_b = subscribe(&session, "demo/alias/b");
            declare_one_id_for_two_keys(&network);
            let [(leaving, _), (staying, _)] = MEMBERS;
            let mut close = [0u8; 8];
            let len = encode_multicast_close_into_slice(&mut close).expect("a close");
            hand_in(&network, 1, leaving, &close[..len]);
            let push = build_push_aliased(1, None, b"after").expect("a put by the id");
            hand_in(&network, 1, staying, &encode_frame_with_push(1, push, true));
            turns.until("the staying member's put on its own key", || {
                !on_b.lock().unwrap().is_empty()
            });
            assert!(
                on_a.lock().unwrap().is_empty(),
                "nothing reaches the key of the member that left"
            );
            SessionDrive::close(&*session);
        });
    }

    /// A member that names a hundred keys by an id each is heard by every one of them, whether its
    /// session keeps the members' keyexprs apart or not, as zenoh-pico, which lists what a member
    /// declares, hears it. Turned red by a bound of a member's keyexprs below what it declares.
    #[cfg(not(target_os = "none"))]
    #[test]
    fn a_member_is_heard_by_each_of_a_hundred_ids() {
        use wz_capi_port::group::GroupDeclarations;
        const KEYS: u16 = 100;
        for told in [GroupDeclarations::Mapped, GroupDeclarations::Entities] {
            let turns = Turns::new(7);
            let network = Arc::new(Network::default());
            let mut config = member_config(1, GROUP);
            for join in &mut config.groups {
                join.declarations = told;
            }
            let session = turns.open(&network, 1, config).expect("the member joins");
            let heard = subscribe(&session, "demo/many/**");
            let member = MEMBERS[0].0;
            hand_in(&network, 1, member, &beacon(member));
            for (sn, id) in (0u64..).zip(1..=KEYS) {
                let declare = fx::declare(fx::decl_kexpr(id.into(), &format!("demo/many/{id}")));
                let frame = encode_frame_with_declare(sn, fx::stamped(declare), true);
                hand_in(&network, 1, member, &frame);
                turns.for_ms(20);
            }
            for (sn, id) in (u64::from(KEYS)..).zip(1..=KEYS) {
                let put = build_push_aliased(id, None, &id.to_be_bytes()).expect("a put by the id");
                hand_in(&network, 1, member, &encode_frame_with_push(sn, put, true));
                turns.for_ms(20);
            }
            let every: Vec<Vec<u8>> = (1..=KEYS).map(|id| id.to_be_bytes().to_vec()).collect();
            let heard = heard.lock().unwrap().clone();
            assert_eq!(heard.len(), every.len(), "{told:?}: ids heard by");
            assert_eq!(heard, every, "{told:?}");
            SessionDrive::close(&*session);
        }
    }

    /// The first member declares as many keyexprs as the session lets one peer, then the second declares one
    /// and puts by it. A session that keeps its members' keyexprs (`GroupDeclarations::Mapped`)
    /// holds the second member's too and the put arrives; one of zenoh-pico's default
    /// (`GroupDeclarations::Entities`) holds one peer's for the whole group, so the put names an
    /// id it does not hold and is dropped, while the member's put on the key itself, sent after
    /// it, arrives. Turned red by a face that holds every member's whatever its session tells the
    /// group, or by one that holds one peer's where the session keeps them. Run under each seed of
    /// `SEEDS`, every member stepped by the test's turns.
    #[test]
    fn a_groups_face_holds_every_members_keyexprs_only_where_its_session_keeps_them() {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            use wz_capi_port::group::GroupDeclarations;
            use wz_session_core::caps;
            use wz_session_core::limit_binding::Quota;
            use wz_session_core::push_build::build_push_literal;

            // As few as one member's share of a face, so one fills the face of one peer's bound.
            let bound = caps::MAX_PEER_KEYEXPR_ALIASES.min(caps::KEPT_MEMBER_KEYEXPRS);
            let most = u16::try_from(bound).expect("the bound fits an id");
            let declare = |id: wz_session_core::wire_id::ExprId, key: &str| {
                fx::stamped(fx::declare(fx::decl_kexpr(id.into(), key)))
            };
            for (told, kept) in [
                (GroupDeclarations::Mapped, true),
                (GroupDeclarations::Entities, false),
            ] {
                let network = Arc::new(Network::default());
                let limits = crate::tests::entity_tables::lowered(|limits| {
                    limits.select_max_peer_keyexpr_aliases(Quota::at_most(bound))
                });
                let mut config = member_config(1, GROUP).under(limits);
                for join in &mut config.groups {
                    join.declarations = told;
                }
                let session = turns.open(&network, 1, config).expect("the member joins");
                let heard = subscribe(&session, "demo/alias/b");
                let [(filling, _), (second, key)] = MEMBERS;
                let mut datagram = beacon(filling);
                for (sn, id) in (0u64..).zip(1..=most) {
                    let one = declare(id, &format!("demo/fill/{id}"));
                    datagram.extend_from_slice(&encode_frame_with_declare(sn, one, true));
                }
                hand_in(&network, 1, filling, &datagram);
                let mut datagram = beacon(second);
                datagram.extend_from_slice(&encode_frame_with_declare(0, declare(1, key), true));
                hand_in(&network, 1, second, &datagram);
                let by_id = build_push_aliased(1, None, b"by the id").expect("a put by the id");
                hand_in(&network, 1, second, &encode_frame_with_push(1, by_id, true));
                let by_key = build_push_literal(key, b"by the key").expect("a put by the key");
                hand_in(
                    &network,
                    1,
                    second,
                    &encode_frame_with_push(2, by_key, true),
                );
                turns.until("the second member's put on its key itself", || {
                    heard.lock().unwrap().iter().any(|put| put == b"by the key")
                });
                assert_eq!(
                    heard.lock().unwrap().iter().any(|put| put == b"by the id"),
                    kept,
                    "{told:?}: the put by the id the second member declared"
                );
                SessionDrive::close(&*session);
            }
        });
    }
}

/// A session that joins two groups, each entity limited to a set of slots: the group in row `k`
/// of the session's list of groups is the `k`-th group slot, so a set that names the first
/// reaches the first group and not the second. The program's stack keeps what the session sends on each group, by the
/// group's locator; no member answers, as a group's sends wait for none. The unicast slots are the
/// subject of `tests::link_sets`.
#[cfg(all(feature = "link-sets", feature = "multicast-beside-unicast"))]
mod link_slots {
    #[cfg(all(wz_prepared_puts, feature = "prepared-group-puts"))]
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_host_sync::Mutex;
    use wz_host_test_support::stall::until;
    use wz_runtime_posix::host;
    use wz_session_core::app_link_table::{
        AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
    };
    use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport};
    use wz_session_core::link_restriction::LinkRestriction;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    use super::super::link_sets::{sets_policy, slots};

    /// The slot of the first group the session joins, row 0 of its list.
    const FIRST: u8 = wz_session_core::link_restriction::GROUP_SLOTS.start;
    use super::{member_config, Engine, GROUP};
    use crate::tests::app_links;
    use crate::EngineHold;

    /// The second group the session joins, row 1 of its list: the next group slot.
    const SECOND: &str = "udp/239.7.7.8:7448#iface=lan7";

    /// What the session sent on its groups.
    #[derive(Default)]
    struct Sent {
        /// Each group link the session opened, with its locator.
        groups: Mutex<Vec<(LinkHandle, String)>>,
        /// Each datagram sent on a group, with the group's locator, in the order sent.
        on_groups: Mutex<Vec<(String, Vec<u8>)>>,
    }

    impl Sent {
        /// Whether a datagram sent on the group `locator` holds `bytes`.
        fn on(&self, locator: &str, bytes: &[u8]) -> bool {
            self.on_groups
                .lock()
                .iter()
                .filter(|(on, _)| on == locator)
                .any(|(_, datagram)| datagram.windows(bytes.len()).any(|at| at == bytes))
        }
    }

    /// The program's stack: it joins every group it is asked to and keeps what is sent on each,
    /// and opens nothing else.
    struct GroupsPort(Arc<Sent>);

    impl AppPort for GroupsPort {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            if kind != AppLinkKind::Group {
                return ProgramOpen::Refused;
            }
            let joined = (link, locator.to_owned());
            self.0.groups.lock().push(joined);
            ProgramOpen::Up
        }

        fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            let group = self
                .0
                .groups
                .lock()
                .iter()
                .find(|(held, _)| *held == link)
                .map(|(_, locator)| locator.clone());
            match group {
                Some(locator) => {
                    let sent = (locator, bytes.to_vec());
                    self.0.on_groups.lock().push(sent);
                    ProgramSend::Wrote(bytes.len())
                }
                None => ProgramSend::Failed,
            }
        }

        fn close(&self, _link: LinkHandle) {}
    }

    /// A member that joins [`GROUP`] (row 0, the first group slot) and [`SECOND`] (row 1, the next) and dials
    /// nothing, under a policy that admits a set, and what it sends on each group. No thread steps
    /// it, so nothing holds a group's place beside a put of the test's.
    fn joined_to_two_groups() -> (EngineHold<Engine>, Arc<Sent>) {
        let mut config = member_config(1, GROUP);
        let mut second = config.groups[0].clone();
        second.endpoint = SECOND.to_owned();
        config.groups.push(second);
        let sent = Arc::new(Sent::default());
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            GroupsPort(Arc::clone(&sent)),
            Some(crate::calling_thread),
        );
        let links = app_links(SessionTransport::new(transport, &config.limits));
        let engine =
            Engine::open_stated_under(links, host::Clock, host::Entropy, config, sets_policy())
                .expect("the session joins both groups");
        assert_eq!(sent.groups.lock().len(), 2, "both groups joined");
        (engine, sent)
    }

    /// [`joined_to_two_groups`], its read task started.
    fn open_on_two_groups() -> (EngineHold<Engine>, Arc<Sent>) {
        let (engine, sent) = joined_to_two_groups();
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        (engine, sent)
    }

    /// A report of a call's sends that keeps the slot each entry names, and notes a group once for
    /// each member where the second field asks it.
    #[cfg(wz_write_reports)]
    #[derive(Default)]
    struct Named(Mutex<Vec<Option<u8>>>, bool);

    #[cfg(wz_write_reports)]
    impl Named {
        fn slots(&self) -> Vec<Option<u8>> {
            self.0.lock().clone()
        }
    }

    #[cfg(wz_write_reports)]
    impl wz_session_core::link_report::LinkReport for Named {
        fn note(
            &self,
            slot: Option<wz_session_core::link_restriction::LinkSlot>,
            _node: Option<&wz_session_core::session_zid::SessionZid>,
            _outcome: wz_session_core::link_report::LinkOutcome,
        ) -> Option<usize> {
            let mut noted = self.0.lock();
            noted.push(slot.map(|slot| slot.get()));
            Some(noted.len() - 1)
        }

        fn settle(&self, _entry: usize, _outcome: wz_session_core::link_report::LinkOutcome) {}

        fn by_member(&self) -> bool {
            self.1
        }
    }

    /// The slot a put's report names a group by is the slot a later put reaches that group by: the
    /// put on every link is reported on the first two group slots, and a put narrowed to each of
    /// them is sent on that group alone and reported on it. Turned red by a report that numbers a
    /// group by the place of its face (`link_sets::group_at`, `Session::note_group`), whose slot is
    /// the next group's, or no group's for the last.
    #[cfg(wz_write_reports)]
    #[test]
    fn a_put_narrowed_to_the_slot_its_report_named_is_sent_on_that_group_alone() {
        let (engine, sent) = joined_to_two_groups();
        let put = |payload: &[u8], links: LinkRestriction| {
            let report = Named::default();
            engine
                .publish_on_wire_all(
                    "demo/slots/reported",
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_links(links)
                        .with_link_report(&report),
                )
                .expect("a session whose policy admits a set publishes on it");
            report.slots()
        };
        let named = put(b"on-every-group", LinkRestriction::Any);
        assert_eq!(named, [Some(FIRST), Some(FIRST + 1)], "the two groups");
        for (slot, on, off, payload) in [
            (named[0], GROUP, SECOND, &b"back-on-the-first"[..]),
            (named[1], SECOND, GROUP, &b"back-on-the-second"[..]),
        ] {
            let slot = slot.expect("a numbered group");
            assert_eq!(put(payload, slots([slot])), [Some(slot)]);
            assert!(sent.on(on, payload), "slot {slot} is the group {on}");
            assert!(!sent.on(off, payload), "and not the group {off}");
        }
        SessionDrive::close(&*engine);
    }

    /// The slot a put's and a get's report name the first group by, once for the group or once for
    /// its member, reaches the member again: the member hears the put narrowed to it and answers
    /// the get narrowed to it. Turned red by a report that numbers the group by the place of its
    /// face, in any of the three that name one (`Session::note_group`,
    /// `EngineState::note_group_members`, `Session::issue_order`): the narrowed put and get then
    /// reach nobody. Run under each seed of `SEEDS`, every member stepped by the test's turns.
    #[cfg(all(wz_write_reports, feature = "query", feature = "queryable"))]
    #[test]
    fn a_member_is_reached_again_by_the_slot_its_groups_report_named() {
        use super::{asked::ask_with, each_seed, members_know_each_other, subscribe};
        use super::{Network, Turns};
        use wz_session_core::query_options::QueryOptions;
        const ANSWERED: &str = "demo/slots/answered";

        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = turns
                .open_under(&network, 1, member_config(1, GROUP), sets_policy())
                .expect("the first joins");
            let second = turns
                .open(&network, 2, member_config(2, GROUP))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            let heard = subscribe(&second, "demo/slots/heard");
            second
                .declare_entity_on_wire(
                    ANSWERED,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        crate::tests::answering(&second, |_query, out| {
                            out.send(wz_session_core::query_sink::AnswerParts::keyed(
                                ANSWERED, b"here",
                            ))
                            .expect("a reply on the query's key");
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            for by_member in [false, true] {
                let put = |payload: &[u8], links: LinkRestriction| {
                    let report = Named(Mutex::default(), by_member);
                    first
                        .publish_on_wire_all(
                            "demo/slots/heard",
                            &WireKey::literal(),
                            payload,
                            &PublishOptions::put()
                                .with_locality(Locality::Remote)
                                .with_links(links)
                                .with_link_report(&report),
                        )
                        .expect("a put the group carries");
                    report.slots()
                };
                let named = put(b"on every link", LinkRestriction::Any);
                assert_eq!(named, [Some(FIRST)], "a put, by member: {by_member}");
                let again = format!("on the slot named, by member: {by_member}");
                put(again.as_bytes(), slots([named[0].expect("a slot")]));
                turns.until("the member to hear the put on the slot named", || {
                    heard
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|put| put == again.as_bytes())
                });

                let get = |links: LinkRestriction| {
                    let report = Named(Mutex::default(), by_member);
                    let mut opts: wz_session_core::query_options::QueryOptionsOf<'_> =
                        QueryOptions::get();
                    opts.allowed_destination = Locality::Remote;
                    opts.timeout_ms = 3_000;
                    let opts = opts.with_links(links).with_link_report(&report);
                    let (issued, seen) = ask_with(&first, ANSWERED, &opts, None);
                    assert_eq!(issued, Ok(1), "one leg, the group: {links:?}");
                    turns.until("the get to end", || seen.lock().ended);
                    assert_eq!(seen.lock().replies.len(), 1, "{links:?}");
                    report.slots()
                };
                let named = get(LinkRestriction::Any);
                assert_eq!(named, [Some(FIRST)], "a get, by member: {by_member}");
                assert_eq!(get(slots([named[0].expect("a slot")])), named);
            }
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        });
    }

    /// A publish limited to the first group slot is sent on the first group alone, not on the second, the next.
    /// The CONTROL is the publish on every link, sent after it, which both groups are sent: the
    /// limited one would have been sent on each before it. Turned red by a fan-out that tests a
    /// group by no slot (`filter_scope::Reach::group`), or a group numbered by another slot than its row's
    /// and its row (`link_sets::group`).
    #[test]
    fn a_publish_on_the_first_group_slot_is_sent_on_that_group_alone() {
        let (engine, sent) = open_on_two_groups();
        let remote = || PublishOptions::put().with_locality(Locality::Remote);
        for (links, payload) in [
            (slots([FIRST]), &b"first-group-only"[..]),
            (LinkRestriction::Any, &b"every-link"[..]),
        ] {
            engine
                .publish_on_wire_all(
                    "demo/slots/p",
                    &WireKey::literal(),
                    payload,
                    &remote().with_links(links),
                )
                .expect("a session whose policy admits a set publishes on it");
        }
        until(
            "the publish on every link to be sent on both groups",
            || sent.on(GROUP, b"every-link") && sent.on(SECOND, b"every-link"),
        );
        assert!(
            sent.on(GROUP, b"first-group-only"),
            "the first group slot is the first group"
        );
        assert!(
            !sent.on(SECOND, b"first-group-only"),
            "the second group is the next slot"
        );
        SessionDrive::close(&*engine);
    }

    /// The bare puts of a publisher limited to the first group slot are sent on the first group alone,
    /// as many as follow the first of them, and none is sent as kept: a put is kept for the groups
    /// only where it goes to every one of them. The CONTROL is a publisher on every link, whose bare
    /// puts both groups are sent, the second as the first one's take kept it. Turned red by a put kept for the groups
    /// (`Session::keep_group_put`) from a take that reached some of them.
    #[cfg(feature = "prepared-group-puts")]
    #[test]
    fn the_bare_puts_of_a_publisher_on_the_first_group_slot_are_sent_on_that_group_alone() {
        use super::super::DoorPut;
        use wz_capi_port::FilteredPut;
        let (engine, sent) = open_on_two_groups();
        let publisher = || {
            let filter = engine
                .declare_write_filter(
                    wz_capi_port::FilterPlane::Subscribers,
                    "demo/slots/bare",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            let params = PublishOptions::put()
                .plain_put_params()
                .expect("a plain put");
            engine.keep_write_filter_plain(
                filter,
                Some((
                    wz_session_core::publish_options::QosLevels::of_plain(&params),
                    WireKey::literal().declared(),
                )),
            );
            filter
        };
        #[cfg(wz_prepared_puts)]
        let kept = || engine.takes.prepared.load(Ordering::SeqCst);
        let on_first = publisher();
        engine
            .limit_write_filter_links(on_first, slots([FIRST]))
            .expect("a session whose policy admits a set limits a publisher");
        #[cfg(wz_prepared_puts)]
        let before = kept();
        for payload in [&b"bare-one"[..], b"bare-two", b"bare-three"] {
            assert_eq!(engine.put_bare(on_first, payload), FilteredPut::Sent(Ok(0)));
            assert!(sent.on(GROUP, payload), "the first group is sent each");
            assert!(!sent.on(SECOND, payload), "the second group is sent none");
        }
        #[cfg(wz_prepared_puts)]
        assert_eq!(kept(), before, "none is sent as kept");
        let on_every = publisher();
        for payload in [&b"bare-every-one"[..], b"bare-every-two"] {
            assert_eq!(engine.put_bare(on_every, payload), FilteredPut::Sent(Ok(0)));
            assert!(
                sent.on(GROUP, payload) && sent.on(SECOND, payload),
                "CONTROL: both groups are sent a put on every link"
            );
        }
        #[cfg(wz_prepared_puts)]
        assert_eq!(kept() - before, 1, "CONTROL: a put for every group is kept");
        SessionDrive::close(&*engine);
    }

    /// A subscriber limited to the first group slot is announced on the first group alone, not on the second.
    /// The CONTROL is the subscriber on every link, declared after it, announced on both groups.
    /// Turned red by a declaration told to every group whatever its set (`Replays::announce`), or
    /// to none of them.
    #[test]
    fn a_subscriber_on_the_first_group_slot_is_announced_on_that_group_alone() {
        let (engine, sent) = open_on_two_groups();
        let subscriber_on = |key: &str, links: LinkRestriction| {
            engine
                .declare_entity_on_link_set(
                    key,
                    WireKey::literal(),
                    links,
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("the session declares the subscriber on its set");
        };
        subscriber_on("demo/slots/limited", slots([FIRST]));
        subscriber_on("demo/slots/every", LinkRestriction::Any);
        until(
            "the subscriber on every link to be announced on both groups",
            || sent.on(GROUP, b"demo/slots/every") && sent.on(SECOND, b"demo/slots/every"),
        );
        assert!(
            sent.on(GROUP, b"demo/slots/limited"),
            "the first group slot is the first group"
        );
        assert!(
            !sent.on(SECOND, b"demo/slots/limited"),
            "the second group is the next slot"
        );
        SessionDrive::close(&*engine);
    }

    /// Each other kind the session announces on a group goes by its set as a subscriber does: a
    /// token and a queryable limited to the first group slot are announced on the first group
    /// alone. The CONTROL is the one of each kind on every link, declared after it, announced on
    /// both groups. Turned red by a kind told to every group whatever its set
    /// (`Replays::announce`), or to none of them.
    #[cfg(all(feature = "queryable", feature = "liveliness"))]
    #[test]
    fn a_token_and_a_queryable_on_the_first_group_slot_are_announced_on_that_group_alone() {
        use wz_capi_port::{ListenerAsk, QueryableSink};

        let (engine, sent) = open_on_two_groups();
        let token_on = |key: &str, links: LinkRestriction| {
            engine
                .declare_entity_on_link_set(
                    key,
                    WireKey::literal(),
                    links,
                    None,
                    ListenerAsk::token(()),
                )
                .expect("the session declares the token on its set");
        };
        let queryable_on = |key: &str, links: LinkRestriction| {
            engine
                .declare_entity_on_link_set(
                    key,
                    WireKey::literal(),
                    links,
                    None,
                    ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        QueryableSink::shared(|_, _, _| {}),
                    ),
                )
                .expect("the session declares the queryable on its set");
        };
        token_on("demo/slots/token/limited", slots([FIRST]));
        token_on("demo/slots/token/every", LinkRestriction::Any);
        queryable_on("demo/slots/queryable/limited", slots([FIRST]));
        queryable_on("demo/slots/queryable/every", LinkRestriction::Any);
        for (limited, every) in [
            (
                &b"demo/slots/token/limited"[..],
                &b"demo/slots/token/every"[..],
            ),
            (
                &b"demo/slots/queryable/limited"[..],
                &b"demo/slots/queryable/every"[..],
            ),
        ] {
            until(
                "the one on every link to be announced on both groups",
                || sent.on(GROUP, every) && sent.on(SECOND, every),
            );
            assert!(
                sent.on(GROUP, limited),
                "the first group slot is the first group"
            );
            assert!(
                !sent.on(SECOND, limited),
                "the second group is the next slot"
            );
        }
        SessionDrive::close(&*engine);
    }
}

/// A member of a group whose reliable channel jumps is kept under every mode of
/// `reliable-gap-reconnect`, which reopens a unicast link and finds none on a group: its frames
/// from the jump on reach the session, and nothing it declared is retracted or asked again. The
/// member is a peer of the test's hand, its beacon and its numbered frames handed to the session
/// as the group's stack hands them in; what the session asks is read off what its stack wrote on
/// the group.
mod member_gap {
    use std::sync::Arc;
    use std::time::Duration;

    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{FilterPlane, PeerLists, SessionDrive, WireKey};
    use wz_session_core::frame_encode::encode_frame_with_push;
    use wz_session_core::handshake_encode::encode_multicast_close_into_slice;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::{ReliableGapReconnect, SessionPolicy, WriteFilterScope};
    use wz_session_core::push_build::build_push_literal;

    use super::{member_config, subscribe, until, Engine, EngineHold, Network, GROUP};
    use crate::tests::group_stack::open_member_under;
    use crate::tests::group_wire::{beacon, hand_in};

    /// The key the session's write filter asks the group for.
    const KEY: &str = "demo/gap/filtered";

    /// The member the test's hand plays.
    const MEMBER: u8 = 9;

    /// The policies of the build's defaults with `reliable-gap-reconnect` at `gap` and the write
    /// filters' asks at `scope`. The test build keeps every value of a policy in its domain
    /// (`policy-selection` among the crate's dev-dependencies).
    fn under(gap: ReliableGapReconnect, scope: WriteFilterScope) -> SessionPolicy {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_reliable_gap_reconnect(gap)
            .expect("the test build keeps every value of reliable-gap-reconnect in its domain");
        policy
            .select_write_filter_scope(scope)
            .expect("the test build keeps every value of write-filter-scope in its domain");
        policy
    }

    /// Member 1's session under `policy`, its read task started, with a write filter on [`KEY`],
    /// on a group told the session's declarations, the one a write filter asks
    /// (`GroupDeclarations::asks_for_filters`).
    fn open_filtering(network: &Arc<Network>, policy: SessionPolicy) -> EngineHold<Engine> {
        let mut config = member_config(1, GROUP);
        config.groups[0].declarations = GroupDeclarations::Mapped;
        let session = open_member_under(network, 1, config, policy).expect("the member joins");
        SessionDrive::start_read_task(&*session).expect("the read task starts");
        session
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares a filter");
        session
    }

    /// How many datagrams the session wrote on the group that name [`KEY`]: each an Interest of
    /// its filter, as nothing else it sends names the key.
    fn asked(network: &Network) -> usize {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1 && datagram.windows(KEY.len()).any(|at| at == KEY.as_bytes())
            })
            .count()
    }

    /// One reliable frame of the member's numbered `sn`.
    fn numbered(sn: u64) -> Vec<u8> {
        let put = build_push_literal("demo/gap/put", b"x").expect("a put");
        encode_frame_with_push(sn, put, true)
    }

    /// The member's beacon and its first frame, which make it a member the session knows.
    fn arrive(network: &Network, session: &Engine) {
        let mut datagram = beacon(MEMBER);
        datagram.extend_from_slice(&numbered(0));
        hand_in(network, 1, MEMBER, &datagram);
        until("the member to be known", || {
            session.group_member_zids().len() == 1
        });
    }

    /// Long enough for a read that owed an ask to have made it.
    fn settle() {
        std::thread::sleep(Duration::from_millis(300));
    }

    /// A member whose reliable channel jumps, before anything ended its declarations, is kept
    /// under every mode of `reliable-gap-reconnect`: the frame that jumped and the one after it
    /// reach the session's subscriber with no JOIN awaited. The policy reopens a unicast link, and
    /// a group has none to reopen. Turned red by a group walk that lets the member go for the jump.
    #[test]
    fn a_member_whose_reliable_channel_jumps_is_kept_and_heard_on() {
        for mode in [
            ReliableGapReconnect::Off,
            ReliableGapReconnect::UntilDeclarationsSynced,
            ReliableGapReconnect::UntilDeclarationsSyncedWhenBegun,
            ReliableGapReconnect::Always,
        ] {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_reliable_gap_reconnect(mode)
                .expect("the test build keeps every value of reliable-gap-reconnect in its domain");
            let network = Arc::new(Network::default());
            let session = open_member_under(&network, 1, member_config(1, GROUP), policy)
                .expect("the member joins");
            SessionDrive::start_read_task(&*session).expect("the read task starts");
            let heard = subscribe(&session, "demo/gap/**");
            arrive(&network, &session);
            until(
                format!("{mode:?}: CONTROL: the put before the jump"),
                || heard.lock().unwrap().len() == 1,
            );
            hand_in(&network, 1, MEMBER, &numbered(5));
            hand_in(&network, 1, MEMBER, &numbered(6));
            until(format!("{mode:?}: the puts from the jump on"), || {
                heard.lock().unwrap().len() >= 3
            });
            settle();
            assert_eq!(heard.lock().unwrap().len(), 3, "{mode:?}");
            assert_eq!(
                session.group_member_zids().len(),
                1,
                "{mode:?}: the member is kept"
            );
            SessionDrive::close(&*session);
        }
    }

    /// A member whose reliable channel jumps under `always`, and that beacons on, is asked nothing
    /// again: it was kept, so nothing it declared was retracted. CONTROL: the filter's Interest at
    /// its declaration. Turned red by a jump that lets the member go, whose next beacon asks the
    /// group again.
    #[test]
    fn a_member_whose_reliable_channel_jumps_is_asked_nothing_again() {
        let network = Arc::new(Network::default());
        let session = open_filtering(
            &network,
            under(ReliableGapReconnect::Always, WriteFilterScope::Session),
        );
        until("CONTROL: the filter's Interest at its declaration", || {
            asked(&network) == 1
        });
        arrive(&network, &session);
        hand_in(&network, 1, MEMBER, &numbered(5));
        hand_in(&network, 1, MEMBER, &beacon(MEMBER));
        settle();
        assert_eq!(session.group_member_zids().len(), 1, "the member is kept");
        assert_eq!(asked(&network), 1, "nothing is asked again");
        SessionDrive::close(&*session);
    }

    /// A member that left by its close returns as any first member does, and declares what it
    /// holds to the session as to every new peer: nothing is asked again. Turned red by an
    /// arrival that asks the group again.
    #[test]
    fn a_member_that_closed_and_returns_is_asked_nothing_again() {
        let network = Arc::new(Network::default());
        let session = open_filtering(
            &network,
            under(ReliableGapReconnect::Off, WriteFilterScope::Session),
        );
        until("CONTROL: the filter's Interest at its declaration", || {
            asked(&network) == 1
        });
        arrive(&network, &session);
        let mut close = [0u8; 8];
        let len = encode_multicast_close_into_slice(&mut close).expect("a close");
        hand_in(&network, 1, MEMBER, &close[..len]);
        until("the member to leave", || {
            session.group_member_zids().is_empty()
        });
        hand_in(&network, 1, MEMBER, &beacon(MEMBER));
        until("the member to be known again", || {
            session.group_member_zids().len() == 1
        });
        settle();
        assert_eq!(asked(&network), 1, "a member that closed is asked nothing");
        SessionDrive::close(&*session);
    }
}

/// A member's Interest in what the session declares now, answered from the session's tables in
/// the group's dialect: zenoh-pico's dialects answer it behind a JOIN, with each declaration it
/// asks for and its `DeclareFinal`, and zenoh's answer nothing, as zenoh's router sends a group's
/// member nothing. No read task runs: the test hands each datagram in and reads the session
/// itself, so what the session answers is written before the read returns.
mod member_interest {
    use std::sync::Arc;

    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::SessionApi;
    use wz_capi_port::SessionDrive;
    use wz_session_core::frame_encode::{encode_frame_with_interest, encode_frame_with_push};
    use wz_session_core::interest_build::{
        build_interest_exact, build_interest_final, build_interest_kinds_with_aggregate,
        InterestKinds,
    };
    use wz_session_core::push_build::build_push_literal;
    use wz_session_core::transport_profile::owned::InterestOwned;

    use super::{member_config, open_member, subscribe, Engine, Network, Turns, GROUP, OPENING_MS};
    use crate::tests::group_said::{
        ask, declarations, read_until, said, subscribers_on, Said, ASKING,
    };
    use crate::tests::group_stack::open_member_under;
    use crate::tests::group_wire::{beacon, hand_in};

    /// A session of member 1 that tells the group as `told`.
    fn open_told(network: &Arc<Network>, told: GroupDeclarations) -> super::EngineHold<Engine> {
        let mut config: crate::tests::Stated = member_config(1, GROUP);
        config.groups[0].declarations = told;
        open_member(network, 1, config).expect("the member joins")
    }

    /// In zenoh-pico's dialects a member's Interest is answered behind a JOIN of the session, with
    /// the one subscriber whose key meets the Interest's and the Interest's `DeclareFinal` last.
    /// Turned red by an answer that reads no key (`MemberAsk::meets`: two subscribers), one that
    /// sends no JOIN ahead (`GroupTx::join_ahead`), or one that ends with no Final
    /// (`replay::answer_member`).
    #[test]
    fn a_members_interest_is_answered_from_the_tables_behind_a_join() {
        const INTEREST: u64 = 5;
        for told in [GroupDeclarations::Entities, GroupDeclarations::Mapped] {
            let network = Arc::new(Network::default());
            let session = open_told(&network, told);
            let _asked = subscribe(&session, "demo/answer/a");
            let _other = subscribe(&session, "demo/other/b");
            let since = network.datagrams.lock().unwrap().len();
            ask(
                &network,
                beacon(ASKING),
                subscribers_on(INTEREST, "demo/answer/**"),
            );
            read_until(&session, "the answer's Final", || {
                said(&network, since, Some(INTEREST)).contains(&Said::Final)
            });
            let said = said(&network, since, Some(INTEREST));
            assert_eq!(
                declarations(&said),
                [Said::Subscriber, Said::Final],
                "{told:?}: the one subscriber the key meets, then the Final"
            );
            let first = said.iter().position(|said| *said == Said::Subscriber);
            assert!(
                said.iter().position(|said| *said == Said::Join) < first,
                "{told:?}: a JOIN ahead of the answer, {said:?}"
            );
            SessionDrive::close(&*session);
        }
    }

    /// Hand the session the asking member's beacon with one frame of sequence number 0 behind it
    /// that carries `interests` in order: each after the first written past its own frame's
    /// header and sequence number, a byte each.
    fn ask_in_frame(network: &Network, interests: impl IntoIterator<Item = InterestOwned>) {
        let mut datagram = beacon(ASKING);
        for (at, interest) in interests.into_iter().enumerate() {
            let frame = encode_frame_with_interest(0, interest, true);
            datagram.extend_from_slice(if at == 0 { &frame } else { &frame[2..] });
        }
        hand_in(network, 1, ASKING, &datagram);
    }

    /// What a session of member 1 open under `value` as its `repeated-current-interest`, which
    /// subscribes `keys`, answers `interests`, one frame of the asking member: the declarations of
    /// each of `ids`, read once each has its Final and a few reads more.
    fn answered_in_one_frame(
        value: wz_session_core::policy::RepeatedCurrentInterest,
        keys: &[&'static str],
        interests: impl IntoIterator<Item = InterestOwned>,
        ids: &[u64],
    ) -> Vec<Vec<Said>> {
        let network = Arc::new(Network::default());
        let mut config: crate::tests::Stated = member_config(1, GROUP);
        config.groups[0].declarations = GroupDeclarations::Entities;
        let mut policy = crate::engine::resolve_policy(&config);
        // Both values are in the domain of a build whose policies a document selects.
        policy
            .select_repeated_current_interest(value)
            .expect("a test build admits either value");
        let session = open_member_under(&network, 1, config, policy).expect("the member joins");
        // The session says its JOIN to the member ahead of what it subscribes, so no ask waits for one.
        hand_in(&network, 1, ASKING, &beacon(ASKING));
        SessionDrive::read(&*session, false).expect("the session reads");
        let _subscribed: Vec<_> = keys.iter().map(|key| subscribe(&session, key)).collect();
        let since = network.datagrams.lock().unwrap().len();
        ask_in_frame(&network, interests);
        read_until(&session, "each answer's Final", || {
            ids.iter()
                .all(|id| said(&network, since, Some(*id)).contains(&Said::Final))
        });
        for _ in 0..4 {
            SessionDrive::read(&*session, false).expect("the session reads");
        }
        let answered = ids
            .iter()
            .map(|id| declarations(&said(&network, since, Some(*id))))
            .collect();
        SessionDrive::close(&*session);
        answered
    }

    /// Two CURRENT Interests of one id on one key that one frame of a member carries are answered
    /// as the session's `repeated-current-interest` says: each with its subscriber and its Final
    /// under `answer-each`, as zenoh-pico's multicast session answers, and once under
    /// `answer-once`, the second asking what the first, not begun, asks. Turned red by a group's
    /// read that answers the second under `answer-once` (`OwedAnswer::asks_as_member` passed
    /// over, or `Session::answer_member` answering as it reads), or once under `answer-each`.
    #[test]
    fn two_current_interests_of_one_id_in_a_frame_are_answered_as_the_sessions_policy_says() {
        use wz_session_core::policy::RepeatedCurrentInterest;
        const INTEREST: u64 = 8;
        for value in [
            RepeatedCurrentInterest::AnswerEach,
            RepeatedCurrentInterest::AnswerOnce,
        ] {
            let answered = answered_in_one_frame(
                value,
                &["demo/answer/a"],
                [
                    subscribers_on(INTEREST, "demo/answer/**"),
                    subscribers_on(INTEREST, "demo/answer/**"),
                ],
                &[INTEREST],
            );
            let expected: &[Said] = match value {
                RepeatedCurrentInterest::AnswerEach => {
                    &[Said::Subscriber, Said::Final, Said::Subscriber, Said::Final]
                }
                RepeatedCurrentInterest::AnswerOnce => &[Said::Subscriber, Said::Final],
            };
            assert_eq!(answered, [expected], "{value:?}");
        }
    }

    /// Two CURRENT Interests of one id on two keys that one frame of a member carries are each
    /// answered under `answer-each`, and under `answer-once` the second alone, which takes the
    /// place of the first, not begun: the first's key meets one of the session's two subscribers
    /// and the second's both. Turned red by a group's read that answers as it reads under
    /// `answer-once`, or by an end of the frame that writes nothing put off
    /// (`DirectSink::answer_put_off`, then written only by the row's walk after its step).
    #[test]
    fn the_last_of_two_current_interests_of_one_id_on_two_keys_in_a_frame_is_answered_once() {
        use wz_session_core::policy::RepeatedCurrentInterest;
        const INTEREST: u64 = 8;
        for value in [
            RepeatedCurrentInterest::AnswerEach,
            RepeatedCurrentInterest::AnswerOnce,
        ] {
            let answered = answered_in_one_frame(
                value,
                &["demo/answer/a", "demo/answer/b"],
                [
                    subscribers_on(INTEREST, "demo/answer/a"),
                    subscribers_on(INTEREST, "demo/answer/**"),
                ],
                &[INTEREST],
            );
            let expected: &[Said] = match value {
                RepeatedCurrentInterest::AnswerEach => &[
                    Said::Subscriber,
                    Said::Final,
                    Said::Subscriber,
                    Said::Subscriber,
                    Said::Final,
                ],
                RepeatedCurrentInterest::AnswerOnce => {
                    &[Said::Subscriber, Said::Subscriber, Said::Final]
                }
            };
            assert_eq!(answered, [expected], "{value:?}");
        }
    }

    /// A member's Interest in a key longer than the group's cells keep one is answered whole, as one in a
    /// short key is, under either value of `repeated-current-interest`. The CONTROL is the short one
    /// of the same frame. Turned red by a group that answers with nothing an ask it cannot keep the
    /// key of (`GroupNotes::answer_unkept` not asked), whose member waits for an end that never comes.
    #[test]
    fn a_members_interest_in_a_long_key_is_answered_whole() {
        use wz_session_core::policy::RepeatedCurrentInterest;
        const LONG: u64 = 8;
        const SHORT: u64 = 9;
        let long = std::format!(
            "demo/{}",
            "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES)
        );
        for value in [
            RepeatedCurrentInterest::AnswerEach,
            RepeatedCurrentInterest::AnswerOnce,
        ] {
            let answered = answered_in_one_frame(
                value,
                &["demo/*"],
                [subscribers_on(LONG, &long), subscribers_on(SHORT, "demo/a")],
                &[LONG, SHORT],
            );
            let whole: &[Said] = &[Said::Subscriber, Said::Final];
            assert_eq!(answered, [whole, whole], "{value:?}");
        }
    }

    /// A frame of a member that asks two ids, more than the one answer a group keeps owed, has
    /// each answered once under either value: under `answer-once` the answer put off for the first
    /// is written as the second is read, as the answer owed is gone on with before a new ask, and
    /// the second at the frame's end. Turned red by a put-off ask that finds the group's one answer
    /// owed taken and drops its own (`GroupNotes::put_off_member` counting a dropped reply where
    /// the owed answer was written whole).
    #[test]
    fn a_frame_of_two_ids_has_each_answered_once_where_a_group_keeps_one_answer() {
        use wz_session_core::policy::RepeatedCurrentInterest;
        const FIRST: u64 = 8;
        const SECOND: u64 = 9;
        for value in [
            RepeatedCurrentInterest::AnswerEach,
            RepeatedCurrentInterest::AnswerOnce,
        ] {
            let answered = answered_in_one_frame(
                value,
                &["demo/answer/a"],
                [
                    subscribers_on(FIRST, "demo/answer/**"),
                    subscribers_on(SECOND, "demo/answer/**"),
                ],
                &[FIRST, SECOND],
            );
            let once: &[Said] = &[Said::Subscriber, Said::Final];
            assert_eq!(answered, [once, once], "{value:?}");
        }
    }

    /// A member the session said a JOIN to as it met it has none pushed for an Interest, one that
    /// asks for the future alone, which nothing answers, nor for the end of it; once the member
    /// opens its transport anew at its address, which its JOIN tells by a number it sent before, an
    /// Interest of the same kind has one JOIN pushed. The CONTROL is the JOIN of the meeting.
    /// Turned red by a JOIN pushed ahead of every Interest (`DirectSink::answer_member`), or by an
    /// opening anew taken for a beat (`MulticastDispatcher::meet_join_seated`).
    #[test]
    fn an_interest_has_a_join_pushed_for_a_node_that_heard_none_alone() {
        const INTEREST: u64 = 9;
        let turns = Turns::new(1);
        let network = Arc::new(Network::default());
        let mut config: crate::tests::Stated = member_config(1, GROUP);
        config.groups[0].declarations = GroupDeclarations::Entities;
        // No beacon of the session's own falls inside what the test reads, nor an ask by its lease of
        // the member that answers it none.
        config.groups[0].profile.join_interval_ms = 600_000;
        config.groups[0].profile.lease_ms = 2_400_000;
        let session = turns.open(&network, 1, config).expect("the member joins");
        let _asked = subscribe(&session, "demo/answer/a");
        turns.for_ms(OPENING_MS);
        let joins = |since: usize| {
            let sent = network.datagrams.lock().unwrap();
            // Alone: one goes along with what the session says close behind a meeting.
            let joins = |(_, datagram): &&(u8, Vec<u8>)| {
                let join = wz_session_core::join_decode::read_join(datagram);
                join.is_some_and(|(_, len)| len == datagram.len())
            };
            sent[since..].iter().filter(joins).count()
        };
        let reads = || turns.for_ms(40);
        let since = network.datagrams.lock().unwrap().len();
        hand_in(&network, 1, ASKING, &beacon(ASKING));
        reads();
        assert_eq!(joins(since), 1, "CONTROL: the JOIN of the meeting");
        // Those close behind it are said for no Interest.
        turns.for_ms(OPENING_MS);
        let since = network.datagrams.lock().unwrap().len();
        let asks = || {
            let future = build_interest_exact(
                INTEREST,
                InterestKinds::SUBSCRIBERS,
                false,
                true,
                Some((0, Some("demo/answer/**"))),
            )
            .expect("an Interest");
            hand_in(
                &network,
                1,
                ASKING,
                &encode_frame_with_interest(0, future, true),
            );
            reads();
        };
        asks();
        assert_eq!(joins(since), 0, "it heard the JOIN of the meeting");
        assert_eq!(
            declarations(&said(&network, since, Some(INTEREST))),
            [],
            "the future alone is answered with nothing"
        );
        hand_in(
            &network,
            1,
            ASKING,
            &encode_frame_with_interest(1, build_interest_final(INTEREST), true),
        );
        reads();
        assert_eq!(joins(since), 0, "an Interest's end pushes no JOIN");
        hand_in(&network, 1, ASKING, &beacon(ASKING));
        asks();
        assert_eq!(joins(since), 1, "the node opened its transport anew");
        SessionDrive::close(&*session);
    }

    /// In zenoh's dialects a member's Interest is answered with nothing, no declaration and no
    /// Final, as zenoh's router sends a group's member nothing. CONTROL: a put the asking member
    /// sends behind its Interest reaches the session's subscriber, so the Interest was read.
    /// Turned red by an answer in a dialect that answers none
    /// (`GroupDeclarations::answers_interests`).
    #[test]
    fn a_members_interest_is_answered_with_nothing_in_zenohs_dialects() {
        const INTEREST: u64 = 6;
        for told in [GroupDeclarations::None, GroupDeclarations::Subscribers] {
            let network = Arc::new(Network::default());
            let session = open_told(&network, told);
            let heard = subscribe(&session, "demo/answer/a");
            let since = network.datagrams.lock().unwrap().len();
            ask(
                &network,
                beacon(ASKING),
                subscribers_on(INTEREST, "demo/answer/**"),
            );
            let put = encode_frame_with_push(
                1,
                build_push_literal("demo/answer/a", b"after").expect("a put"),
                true,
            );
            hand_in(&network, 1, ASKING, &put);
            read_until(&session, "CONTROL: the put behind the Interest", || {
                !heard.lock().unwrap().is_empty()
            });
            for _ in 0..4 {
                SessionDrive::read(&*session, false).expect("the session reads");
            }
            assert_eq!(
                declarations(&said(&network, since, Some(INTEREST))),
                [],
                "{told:?}: nothing answers the Interest"
            );
            SessionDrive::close(&*session);
        }
    }

    /// An AGGREGATE Interest is answered entity by entity: each subscriber the key meets, then the
    /// Final, as zenoh-pico's answer reads no AGGREGATE flag. Turned red by one declaration made
    /// for the aggregate.
    #[test]
    fn an_aggregate_interest_is_answered_entity_by_entity() {
        const INTEREST: u64 = 7;
        let network = Arc::new(Network::default());
        let session = open_told(&network, GroupDeclarations::Entities);
        let _first = subscribe(&session, "demo/agg/a");
        let _second = subscribe(&session, "demo/agg/b");
        let since = network.datagrams.lock().unwrap().len();
        let interest = build_interest_kinds_with_aggregate(
            INTEREST,
            InterestKinds::SUBSCRIBERS,
            true,
            false,
            true,
            0,
            Some("demo/agg/**"),
        )
        .expect("an Interest");
        ask(&network, beacon(ASKING), interest);
        read_until(&session, "the answer's Final", || {
            said(&network, since, Some(INTEREST)).contains(&Said::Final)
        });
        assert_eq!(
            declarations(&said(&network, since, Some(INTEREST))),
            [Said::Subscriber, Said::Subscriber, Said::Final]
        );
        SessionDrive::close(&*session);
    }

    /// A member that asks for keyexprs is answered with the session's held keys only where the
    /// group is told them (`GroupDeclarations::Mapped`), ahead of the entities; with `Entities`
    /// the keys are not answered and the entities are, and one that asks for either alone is
    /// answered with those alone. Turned red by keys answered in a dialect that tells the group
    /// none (`GroupDeclarations::declares_keyexprs` not read), or after the entities, or by a kind
    /// the answer's walk reads though it was not asked for (`replay::answer_member`).
    #[test]
    fn keys_are_answered_ahead_of_the_entities_only_where_the_group_is_told_them() {
        const INTEREST: u64 = 8;
        let both = InterestKinds::KEYEXPRS | InterestKinds::SUBSCRIBERS;
        for (told, kinds, answered) in [
            (
                GroupDeclarations::Mapped,
                both,
                &[Said::Keyexpr, Said::Subscriber, Said::Final][..],
            ),
            (
                GroupDeclarations::Mapped,
                InterestKinds::KEYEXPRS,
                &[Said::Keyexpr, Said::Final][..],
            ),
            (
                GroupDeclarations::Mapped,
                InterestKinds::SUBSCRIBERS,
                &[Said::Subscriber, Said::Final][..],
            ),
            (
                GroupDeclarations::Entities,
                both,
                &[Said::Subscriber, Said::Final][..],
            ),
        ] {
            let network = Arc::new(Network::default());
            let session = open_told(&network, told);
            let held = session
                .acquire_keyexpr("demo/keys/k")
                .expect("a session with ids left declares a keyexpr");
            let _subscriber = subscribe(&session, "demo/keys/s");
            let since = network.datagrams.lock().unwrap().len();
            let interest = build_interest_exact(
                INTEREST,
                kinds,
                true,
                false,
                Some((0, Some("demo/keys/**"))),
            )
            .expect("an Interest");
            ask(&network, beacon(ASKING), interest);
            read_until(&session, "the answer's Final", || {
                said(&network, since, Some(INTEREST)).contains(&Said::Final)
            });
            assert_eq!(
                declarations(&said(&network, since, Some(INTEREST))),
                answered,
                "{told:?} asked {kinds:?}"
            );
            held.release(&*session);
            SessionDrive::close(&*session);
        }
    }

    /// A group keeps nothing of a member's FUTURE Interest: a subscriber declared after the answer
    /// reaches the member as every declaration reaches the group, announced, and not as an answer to
    /// the Interest. It holds with `interest-future` and without it. Turned red by a later declaration
    /// that leaves no announcement on the group (`Replays::tell_groups`), or by one sent as an answer
    /// of the Interest. A member of a compressing group learns another from its JOIN and hears it
    /// leave by its Close before any lease runs out, as a member of a plain group does (CONTROL): each
    /// leaves through the group's send place in a batch of its own, the `BatchHeader` in front, as the
    /// group's data does. Turned red by a JOIN or a Close the send place sends bare
    /// (`SendPlace::send_unframed`), which the other member drops. Run under each seed of `SEEDS`,
    /// every member stepped by the test's turns.
    #[test]
    fn a_members_future_interest_is_met_by_the_announcement_of_a_later_declaration() {
        const INTEREST: u64 = 9;
        let network = Arc::new(Network::default());
        let session = open_told(&network, GroupDeclarations::Entities);
        let interest = build_interest_exact(
            INTEREST,
            InterestKinds::SUBSCRIBERS,
            true,
            true,
            Some((0, Some("demo/later/**"))),
        )
        .expect("an Interest");
        let since = network.datagrams.lock().unwrap().len();
        ask(&network, beacon(ASKING), interest);
        read_until(&session, "CONTROL: the answer's Final", || {
            said(&network, since, Some(INTEREST)).contains(&Said::Final)
        });
        let announced = declarations(&said(&network, since, None)).len();
        let _later = subscribe(&session, "demo/later/x");
        read_until(&session, "the later subscriber announced", || {
            declarations(&said(&network, since, None)).len() > announced
        });
        assert_eq!(
            declarations(&said(&network, since, None))[announced..],
            [Said::Subscriber]
        );
        assert_eq!(
            declarations(&said(&network, since, Some(INTEREST))),
            [Said::Final],
            "nothing of the later subscriber answers the Interest"
        );
        SessionDrive::close(&*session);
    }
}
#[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
#[test]
fn a_member_of_a_compressing_group_hears_another_leave_before_its_lease() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        use wz_session_core::wire_const::T_MID_CLOSE;
        for compression in [false, true] {
            let network = Arc::new(Network::default());
            let config = |member| {
                let mut config = member_config(member, GROUP);
                for group in &mut config.groups {
                    group.profile.compression = compression;
                }
                config
            };
            let first = turns.open(&network, 1, config(1)).expect("the first joins");
            let second = turns
                .open(&network, 2, config(2))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);

            SessionDrive::close(&*second);
            // Well inside the lease of ten seconds: the first hears the Close.
            turns.for_ms(100);
            assert!(
                first.group_member_zids().is_empty(),
                "compression {compression}: the first member lost the second by its Close"
            );
            let departure = network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(member, _)| *member == 2)
                .map(|(_, datagram)| datagram.clone())
                .expect("the second sent its Close");
            let written: &[u8] = if compression {
                &[0x00, T_MID_CLOSE, 0x00]
            } else {
                &[T_MID_CLOSE, 0x00]
            };
            assert_eq!(departure, written, "compression {compression}");
            SessionDrive::close(&*first);
        }
    });
}

/// A put stated on a band crosses a group whose members each offer a conduit a priority, in a frame of
/// that band; in a group whose members offer none the same put leaves in a frame of the default band
/// (CONTROL), the one conduit such a group numbers. Turned red by a group whose profile's offer does
/// not reach its send place, which then frames every band as the default one, or its receive, which
/// then drops a frame of another. Run under each seed of `SEEDS`, every member stepped by the test's
/// turns.
#[cfg(feature = "transport-qos")]
#[test]
fn a_put_crosses_a_group_of_conduits_in_a_frame_of_its_band() {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::qos::Priority;

    each_seed(|seed| {
        let turns = Turns::new(seed);
        for (is_qos, band) in [
            (false, Priority::DEFAULT),
            (true, Priority::InteractiveHigh),
        ] {
            let network = Arc::new(Network::default());
            let (first, second) = two_world_members(&turns, &network, |member| {
                let mut config = member_config(member, GROUP);
                for group in &mut config.groups {
                    group.profile.is_qos = is_qos;
                }
                config
            });
            members_know_each_other(&turns, &first, &second);
            let heard = subscribe(&second, "demo/group/**");

            let payload = b"on-its-band";
            let since = network.datagrams.lock().unwrap().len();
            first
                .publish_on_wire_all(
                    "demo/group/a",
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_priority(Priority::InteractiveHigh),
                )
                .expect("a put the group carries");
            turns.until("the second member to hear the put", || {
                heard.lock().unwrap().iter().any(|value| value == payload)
            });
            let bands: Vec<Priority> = network.datagrams.lock().unwrap()[since..]
                .iter()
                .filter(|(member, _)| *member == 1)
                .filter_map(|(_, datagram)| match parse_inbound(datagram) {
                    Ok(InboundFrame::Frame {
                        priority,
                        payload: records,
                        ..
                    }) if records
                        .windows(payload.len())
                        .any(|window| window == payload) =>
                    {
                        Some(priority)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(bands, [band], "conduits offered: {is_qos}");
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        }
    });
}

/// Two members of a compressing group exchange a put, each of its batches behind the
/// `BatchHeader`, and a put whose payload lz4 shortens crosses lz4-compressed (CONTROL: a put of a
/// plain group crosses as it is written). Turned red by a group's data batch the send place offers
/// bare (`SendPlace::offer_batch`), which the other member drops, or a read of the group that does
/// not inflate what it reads. Run under each seed of `SEEDS`, every member stepped by the test's
/// turns.
#[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
#[test]
fn a_put_crosses_a_compressing_group_compressed() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        use wz_session_core::compression::decompress_batch;
        let payload = b"a group batch compresses this, ".repeat(24);
        for compression in [false, true] {
            let network = Arc::new(Network::default());
            let config = |member| {
                let mut config = member_config(member, GROUP);
                for group in &mut config.groups {
                    group.profile.compression = compression;
                }
                config
            };
            let first = turns.open(&network, 1, config(1)).expect("the first joins");
            let second = turns
                .open(&network, 2, config(2))
                .expect("the second joins");
            members_know_each_other(&turns, &first, &second);
            let heard = subscribe(&second, "demo/group/**");

            let since = network.datagrams.lock().unwrap().len();
            world_put(&first, "demo/group/a", &payload);
            turns.until("the second member to hear the put", || {
                heard.lock().unwrap().contains(&payload)
            });
            let sent: Vec<Vec<u8>> = network.datagrams.lock().unwrap()[since..]
                .iter()
                .filter(|(member, _)| *member == 1)
                .map(|(_, datagram)| datagram.clone())
                .collect();
            let carries = |datagram: &[u8]| {
                datagram
                    .windows(payload.len())
                    .any(|window| window == payload.as_slice())
            };
            if compression {
                assert!(
                    !sent.iter().any(|datagram| carries(datagram)),
                    "no batch of a compressing group carries the payload as it is written"
                );
                assert!(
                    sent.iter().any(|datagram| datagram.first() == Some(&0x01)
                        && decompress_batch(datagram, 65_536).is_some_and(|batch| carries(&batch))),
                    "one batch carries the payload lz4-compressed behind its header"
                );
            } else {
                assert!(
                    sent.iter().any(|datagram| carries(datagram)),
                    "CONTROL: a plain group's batch carries the payload as it is written"
                );
            }
            SessionDrive::close(&*second);
            SessionDrive::close(&*first);
        }
    });
}

/// A build that sends only from the slots its links lend refuses a member whose group compresses,
/// whose compressed copy of each batch it could not build, before its stack is asked to join, and
/// opens one whose group does not (CONTROL). Turned red by an open that lets a compressing group
/// through beside `tx-lend-only`.
#[cfg(all(feature = "transport-compression", feature = "tx-lend-only"))]
#[test]
fn a_lend_only_build_refuses_a_member_of_a_compressing_group() {
    let network = Arc::new(Network::default());
    let mut config = member_config(1, GROUP);
    for group in &mut config.groups {
        group.profile.compression = true;
    }
    assert_eq!(
        open_member(&network, 1, config).err(),
        Some(OpenError::CompressionLendOnly)
    );
    assert!(
        network.joined.lock().unwrap().is_empty(),
        "the stack was asked to join nothing"
    );
    let plain =
        open_member(&network, 2, member_config(2, GROUP)).expect("CONTROL: a plain group opens");
    SessionDrive::close(&*plain);
}

/// A group of shared memory: one whose join says the session's transports on it are
/// (`GroupJoin::is_shm`), in a session that holds shared memory. A put of a buffer of shared memory
/// on it, and a get whose value is one, reach every member as the buffer's descriptor, with nothing
/// asked of a member first, as upstream's multicast transport maps every message once it holds a
/// shared-memory context (`io/zenoh-transport/src/multicast/tx.rs` @
/// `if let Some(shm_context) = &self.shm_context {`), and its face reads a member's descriptor; a
/// group that is not one sends the bytes. A test whose member is handed a buffer is ignored under
/// `c-library-form`, whose receive refuses a descriptor (`super::shared_memory`).
#[cfg(feature = "transport-shm")]
mod shared_memory {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::link::RxBytes;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    use wz_shm_host::shm_buffer::IssuedBuffer;

    use super::{
        member_config, open_member, sent_beside_the_reads, until, until_members_know_each_other,
        Engine, Network, GROUP,
    };
    use crate::{CoopConfig, EngineHold, SessionShm};

    /// The bytes the first member writes into the buffer it sends.
    pub(super) const IN_BUFFER: &[u8] = b"over the group in shared memory";

    /// What a member keeps of each payload or value it is handed: its bytes and a share of the
    /// storage they lie in.
    type Kept = Arc<Mutex<Vec<(Vec<u8>, Option<RxBytes>)>>>;

    /// `member`'s config, holding the process's shared memory, its group one of shared memory
    /// where `is_shm`.
    pub(super) fn shm_member(member: u8, is_shm: bool) -> crate::tests::Stated {
        let mut config = member_config(member, GROUP);
        config.groups[0].is_shm = is_shm;
        config.with(|config| CoopConfig {
            shared_memory: Some(SessionShm::of_process()),
            ..config
        })
    }

    /// Two members of a group that is one of shared memory where `is_shm`, each stepped by its
    /// read task, which know each other.
    fn members(is_shm: bool) -> [EngineHold<Engine>; 2] {
        members_of(|member| shm_member(member, is_shm))
    }

    /// Two members of a group, each of `config` of its number, stepped by its read task, which
    /// know each other.
    pub(super) fn members_of(
        config: impl Fn(u8) -> crate::tests::Stated,
    ) -> [EngineHold<Engine>; 2] {
        let network = Arc::new(Network::default());
        let first = open_member(&network, 1, config(1)).expect("the first joins");
        let second = open_member(&network, 2, config(2)).expect("the second joins");
        SessionDrive::start_read_task(&*first).expect("the first's read task starts");
        SessionDrive::start_read_task(&*second).expect("the second's read task starts");
        until_members_know_each_other(&first, &second);
        [first, second]
    }

    /// A buffer holding [`IN_BUFFER`].
    fn buffer() -> Arc<IssuedBuffer> {
        let mut issued = IssuedBuffer::alloc(IN_BUFFER.len()).expect("the host gives a buffer");
        issued.write(IN_BUFFER);
        Arc::new(issued)
    }

    /// What `kept` was handed, once it was, and whether the owner of `issued` then
    /// held it alone; `kept` let go of after.
    fn handed(kept: &Kept, issued: &IssuedBuffer) -> (Vec<Vec<u8>>, bool) {
        until("the second member to be handed the buffer", || {
            !kept.lock().unwrap().is_empty()
        });
        let heard = kept
            .lock()
            .unwrap()
            .iter()
            .map(|(bytes, _)| bytes.clone())
            .collect();
        let alone = issued.is_unique();
        kept.lock().unwrap().clear();
        (heard, alone)
    }

    /// The first member of a group of shared memory where `is_shm` puts a buffer on it, which the
    /// second's subscriber keeps a share of: what it was handed, and whether the owner held the
    /// buffer alone meanwhile.
    fn put_buffer(is_shm: bool) -> (Vec<Vec<u8>>, bool) {
        put_buffer_among(members(is_shm))
    }

    /// [`put_buffer`] among the members `first` and `second` of one group.
    pub(super) fn put_buffer_among(
        [first, second]: [EngineHold<Engine>; 2],
    ) -> (Vec<Vec<u8>>, bool) {
        let kept: Kept = Arc::default();
        let into = kept.clone();
        second
            .declare_entity_on_wire(
                "demo/shm/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock()
                            .unwrap()
                            .push((sample.payload.to_vec(), sample.payload_shared_owned()));
                    }),
                ),
            )
            .expect("a session with ids left declares");
        let issued = buffer();
        sent_beside_the_reads(|| {
            first.publish_shm_on_wire_all(
                "demo/shm/a",
                &WireKey::literal(),
                issued.send_handle(),
                &PublishOptions::put().with_locality(Locality::Remote),
            )
        });
        let seen = handed(&kept, &issued);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
        seen
    }

    /// A buffer put on a group of shared memory reaches the other member as its descriptor: it
    /// hears the bytes the buffer holds, and while it keeps them the owner does not hold the buffer
    /// alone. Turned red by a group's send that puts the bytes on the group
    /// (`GroupTx::publish_shm` passed over), or a group's face that does not read a descriptor
    /// (nothing is heard).
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn a_buffer_put_on_a_group_of_shared_memory_goes_as_its_descriptor() {
        assert_eq!(put_buffer(true), (vec![IN_BUFFER.to_vec()], false));
    }

    /// CONTROL: a buffer put on a group that is not one of shared memory reaches the other member
    /// as its bytes, and the owner holds the buffer alone. Turned red by a group's send that puts a
    /// descriptor on any group.
    #[test]
    fn a_buffer_put_on_a_group_that_is_not_one_of_shared_memory_goes_as_its_bytes() {
        assert_eq!(put_buffer(false), (vec![IN_BUFFER.to_vec()], true));
    }

    /// The first member of a group of shared memory where `is_shm` asks it a get whose value is a
    /// buffer, which the second's queryable keeps a share of: what it was handed, and whether the
    /// owner held the buffer alone meanwhile.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn ask_with_buffer(is_shm: bool) -> (Vec<Vec<u8>>, bool) {
        let [first, second] = members(is_shm);
        let kept: Kept = Arc::default();
        let into = kept.clone();
        second
            .declare_entity_on_wire(
                "demo/shm/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(
                        move |query: &wz_session_core::query_sink::QueryRef<'_>,
                              _,
                              _queryable: wz_capi_port::QblId| {
                            into.lock().unwrap().push((
                                query.payload.unwrap_or_default().to_vec(),
                                query.payload_shared.cloned(),
                            ));
                        },
                    ),
                ),
            )
            .expect("the engine has queryables in this build");
        let issued = buffer();
        let mut opts = wz_session_core::query_options::QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 60_000;
        first
            .get_shm_on_wire(
                "demo/shm/a",
                &WireKey::literal(),
                &opts.ask(),
                issued.send_handle(),
                None,
                wz_capi_port::ReplyCallback::shared(
                    |_: &wz_session_core::reply_sink::ReplyRef<'_>| {},
                ),
            )
            .expect("the get is issued");
        let seen = handed(&kept, &issued);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
        seen
    }

    /// A get whose value is a buffer, asked of a group of shared memory, reaches the other member's
    /// queryable with the buffer's descriptor for its value; the CONTROL is the same get of a group
    /// that is not one, which carries the bytes and leaves the owner holding the buffer alone.
    /// Turned red by a group's leg that asks with the bytes on every group (`GroupFace::ask_shm`
    /// passed over), or one that sends a descriptor on any group.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn a_get_whose_value_is_a_buffer_goes_on_a_group_of_shared_memory_with_its_descriptor() {
        assert_eq!(ask_with_buffer(true), (vec![IN_BUFFER.to_vec()], false));
        assert_eq!(
            ask_with_buffer(false),
            (vec![IN_BUFFER.to_vec()], true),
            "CONTROL: a group that is not one of shared memory"
        );
    }
}

/// A group's `group-tx-coalesce`: what a put leaves open for the puts after it, sent by the next
/// step of a read that waits on the session's wake, and sent at once where no read waits.
#[cfg(wz_tx_coalesce)]
mod tx_coalesce {
    use super::*;
    use crate::CoopLinks;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::policy::{GroupTxCoalesce, SessionPolicy};
    use wz_session_core::qos::CongestionControl;

    /// The payloads put, each told apart in the datagrams that carry it.
    const PUTS: [&[u8]; 3] = [b"coalesce-first", b"coalesce-second", b"coalesce-third"];

    /// Member 1's session under `coalesce`, on a group whose beacons and keep-alives are seconds
    /// apart, so no step of the session's own cadence sends what the puts left open.
    fn open_quiet(network: &Arc<Network>, coalesce: GroupTxCoalesce) -> EngineHold<Engine> {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_group_tx_coalesce(coalesce)
            .expect("the test build keeps every value of group-tx-coalesce in its domain");
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 60_000;
        config.groups[0].profile.join_interval_ms = 10_000;
        super::super::group_stack::open_member_under(network, 1, config, policy)
            .expect("the member joins")
    }

    /// Put `payload` on the group.
    fn put<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
        session: &Session<L, C>,
        payload: &[u8],
    ) {
        let sent = session.publish_on_wire_all(
            "demo/group/coalesce",
            &WireKey::literal(),
            payload,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        assert!(sent.is_ok(), "the put is sent: {sent:?}");
    }

    /// Where in what member 1 sent each of `PUTS` lies, by the datagram and the byte within it,
    /// for those sent yet.
    fn placed(network: &Network) -> Vec<Option<(usize, usize)>> {
        let datagrams = network.datagrams.lock().unwrap();
        let own: Vec<&Vec<u8>> = datagrams
            .iter()
            .filter(|(from, _)| *from == 1)
            .map(|(_, datagram)| datagram)
            .collect();
        PUTS.iter()
            .map(|payload| {
                own.iter().enumerate().find_map(|(index, datagram)| {
                    datagram
                        .windows(payload.len())
                        .position(|at| at == *payload)
                        .map(|byte| (index, byte))
                })
            })
            .collect()
    }

    /// With no read of the session waiting on its wake (none was started), a put with the policy
    /// on leaves as it is made, as with it off: each put is on the group when it returns. Turned
    /// red by a put that leaves its frame open with no read to send it (`GroupTx::coalesces`).
    #[test]
    fn with_no_read_waiting_each_put_leaves_as_it_is_made() {
        let network = Arc::new(Network::default());
        let session = open_quiet(&network, GroupTxCoalesce::On);
        for (made, payload) in PUTS.iter().enumerate() {
            put(&session, payload);
            let placed = placed(&network);
            assert!(
                placed[..=made].iter().all(Option::is_some),
                "put {made} is on the group as it returns: {placed:?}"
            );
        }
        SessionDrive::close(&*session);
    }

    /// Puts made while a read of the session waits on its wake leave in the order they were made:
    /// with the policy off each is on the group as it returns, and with it on none is while the
    /// read waits, and the read, whose wait their frame ends with no time of the clock spent,
    /// writes them in one datagram. The puts are made inside the read's wait, where another
    /// thread's come. Turned red by a put that sends its own frame while a read waits
    /// (`GroupTx::coalesces`), a frame left open that ends no wait (`RowWake::arm` from
    /// `GroupTx::push`), a step that does not send it (`RowSends::tx`), or puts reordered. Run
    /// under each seed of `SEEDS`.
    #[test]
    fn puts_made_while_the_read_waits_leave_in_order_at_its_next_step() {
        use std::cell::RefCell;
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};
        use std::rc::Rc;

        use super::super::sim::{Sim, SimUdpSocket, SESSION_HOST};
        use super::super::world_group::{open_member_under, GROUP_AT};
        use wz_runtime_coop::udp_link::DatagramSocket;

        for coalesce in [GroupTxCoalesce::Off, GroupTxCoalesce::On] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let session = open_member_under(
                    &sim,
                    SESSION_HOST,
                    1,
                    |config| {
                        config.groups[0].profile.lease_ms = 180_000;
                        config.groups[0].profile.join_interval_ms = 60_000;
                        config.idle_wait_ms = 5_000;
                    },
                    |policy| {
                        policy.select_group_tx_coalesce(coalesce).expect(
                            "the test build keeps every value of group-tx-coalesce in its domain",
                        );
                    },
                );
                let at = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 200));
                let ear = SimUdpSocket::bind(SocketAddr::new(at, GROUP_AT.port()))
                    .expect("a host of its own");
                ear.receive_group(GROUP_AT);
                let ear = RefCell::new(ear);
                // The datagrams the group was sent since the last call.
                let heard = Rc::new(move || {
                    let mut buf = vec![0; usize::from(u16::MAX)];
                    let mut heard = Vec::new();
                    while let Ok(Some(got)) = ear.borrow_mut().try_recv(&mut buf) {
                        heard.push(buf[..got.len].to_vec());
                    }
                    heard
                });
                let in_the_calls = Rc::new(RefCell::new(None));
                sim.spend_idle_waits();
                let (putting, hears, kept) =
                    (session.clone(), Rc::clone(&heard), Rc::clone(&in_the_calls));
                sim.beside_idle_wait(
                    || true,
                    move || {
                        for payload in PUTS {
                            put(&*putting, payload);
                        }
                        *kept.borrow_mut() = Some(hears());
                    },
                );
                let started = sim.clock().now_us();
                SessionDrive::read(&*session, false).expect("the session is open");
                let spent = sim.clock().now_us() - started;
                let in_the_calls = in_the_calls
                    .take()
                    .expect("CONTROL: the read waited, and the puts were made in its wait");
                let by_the_read = heard();
                let leaves = if coalesce == GroupTxCoalesce::On {
                    assert!(in_the_calls.is_empty(), "left open for the read");
                    assert_eq!(spent, 0, "the frame ended the read's wait");
                    assert_eq!(by_the_read.len(), 1, "one frame holds the puts");
                    by_the_read
                } else {
                    assert!(by_the_read.is_empty(), "nothing is left for the read");
                    assert_eq!(in_the_calls.len(), PUTS.len(), "a datagram a put");
                    in_the_calls
                };
                let places: Vec<(usize, usize)> = PUTS
                    .iter()
                    .filter_map(|payload| {
                        leaves.iter().enumerate().find_map(|(index, datagram)| {
                            let mut runs = datagram.windows(payload.len());
                            runs.position(|run| run == *payload)
                                .map(|byte| (index, byte))
                        })
                    })
                    .collect();
                assert_eq!(places.len(), PUTS.len(), "{coalesce:?}: every put left");
                assert!(
                    places.windows(2).all(|pair| pair[0] < pair[1]),
                    "{coalesce:?}: in the order they were made: {places:?}"
                );
                SessionDrive::close(&*session);
            });
        }
    }
}

/// A member's calls on two threads, every schedule of them run by the model checker.
#[cfg(all(feature = "model", wz_prepared_puts, feature = "prepared-group-puts"))]
mod searches {
    use super::*;
    use crate::tests::sim::every_schedule;
    use wz_capi_port::{FilteredPut, FilteredWrite};
    use wz_host_sync::model::scope;
    use wz_session_core::publish_options::QosLevels;
    use wz_session_core::qos::CongestionControl;

    /// Puts of one publisher to a member's group on two threads while one of them has its kept put
    /// forgotten and kept again: a read beside the keep finds the slot being written and its put
    /// takes the session, and every put is sent. The thread that keeps runs first by the join, so
    /// a read beside its keep is one preemption away. Turned red by a read that finds no put and
    /// sends none (`Session::put_prepared_group`), or by a keep that leaves the slots as if one
    /// were being written (`HeldPuts::keep_group`); that a read is of one put whole is the slots'
    /// own search (`filter_verdicts::held`).
    #[test]
    fn a_group_put_beside_one_that_keeps_its_slot_again_reads_no_slot_half_written() {
        every_schedule(|_| {
            let network = Arc::new(Network::default());
            let member = open_member(&network, 1, member_config(1, GROUP)).expect("it joins");
            #[cfg(wz_owners)]
            crate::tests::sim::owned_in_the_search(&member);
            let filter = member
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/group/beside",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            // Blocking, so that a put that meets the other's send waits for it and is not dropped.
            let params = PublishOptions::put()
                .with_congestion_control(CongestionControl::Block)
                .plain_put_params()
                .expect("a plain put");
            let facts = crate::tests::facts_of(QosLevels::of_plain(&params));
            let state_way = || {
                member.keep_write_filter_plain(
                    filter,
                    Some((QosLevels::of_plain(&params), WireKey::literal().declared())),
                );
            };
            let bare_put = || {
                assert_eq!(
                    member.put_as_door(
                        filter,
                        b"v",
                        FilteredWrite::Bare(
                            facts,
                            wz_session_core::publish_options::WriteOwn::NONE
                        )
                    ),
                    FilteredPut::Sent(Ok(0))
                );
            };
            state_way();
            bare_put();
            assert!(
                member.prepared_stands(filter),
                "CONTROL: a put is kept before the threads start"
            );
            scope(|threads| {
                let keeper = threads.spawn(|| {
                    state_way();
                    bare_put();
                });
                let beside = threads.spawn(bare_put);
                keeper.join();
                beside.join();
            });
            assert!(
                member.prepared_stands(filter),
                "CONTROL: a put after the way stated again was kept"
            );
            SessionDrive::close(&*member);
        });
    }
}
