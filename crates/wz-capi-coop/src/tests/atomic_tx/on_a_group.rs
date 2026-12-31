// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The all-or-none publish of a session that joins a multicast group: its group is asked for its
//! promise of room as each of its faces is, and sent the put under it, so a put reaches its faces
//! and its groups or none of them. The group is the world's (`tests::world_group`): its socket is
//! full when the test says so, and refuses a datagram, which the group's link keeps
//! (`multicast-send-hold`) or its sender offers again within its wait.

use std::net::{IpAddr, Ipv4Addr};
#[cfg(any(
    feature = "multicast-send-hold",
    all(feature = "app-transport", feature = "multicast-beside-unicast")
))]
use std::sync::atomic::Ordering;

#[cfg(any(feature = "multicast-send-hold", feature = "app-transport"))]
use wz_capi_port::FanoutError;
use wz_runtime_coop::ClockSource;

use super::super::sim::{each_seed, Beside, Sim, SESSION_HOST};
use super::super::world_group::{open_member_under, MemberEngine, GROUP_AT};
use super::super::{longer_than_a_ring, SHORT_BATCH};
use super::{counting, heard_by, hearing, put_all_or_none, WAIT_US};
use crate::EngineHold;

/// How long a droppable put of the session that puts waits for room.
const DROP_WAIT_US: u64 = 1_000;

/// A member of the world's group, stepped by the world's turns.
struct Member {
    /// Let go of before the session closes.
    _turned: Beside,
    session: EngineHold<MemberEngine>,
}

impl core::ops::Deref for Member {
    type Target = MemberEngine;

    fn deref(&self) -> &MemberEngine {
        &self.session
    }
}

/// The session that puts: a member whose policy admits the all-or-none form, writing each message
/// as it is sent, listening on a port of its own where `listens`. Its group's link keeps a datagram
/// its full socket refuses where `keeps`, a session of a build with `multicast-send-hold`.
fn sender(sim: &Sim, listens: bool, keeps: bool) -> Member {
    // A wait for the room of a group's link names no wait of the link's, and is a sleep of a tick.
    sim.spend_idle_waits();
    let session = open_member_under(
        sim,
        SESSION_HOST,
        0xa1,
        |config| {
            if listens {
                config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]);
            }
            config.batch_size = u16::try_from(SHORT_BATCH).expect("a batch a wire length holds");
            config.groups[0].profile.batch_size = config.batch_size;
            config.tx_queue.wait_before_close_us = WAIT_US;
            config.tx_queue.wait_before_drop_us = DROP_WAIT_US;
            config.tx_queue.batching = false;
            config.tx_queue.no_progress_us = None;
            config.tx_queue.expiry_keeps_session = true;
        },
        |policy| {
            policy
                .select_multi_route_atomic_tx(wz_session_core::policy::MultiRouteAtomicTx::On)
                .expect("the test build's domain holds every value");
            #[cfg(feature = "admission-retry")]
            policy
                .select_publisher_admission_retry(
                    wz_session_core::policy::PublisherAdmissionRetry::On,
                )
                .expect("the test build's domain holds every value");
            #[cfg(feature = "link-sets")]
            policy
                .select_entity_link_restriction(wz_session_core::policy::EntityLinkRestriction::On)
                .expect("the test build's domain holds every value");
            let holds = if keeps {
                wz_session_core::policy::MulticastSendHold::On
            } else {
                wz_session_core::policy::MulticastSendHold::Off
            };
            policy
                .select_multicast_send_hold(holds)
                .expect("a session keeps in a build that carries the hold");
        },
    );
    Member {
        _turned: sim.beside(&session),
        session,
    }
}

/// Another member of the group, which has heard `sender` on it: a member drops what a session whose
/// JOIN it has not heard sends, and one that states another batch size is never admitted.
fn receiver(sim: &Sim, sender: &Member) -> Member {
    let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));
    let session = open_member_under(
        sim,
        host,
        0xb2,
        |config| {
            let profile = &mut config.groups[0].profile;
            profile.batch_size = u16::try_from(SHORT_BATCH).expect("a batch a wire length holds");
        },
        // What it owes the group while the group has no room is kept, and holds it from nothing.
        |policy| {
            #[cfg(feature = "multicast-send-hold")]
            policy
                .select_multicast_send_hold(wz_session_core::policy::MulticastSendHold::On)
                .expect("the test build's domain holds every value");
            #[cfg(not(feature = "multicast-send-hold"))]
            let _ = policy;
        },
    );
    let member = Member {
        _turned: sim.beside(&session),
        session,
    };
    let ready = counting(&member, "lab/ready");
    sim.turns_with_time(10, "the member to hear the session that puts", || {
        let _ = put_all_or_none(&**sender, "lab/ready", b"ready");
        heard_by(core::slice::from_ref(&ready)) > vec![0]
    });
    member
}

/// An all-or-none put longer than the group's link holds goes on to the end of its chain once the
/// group took its first frame, past the put's own deadline, and the member hears it whole and
/// once. CONTROL: the put waited until the group's socket had room again. Turned red by a put whose
/// deadline is still its own once it began a chain on a group (`SendWait::go_to_the_end`).
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_begun_all_or_none_put_goes_on_to_its_end_on_a_group() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let sender = sender(&sim, false, true);
        let member = receiver(&sim, &sender);
        let long = longer_than_a_ring();
        let heard = hearing(&member, "lab/long", &long);
        sim.turns_to_rest();
        let clock = sim.clock();
        let over_us = clock.now_us() + 3 * WAIT_US;
        sim.fill_group_for(GROUP_AT, 3 * WAIT_US);
        assert_eq!(put_all_or_none(&*sender, "lab/long", &long), Ok(0));
        assert!(
            clock.now_us() >= over_us,
            "CONTROL: the put still waited once its deadline was over"
        );
        sim.turns_until("the member to hear the put whole", || {
            heard.load(Ordering::SeqCst) == 1
        });
        sim.turns_to_rest();
        assert_eq!(heard.load(Ordering::SeqCst), 1, "once");
    });
}

/// A put that finds the group's link keeping the rest of an all-or-none put, whose sender alone may
/// go on with it, waits for it to end no longer than its own class waits for room, and is told that
/// its wait was spent, or dropped, only then. The all-or-none put goes on to its end behind it.
/// Turned red by a put sent behind the kept chain without its wait (`Session::groups_until_room`),
/// which is refused with no time gone.
#[cfg(all(feature = "multicast-send-hold", wz_face_places, wz_behind_waiters))]
#[test]
fn a_put_behind_a_begun_all_or_none_put_waits_its_own_wait() {
    use std::sync::Arc;

    use wz_capi_port::WireKey;
    use wz_host_sync::Mutex;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    for (congestion, wait_us) in [
        (CongestionControl::Block, WAIT_US),
        (CongestionControl::Drop, DROP_WAIT_US),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let sender = sender(&sim, false, true);
            let member = receiver(&sim, &sender);
            let long = longer_than_a_ring();
            let heard = hearing(&member, "lab/long", &long);
            sim.turns_to_rest();
            sim.fill_group_for(GROUP_AT, 3 * WAIT_US);
            let told = Arc::new(Mutex::new(None));
            let (beside, session) = (Arc::clone(&told), EngineHold::downgrade(&sender.session));
            let clock = sim.clock();
            sender.takes.found_no_room.set(Box::new(move || {
                let session = session.upgrade().expect("the session that puts");
                let options = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion);
                let began_us = clock.now_us();
                let put =
                    session.publish_on_wire_all("lab/beside", &WireKey::literal(), b"v", &options);
                let took_us = clock.now_us() - began_us;
                *beside.lock() = Some((put, took_us));
            }));
            assert_eq!(put_all_or_none(&*sender, "lab/long", &long), Ok(0));
            let (put, took_us) = told
                .lock()
                .take()
                .expect("CONTROL: the put to every link or none found no room past its first");
            if congestion == CongestionControl::Block {
                assert_eq!(put, Err(FanoutError::Expired), "{congestion:?}");
            }
            assert!(
                (wait_us..wait_us + DROP_WAIT_US).contains(&took_us),
                "{congestion:?}: waited {took_us} us"
            );
            sim.turns_until("the member to hear the put whole", || {
                heard.load(Ordering::SeqCst) == 1
            });
        });
    }
}

/// A declaration made behind a begun all-or-none put waits for none of the group's room, as the group
/// is owed what it had no room for: its leg would keep the turn of every change after it, the
/// session's reader's among them. A get, whose query is told once, waits there as a blocking put does,
/// with the group's place let go of, and no longer than to its own deadline: with no room by the end
/// of either wait it is refused by its call, as one no link took. CONTROL: the put found no room past
/// its first datagram, so both came behind it. Turned red by a plan's leg that waits at its turn
/// (`Session::write_leg`), by a get's query dropped with nothing waited or waited for past its get
/// (`Session::rest_for_group`), or by a get answered as asked that the group had no room for
/// (`GroupAsked::NoRoom`).
#[cfg(all(
    feature = "multicast-send-hold",
    feature = "query",
    wz_plans,
    wz_behind_waiters
))]
#[test]
fn a_get_behind_a_begun_all_or_none_put_waits_for_the_groups_room_and_a_declaration_for_none() {
    use std::sync::Arc;

    use wz_capi_port::{GetOf, GetOrder, ReplyCallback, WireKey};
    use wz_host_sync::Mutex;
    use wz_session_core::locality::Locality;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    /// Within the group's wait.
    const SHORT_MS: u32 = 50;
    for asks in [None, Some(0), Some(SHORT_MS)] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let sender = sender(&sim, false, true);
            let member = receiver(&sim, &sender);
            let long = longer_than_a_ring();
            let heard = hearing(&member, "lab/long", &long);
            sim.turns_to_rest();
            sim.fill_group_for(GROUP_AT, 3 * WAIT_US);
            let told = Arc::new(Mutex::new(None));
            let (beside, session) = (Arc::clone(&told), EngineHold::downgrade(&sender.session));
            let clock = sim.clock();
            sender.takes.found_no_room.set(Box::new(move || {
                let session = session.upgrade().expect("the session that puts");
                let began_us = clock.now_us();
                if let Some(timeout_ms) = asks {
                    let mut opts = QueryOptions::get();
                    if timeout_ms != 0 {
                        opts.timeout_ms = timeout_ms;
                    }
                    opts.allowed_destination = Locality::Remote;
                    let issued = session.issue_get(
                        &GetOrder::plain(
                            "lab/asked",
                            &WireKey::literal(),
                            GetOf::Query(opts.ask()),
                        ),
                        None,
                        ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                    );
                    assert_eq!(
                        issued,
                        Err(wz_capi_port::Refusal::Unavailable),
                        "a get of {timeout_ms} ms"
                    );
                } else {
                    let _ = counting(&session, "lab/told");
                }
                *beside.lock() = Some(clock.now_us() - began_us);
            }));
            assert_eq!(put_all_or_none(&*sender, "lab/long", &long), Ok(0));
            let took_us = told
                .lock()
                .take()
                .expect("CONTROL: the put to every link or none found no room past its first");
            let short_us = u64::from(SHORT_MS) * 1_000;
            let waits = match asks {
                None => 0..1,
                Some(0) => WAIT_US..WAIT_US + DROP_WAIT_US,
                Some(_) => short_us..short_us + DROP_WAIT_US,
            };
            assert!(
                waits.contains(&took_us),
                "asks {asks:?}: waited {took_us} us"
            );
            sim.turns_until("the member to hear the put whole", || {
                heard.load(Ordering::SeqCst) == 1
            });
        });
    }
}

/// An all-or-none put begun on a group whose socket takes nothing for a whole lease is cut there:
/// its caller is told that its wait ran out, the drop is counted, the member hears nothing of it,
/// and the group carries the put after it. Turned red by a cut that closes the group's session, by
/// a chain left in the link, behind which no later put leaves, or by a put answered as sent.
#[cfg(feature = "multicast-send-hold")]
#[test]
fn an_all_or_none_put_a_group_takes_no_more_of_is_cut_and_the_group_goes_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let sender = sender(&sim, false, true);
        let member = receiver(&sim, &sender);
        let long = longer_than_a_ring();
        let cut = counting(&member, "lab/long");
        let after = counting(&member, "lab/after");
        sim.turns_to_rest();
        #[cfg(feature = "link-facts")]
        let lost = || {
            wz_capi_port::SessionApi::session_link_counts(&*sender.session).messages_lost_this_life
        };
        #[cfg(feature = "link-facts")]
        let before = lost();
        sim.fill_group(GROUP_AT);
        assert_eq!(
            put_all_or_none(&*sender, "lab/long", &long),
            Err(FanoutError::Expired)
        );
        #[cfg(feature = "link-facts")]
        assert_eq!(lost(), before + 1, "the cut put is counted");
        sim.drain_group(GROUP_AT);
        sim.turns_with_time(10, "the member to hear the put after the cut one", || {
            let _ = put_all_or_none(&*sender, "lab/after", b"after");
            after.load(Ordering::SeqCst) > 0
        });
        assert_eq!(cut.load(Ordering::SeqCst), 0, "nothing of the cut put");
    });
}

/// The policy of a session that admits the all-or-none form and states `unsent`.
#[cfg(feature = "app-transport")]
fn atomic_stating(
    unsent: wz_session_core::policy::SendWithoutLink,
) -> wz_session_core::policy::SessionPolicy {
    let mut policy = super::atomic_policy();
    policy
        .select_send_without_link(unsent)
        .expect("the test build's domain holds every value");
    policy
}

/// An all-or-none put on a group whose link was lost answers the loss where the session states
/// `send-without-link = refuse`, as every put on it does, is answered as sent under `accept`, and
/// leaves nowhere under either. CONTROL: the same put before the loss, which the group's stack is
/// handed. Turned red by a lost group that takes no part in the put whatever the session states
/// (`Session::no_group_part`), under which the caller is never told of the loss, or by one that ends
/// it whatever the session states.
#[cfg(feature = "app-transport")]
#[test]
fn an_all_or_none_put_on_a_lost_group_answers_the_loss() {
    use std::sync::Arc;

    use wz_session_core::policy::SendWithoutLink;

    use super::super::group_stack::{member_config, Network, Turns, GROUP};

    for (unsent, told) in [
        (SendWithoutLink::Refuse, Err(FanoutError::LinkLost)),
        (SendWithoutLink::Accept, Ok(0)),
    ] {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(1, GROUP);
            let member = turns
                .open_under(&network, 1, config, atomic_stating(unsent))
                .expect("the member joins");
            let sent = || network.datagrams.lock().unwrap().len();
            turns.until("the group to be up", || network.beacons_of(1) > 0);
            let before = sent();
            assert_eq!(put_all_or_none(&member, "lab/lost", b"v"), Ok(0));
            assert_eq!(sent(), before + 1, "CONTROL: the group took the put");
            network.cut_off(1);
            let at_the_cut = sent();
            turns.until("the put to meet the lost link", || {
                put_all_or_none(&member, "lab/lost", b"v") == told
            });
            for turn in 0..4 {
                assert_eq!(
                    put_all_or_none(&member, "lab/lost", b"v"),
                    told,
                    "{unsent:?}, after {turn} turns"
                );
                turns.turn();
            }
            assert_eq!(sent(), at_the_cut, "{unsent:?}: nothing left");
            wz_capi_port::SessionDrive::close(&*member);
        });
    }
}

/// An all-or-none put made once a lost group is joined again and before the new join's first JOIN
/// leaves is answered as one on the lost group is. CONTROL: nothing leaves on the full stack. Turned
/// red by a group joined again that takes no part in the put (`Session::group_part`).
#[cfg(feature = "app-transport")]
#[test]
fn an_all_or_none_put_before_the_first_join_of_a_group_joined_again_answers_the_loss() {
    use std::sync::Arc;

    use wz_session_core::policy::SendWithoutLink;

    use super::super::group_stack::{member_config, Network, Turns, GROUP};

    for (unsent, told) in [
        (SendWithoutLink::Refuse, Err(FanoutError::LinkLost)),
        (SendWithoutLink::Accept, Ok(0)),
    ] {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(1, GROUP).under(crate::tests::rejoined_after(100));
            let member = turns
                .open_under(&network, 1, config, atomic_stating(unsent))
                .expect("the member joins");
            turns.until("the group to be up", || network.beacons_of(1) > 0);
            assert_eq!(put_all_or_none(&member, "lab/again", b"v"), Ok(0));
            network.full.lock().unwrap().push(1);
            network.cut(1);
            let sent = || network.datagrams.lock().unwrap().len();
            let at_the_cut = sent();
            turns.until("the group to be joined again", || network.joins_of(1) > 1);
            for turn in 0..4 {
                assert_eq!(
                    put_all_or_none(&member, "lab/again", b"v"),
                    told,
                    "{unsent:?}, after {turn} turns"
                );
                turns.turn();
            }
            assert_eq!(network.joins_of(1), 2, "CONTROL: in the one join");
            assert_eq!(sent(), at_the_cut, "CONTROL: nothing left");
            network.full.lock().unwrap().clear();
            wz_capi_port::SessionDrive::close(&*member);
        });
    }
}

/// An all-or-none put no join of its group carries is counted lost once where it is answered as sent:
/// before the first JOIN left, which a full stack holds back, once the group's link was lost, and
/// before the JOIN of the join after that left. CONTROL: nothing leaves. Run under each seed of
/// `SEEDS`.
#[cfg(all(feature = "app-transport", feature = "session-counts"))]
#[test]
fn an_all_or_none_put_no_join_of_the_group_carries_is_counted_lost() {
    use std::sync::Arc;

    use wz_session_core::policy::SendWithoutLink;

    use super::super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};

    /// The puts made of each state of the group, a turn after each.
    const PUTS: u64 = 4;

    let lost = |member: &WorldMember| {
        let counts = member.session_counts();
        counts.expect("the session is open").messages_lost
    };
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.full.lock().unwrap().push(1);
        let config = member_config(1, GROUP).under(crate::tests::rejoined_after(100));
        let member = turns
            .open_holding_under(
                &network,
                1,
                config,
                atomic_stating(SendWithoutLink::Accept),
                crate::OpenKeyIds::none(),
            )
            .expect("the member joins");
        let puts = |of: &str| {
            let before = lost(&member);
            for nth in 1..=PUTS {
                assert_eq!(
                    put_all_or_none(&member, "lab/unjoined", b"v"),
                    Ok(0),
                    "{of}"
                );
                assert_eq!(lost(&member), before + nth, "{of}, put {nth}");
                turns.turn();
            }
        };
        puts("before the first JOIN left");
        assert_eq!(network.beacons_of(1), 0, "CONTROL: no JOIN left");
        network.full.lock().unwrap().clear();
        network.writable(1);
        turns.until("the group to be up", || network.beacons_of(1) > 0);
        network.full.lock().unwrap().push(1);
        let sent = || network.datagrams.lock().unwrap().len();
        let at_the_cut = sent();
        network.cut(1);
        puts("once the join was lost");
        turns.until("the group to be joined again", || network.joins_of(1) > 1);
        puts("before the JOIN of the next join left");
        assert_eq!(network.joins_of(1), 2, "CONTROL: in the one join");
        assert_eq!(sent(), at_the_cut, "CONTROL: nothing left");
        wz_capi_port::SessionDrive::close(&*member);
    });
}

/// An all-or-none put of a session in two groups, the link of one of which was lost, answers the
/// loss and is not sent to the other either where the session states `send-without-link = refuse`,
/// while the lost link's row still stands and once a step let go of it. Under `accept` the lost
/// group is none the put goes to, as a lost face is, and the other is sent it. CONTROL: the same put
/// before the loss is sent to both. Turned red by a lost group that takes no part in the asking
/// under `refuse`, or that ends the put under `accept` (`GroupTx::promise_put`,
/// `Session::no_group_part`).
#[cfg(all(feature = "app-transport", feature = "multicast-beside-unicast"))]
#[test]
fn an_all_or_none_put_a_lost_group_ends_is_sent_to_no_other_group() {
    use std::sync::Arc;

    use wz_capi_port::group::GroupJoin;
    use wz_capi_port::WireKey;
    use wz_session_core::app_link_table::ProgramEvent;
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::SendWithoutLink;
    use wz_session_core::publish_options::PublishOptions;

    use super::super::group_stack::{member_config, Network, Turns, GROUP};

    /// The second group, on a port of its own.
    const SECOND: &str = "udp/239.7.7.7:7448#iface=lan7";

    for (unsent, told) in [
        (SendWithoutLink::Refuse, Err(FanoutError::LinkLost)),
        (SendWithoutLink::Accept, Ok(0)),
    ] {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(1, GROUP);
            let first = config.groups[0].clone();
            let second = GroupJoin {
                endpoint: SECOND.to_owned(),
                slot: LinkSlot::group(1),
                ..first.clone()
            };
            let member = turns
                .open_under(
                    &network,
                    1,
                    config.joining(vec![first, second]),
                    atomic_stating(unsent),
                )
                .expect("the member joins both");
            let sent = || network.datagrams.lock().unwrap().len();
            turns.until("both groups to be up", || network.beacons_of(1) > 1);
            let before = sent();
            assert_eq!(put_all_or_none(&member, "lab/lost", b"v"), Ok(0));
            assert_eq!(sent(), before + 2, "CONTROL: both groups took the put");
            network.refusals.store(usize::MAX, Ordering::SeqCst);
            let (link, transport) = {
                let joined = network.joined.lock().unwrap();
                let last = joined.last().expect("two groups were joined");
                // SAFETY: the member's session stands, and its transport with it.
                let transport = unsafe { last.transport.hold() };
                (last.link, transport.expect("the member's transport"))
            };
            transport
                .event(link, ProgramEvent::Closed)
                .expect("the group's link is lost");
            // A plain put meets the end on the lost link, before any step has read it.
            let plain = || {
                let plain = PublishOptions::put().with_locality(Locality::Remote);
                let before = sent();
                let _ = member.publish_on_wire_all("lab/lost", &WireKey::literal(), b"v", &plain);
                assert_eq!(sent(), before + 1, "CONTROL: the other group is up");
            };
            plain();
            for stepped in [false, true] {
                if stepped {
                    turns.turn();
                }
                let before = sent();
                assert_eq!(
                    put_all_or_none(&member, "lab/lost", b"v"),
                    told,
                    "{unsent:?}, stepped {stepped}"
                );
                assert_eq!(
                    sent(),
                    before + usize::from(told.is_ok()),
                    "{unsent:?}, stepped {stepped}: the other group"
                );
            }
            plain();
            wz_capi_port::SessionDrive::close(&*member);
        });
    }
}

/// The group beside a face the session's port took.
#[cfg(feature = "multicast-beside-unicast")]
mod beside_a_face {
    use super::super::super::sim::HandedSession;
    use super::super::client_on;
    use super::*;

    /// Whether the group's link of the session that puts keeps a datagram its full socket refuses,
    /// for each a session of the build may state.
    const KEEPS: &[bool] = if cfg!(feature = "multicast-send-hold") {
        &[false, true]
    } else {
        &[false]
    };

    /// A client on the host `10.0.0.3` that dialled the port of `sender`.
    fn client(sim: &Sim, sender: &Member) -> HandedSession {
        let endpoint = crate::tests::listened(&**sender)
            .pop()
            .expect("one port is bound");
        client_on(sim, &**sender, &endpoint, 3, 1)
    }

    /// An all-or-none put to a face and a group whose socket is full reaches neither, whether the
    /// group's link keeps what the socket refuses, its own queue full too, or keeps nothing, and is
    /// answered as a put dropped, lost once, on the group's link, but for one whose retry is spent,
    /// which its caller is refused and is lost nowhere. Once the group has room the next
    /// reaches both, which is the
    /// CONTROL that the group was all that held it back. Turned red by a group whose want of room is
    /// read as no part in the put (`Session::promise_groups`), under which the face hears the first.
    #[test]
    fn an_all_or_none_put_to_a_full_group_reaches_no_face_either() {
        each_seed(|seed| {
            for &keeps in KEEPS {
                let sim = Sim::new(seed);
                let sender = sender(&sim, true, keeps);
                let member = receiver(&sim, &sender);
                let client = client(&sim, &sender);
                let heard = [counting(&client, "lab/all"), counting(&member, "lab/all")];
                sim.turns_to_rest();
                sim.fill_group_for(GROUP_AT, u64::MAX);
                #[cfg(feature = "multicast-send-hold")]
                if keeps {
                    fill_the_groups_link(&sender);
                }
                #[cfg(feature = "link-facts")]
                let lost = || {
                    wz_capi_port::SessionApi::session_link_counts(&*sender.session)
                        .messages_lost_this_life
                };
                #[cfg(feature = "link-facts")]
                let before = lost();
                let answer = put_all_or_none(&*sender, "lab/all", b"first");
                #[cfg(feature = "link-facts")]
                assert_eq!(lost(), before + 1, "keeps {keeps}: lost on the group");
                // One that asked again is refused to its caller, whose it is still.
                #[cfg(all(feature = "admission-retry", feature = "link-facts"))]
                {
                    let retry = wz_session_core::admission_retry::AdmissionRetry::new(3, 1_000);
                    let again = super::super::all_or_none()
                        .with_admission_retry(retry.expect("further passes"));
                    let literal = wz_capi_port::WireKey::literal();
                    assert_eq!(
                        sender.publish_on_wire_all("lab/all", &literal, b"again", &again),
                        Err(FanoutError::RetrySpent),
                        "keeps {keeps}"
                    );
                    assert_eq!(lost(), before + 1, "keeps {keeps}: its caller's still");
                }
                sim.fill_group_for(GROUP_AT, 0);
                sim.turns_to_rest();
                assert_eq!(
                    (answer, heard_by(&heard)),
                    (Ok(0), vec![0, 0]),
                    "keeps {keeps}: neither"
                );
                assert_eq!(put_all_or_none(&*sender, "lab/all", b"second"), Ok(0));
                sim.turns_to_rest();
                assert_eq!(heard_by(&heard), [1, 1], "keeps {keeps}: both");
            }
        });
    }

    /// More droppable puts than the link of `sender`'s group holds, its socket full: it keeps as many
    /// as it holds, and drops the rest.
    #[cfg(feature = "multicast-send-hold")]
    fn fill_the_groups_link(sender: &Member) {
        use wz_capi_port::WireKey;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::qos::CongestionControl;

        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop);
        for _ in 0..super::super::FILLS {
            let _ = sender.publish_on_wire_all("lab/fill", &WireKey::literal(), b"fill", &options);
        }
    }

    /// An all-or-none put that leaves in fragments reaches the face and the group, each whole and
    /// once: of two batches, and longer than either link holds. Turned red by a chain given up where
    /// the group's link has no more room for it, or by a group sent the put again by the pass after
    /// the one that sent it (`LinkLeg::send_under_promise_at`).
    #[test]
    fn an_all_or_none_put_in_fragments_reaches_the_face_and_the_group_once() {
        each_seed(|seed| {
            for &keeps in KEEPS {
                let sim = Sim::new(seed);
                let sender = sender(&sim, true, keeps);
                let member = receiver(&sim, &sender);
                let client = client(&sim, &sender);
                for payload in [vec![b'x'; 2 * SHORT_BATCH], longer_than_a_ring()] {
                    let heard = [
                        hearing(&client, "lab/all", &payload),
                        hearing(&member, "lab/all", &payload),
                    ];
                    sim.turns_to_rest();
                    assert_eq!(put_all_or_none(&*sender, "lab/all", &payload), Ok(0));
                    sim.turns_until("both to hear the put whole", || heard_by(&heard) == [1, 1]);
                    sim.turns_to_rest();
                    assert_eq!(heard_by(&heard), [1, 1], "keeps {keeps}: once");
                }
            }
        });
    }

    /// The room the group's socket promised an all-or-none put is taken by another sender before
    /// the group is sent it: the put waits for the socket and reaches the group all the same, as it
    /// left on the face by then. CONTROL: the clock ran on for the wait.
    #[test]
    fn an_all_or_none_put_whose_groups_room_was_taken_since_waits_for_it() {
        const FULL_US: u64 = 5_000;
        each_seed(|seed| {
            for &keeps in KEEPS {
                let sim = std::rc::Rc::new(Sim::new(seed));
                let sender = sender(&sim, true, keeps);
                let member = receiver(&sim, &sender);
                let client = client(&sim, &sender);
                let heard = [counting(&client, "lab/all"), counting(&member, "lab/all")];
                sim.turns_to_rest();
                let clock = sim.clock();
                let (world, began_us) = (std::rc::Rc::downgrade(&sim), clock.now_us());
                let mut taken = false;
                sim.beside_stream_writes(move || {
                    if !core::mem::replace(&mut taken, true) {
                        let world = world.upgrade().expect("the world outlives the put");
                        world.fill_group_for(GROUP_AT, FULL_US);
                    }
                });
                assert_eq!(put_all_or_none(&*sender, "lab/all", b"v"), Ok(0));
                assert!(
                    keeps || clock.now_us() >= began_us + FULL_US,
                    "CONTROL: the put waited for the group's room"
                );
                sim.turns_with_time(1, "both to hear the put", || heard_by(&heard) == [1, 1]);
            }
        });
    }

    /// An all-or-none put limited to the face's link goes to no group, and a full group holds it
    /// back from nothing. Turned red by a promise asked of a group the put's set leaves out.
    #[cfg(feature = "link-sets")]
    #[test]
    fn an_all_or_none_put_limited_to_the_faces_link_asks_no_group() {
        use wz_capi_port::WireKey;
        use wz_session_core::link_restriction::{LinkRestriction, LISTENER_SLOTS};

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let sender = sender(&sim, true, false);
            let member = receiver(&sim, &sender);
            let client = client(&sim, &sender);
            let heard = [counting(&client, "lab/all"), counting(&member, "lab/all")];
            sim.turns_to_rest();
            sim.fill_group_for(GROUP_AT, u64::MAX);
            let port = LinkRestriction::only([LISTENER_SLOTS.start]).expect("one slot");
            assert_eq!(
                sender.publish_on_wire_all(
                    "lab/all",
                    &WireKey::literal(),
                    b"v",
                    &super::super::all_or_none().with_links(port),
                ),
                Ok(0)
            );
            sim.fill_group_for(GROUP_AT, 0);
            sim.turns_until("the client to hear the put", || heard_by(&heard) == [1, 0]);
            sim.turns_to_rest();
            assert_eq!(heard_by(&heard), [1, 0], "the group took none of it");
        });
    }
}

/// An all-or-none put beside another put of its session's on a second thread, a drawn sample of
/// their schedules run by the model checker (`sim::drawn_schedules`).
#[cfg(all(feature = "model", feature = "threads", feature = "app-transport"))]
mod searches {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, WireKey};
    use wz_host_sync::model::scope;
    use wz_host_sync::{Condvar, Mutex};
    use wz_runtime_posix::host;
    use wz_session_core::app_link_table::{
        AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
    };
    use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::wire_const::T_MID_FRAGMENT;

    use super::super::super::app_links;
    use super::super::super::group_stack::{member_config, Engine, GROUP};
    use super::super::super::sim::drawn_schedules_of_the_host;
    use super::super::{all_or_none, atomic_policy};
    use super::*;

    /// The socket of a member's group, its state under the lock the search sees: where `narrow`, it
    /// takes one datagram and no other until [`Self::drained`] makes room, as a socket whose network
    /// card sends what it holds.
    #[derive(Default)]
    struct Room {
        now: Mutex<RoomNow>,
        changed: Condvar,
    }

    #[derive(Default)]
    struct RoomNow {
        narrow: bool,
        full: bool,
        refused: bool,
        over: bool,
        link: Option<LinkHandle>,
        /// Of each datagram the socket took, in order, whether it is a fragment.
        fragments: Vec<bool>,
        /// How many of them name each of [`TOLD`].
        told: [usize; 2],
    }

    /// The keys of what a session declares beside a put, and of what it takes back there.
    const TOLD: [&str; 2] = ["lab/told", "lab/gone"];

    impl Room {
        /// Make room each time a datagram was refused, telling the session, until the puts are over.
        fn drained(&self, transport: &AppTransport) {
            loop {
                let mut now = self.now.lock();
                while !now.refused && !now.over {
                    now = self.changed.wait(now);
                }
                if !now.refused {
                    return;
                }
                now.refused = false;
                now.full = false;
                let link = now.link.expect("the group was joined");
                drop(now);
                let _ = transport.event(link, ProgramEvent::Writable);
            }
        }

        fn over(&self) {
            let mut now = self.now.lock();
            now.over = true;
            now.narrow = false;
            now.full = false;
            drop(now);
            self.changed.notify_all();
        }
    }

    /// The program's transport of a member alone in its group: its one link sends to a [`Room`].
    struct Narrow(Arc<Room>);

    impl AppPort for Narrow {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
            if kind != AppLinkKind::Group {
                return ProgramOpen::Refused;
            }
            self.0.now.lock().link = Some(link);
            ProgramOpen::Up
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            let mut now = self.0.now.lock();
            if now.full {
                now.refused = true;
                drop(now);
                self.0.changed.notify_all();
                return ProgramSend::WouldBlock;
            }
            now.full = now.narrow;
            let fragment = bytes.first().is_some_and(|b| b & 0x1f == T_MID_FRAGMENT);
            now.fragments.push(fragment);
            for (told, key) in now.told.iter_mut().zip(TOLD) {
                let names = bytes.windows(key.len()).any(|at| at == key.as_bytes());
                *told += usize::from(names);
            }
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, _link: LinkHandle) {}
    }

    /// A member that puts under the all-or-none form, over a group's socket behind `room`, whose link
    /// keeps a datagram the socket refuses where `keeps`; and its transport.
    fn narrow_member(room: &Arc<Room>, keeps: bool) -> (EngineHold<Engine>, TransportHold) {
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            Narrow(Arc::clone(room)),
            Some(crate::calling_thread),
        );
        let mut config: crate::tests::Stated = member_config(1, GROUP);
        config.tx_queue.batching = false;
        let mut policy = atomic_policy();
        if keeps {
            policy
                .select_multicast_send_hold(wz_session_core::policy::MulticastSendHold::On)
                .expect("a session keeps in a build that carries the hold");
        }
        let session = Engine::open_stated_under(
            app_links(SessionTransport::new(transport.clone(), &config.limits)),
            host::Clock,
            host::Entropy,
            config,
            policy,
        )
        .expect("the member joins");
        #[cfg(wz_owners)]
        crate::tests::sim::owned_in_the_search(&session);
        (session, transport)
    }

    /// An all-or-none put of several datagrams beside a put that takes the room its group's socket had:
    /// the group is sent every datagram of it, one after another, or none, never a part, whichever
    /// put asked first and whether the room it was promised was taken since. The all-or-none put is
    /// answered alike whether it was sent or dropped (`atomic::unsent`). The put beside waits for the
    /// room that one was promised, and is sent. CONTROL: some schedule sent it whole, and, on a link
    /// that keeps and so is full as the puts begin, some sent none of it. Turned red by a promised
    /// send the socket refused that is not offered again (`Leg::send_under_promise_at`), under which
    /// a schedule sends a part of it, by a put begun on a group that promised it
    /// nothing (`GroupTx::promise_put`), under which no schedule sends none of it, or by a put that
    /// does not wait for promised room (`Session::groups_until_room`), which is told its wait was
    /// spent.
    #[test]
    fn an_all_or_none_put_beside_another_reaches_the_group_whole_or_not_at_all() {
        const KEEPS: &[bool] = if cfg!(feature = "multicast-send-hold") {
            &[false, true]
        } else {
            &[false]
        };
        for &keeps in KEEPS {
            let seen = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
            let told = Arc::clone(&seen);
            drawn_schedules_of_the_host(move || {
                let room = Arc::new(Room::default());
                let (member, transport) = narrow_member(&room, keeps);
                let fragments = || room.now.lock().fragments.clone();
                let put_long = || {
                    member.publish_on_wire_all(
                        "lab/long",
                        &WireKey::literal(),
                        &[b'x'; 2_100],
                        &all_or_none(),
                    )
                };
                assert_eq!(put_long(), Ok(0));
                let alone = fragments();
                let whole = alone.iter().filter(|fragment| **fragment).count();
                assert!(whole > 1, "CONTROL: a put of several datagrams");
                let put_beside = || {
                    let options = PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Block);
                    member.publish_on_wire_all("lab/beside", &WireKey::literal(), b"v", &options)
                };
                room.now.lock().narrow = true;
                if keeps {
                    assert_eq!(put_beside(), Ok(0));
                    assert_eq!(put_beside(), Ok(0));
                    assert!(room.now.lock().refused, "CONTROL: the second is kept");
                }

                let (long, beside) = scope(|threads| {
                    let kernel = threads.spawn(|| room.drained(&transport));
                    let beside = threads.spawn(put_beside);
                    let long = put_long();
                    let beside = beside.join();
                    room.over();
                    kernel.join();
                    (long, beside)
                });
                assert_eq!(long, Ok(0), "keeps {keeps}: sent or dropped");
                assert_eq!(beside, Ok(0), "keeps {keeps}: the put beside");
                // What the link still keeps leaves with the session's reads.
                for _ in 0..4 {
                    SessionDrive::read(&*member, false).expect("the session reads");
                }
                let after = fragments().split_off(alone.len());
                let places: Vec<usize> = (0..after.len()).filter(|at| after[*at]).collect();
                if let Some(first) = places.first() {
                    let unbroken: Vec<usize> = (*first..first + whole).collect();
                    assert_eq!(places, unbroken, "every datagram, one after another");
                }
                assert_eq!(long, Ok(0), "keeps {keeps}: sent or dropped");
                told[usize::from(!places.is_empty())].store(true, Ordering::SeqCst);
                SessionDrive::close(&*member);
            });
            let [none, whole] = &*seen;
            assert!(whole.load(Ordering::SeqCst), "CONTROL: keeps {keeps}");
            assert!(!keeps || none.load(Ordering::SeqCst), "CONTROL: none of it");
        }
    }

    /// A subscriber declared and another undeclared beside an all-or-none put each reach the group
    /// once, whatever of the group's room that put was promised or keeps a chain in: neither waits for
    /// that room, and what found none is told as the session reads. Turned red by a change the group
    /// had no room for that leaves it owed nothing (`GroupTx::owe_telling`, `GroupFace::owe_ends`).
    #[cfg(all(feature = "multicast-send-hold", wz_plans))]
    #[test]
    fn what_a_session_declares_beside_an_all_or_none_put_reaches_the_group() {
        use wz_capi_port::{ListenerAsk, SubscriberSink};
        use wz_session_core::sink::SampleRef;

        drawn_schedules_of_the_host(|| {
            let room = Arc::new(Room::default());
            let (member, transport) = narrow_member(&room, true);
            let subscribe = |key| {
                member
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                        ),
                    )
                    .expect("a session with ids left declares")
                    .id
            };
            let gone = subscribe(TOLD[1]);
            assert_eq!(room.now.lock().told, [0, 1], "CONTROL: told with room");
            room.now.lock().narrow = true;
            scope(|threads| {
                let kernel = threads.spawn(|| room.drained(&transport));
                let beside = threads.spawn(|| {
                    subscribe(TOLD[0]);
                    member.undeclare_entity(gone);
                });
                let long = member.publish_on_wire_all(
                    "lab/long",
                    &WireKey::literal(),
                    &[b'x'; 2_100],
                    &all_or_none(),
                );
                assert_eq!(long, Ok(0), "sent or dropped");
                beside.join();
                room.over();
                kernel.join();
            });
            // What the link still keeps, and what the group is owed, leaves with the session's reads.
            for _ in 0..4 {
                SessionDrive::read(&*member, false).expect("the session reads");
            }
            assert_eq!(
                room.now.lock().told,
                [1, 2],
                "the declaration, and the other's with its retraction"
            );
            SessionDrive::close(&*member);
        });
    }
}
