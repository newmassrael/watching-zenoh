// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put that reaches a node both on its link to the sender and through a group they are both in, under
//! the policy `group-link-once` (`engine::two_ways`): the program is handed it once, whichever copy
//! comes first, and still once where either copy is lost, on whichever way. The two nodes are
//! sessions of the simulated world, each in the group and at one end of the one link, which the
//! network holds up, breaks or fills as a test asks.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use wz_host_sync::Mutex;
use wz_runtime_coop::udp_link::DatagramSocket;

use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{GroupLinkOnce, SessionPolicy};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Beside, Sim, SimUdpSocket, SESSION_HOST};
use super::world_group::{open_member_under, MemberEngine, GROUP_AT};
use crate::EngineHold;

/// The key the sender puts on.
const KEY: &str = "demo/both/value";

/// The number of the node that says the values, and of the one that hears them.
const SAYS: u8 = 0xa1;
const HEARS: u8 = 0xb2;

/// Where the one that hears listens, which is its end of the link, and where its group's datagrams
/// reach it.
const LINK_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

fn select(policy: &mut SessionPolicy, once: GroupLinkOnce) {
    policy
        .select_group_link_once(once)
        .expect("the test build's domain holds both");
    #[cfg(feature = "link-sets")]
    policy
        .select_entity_link_restriction(wz_session_core::policy::EntityLinkRestriction::On)
        .expect("the test build's domain holds every value");
}

/// The node that says, on `at`: in the group where `grouped`, and dialling the one that hears where
/// `linked`.
fn open_sayer(
    sim: &Sim,
    at: IpAddr,
    once: GroupLinkOnce,
    (linked, grouped): (bool, bool),
) -> EngineHold<MemberEngine> {
    open_member_under(
        sim,
        at,
        SAYS,
        |config| {
            if linked {
                config.set_dial([format!("tcp/{LINK_AT}")]);
            }
            if !linked {
                config.max_faces = 0;
            }
            if !grouped {
                config.groups.clear();
            }
        },
        |policy| select(policy, once),
    )
}

/// The payloads a subscriber was handed, in order.
type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

/// Declare a subscriber of [`KEY`] on `engine` that hears the links of `links`, every one for
/// `None`.
fn subscribe(engine: &MemberEngine, links: Option<u8>) -> Heard {
    let heard = Heard::default();
    let into = Arc::clone(&heard);
    let ask = ListenerAsk::subscriber(
        Locality::Any,
        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            into.lock().push(sample.payload.to_vec());
        }),
    );
    let declared = match links {
        None => engine.declare_entity_on_wire(KEY, WireKey::literal(), None, ask),
        #[cfg(feature = "link-sets")]
        Some(slot) => engine.declare_entity_on_link_set(
            KEY,
            WireKey::literal(),
            super::link_sets::slots([slot]),
            None,
            ask,
        ),
        #[cfg(not(feature = "link-sets"))]
        Some(_) => unreachable!("a build that limits no subscriber"),
    };
    declared.expect("the session declares the subscriber");
    heard
}

/// What `heard` holds, taken out of it.
fn taken(heard: &Heard) -> Vec<Vec<u8>> {
    core::mem::take(&mut *heard.lock())
}

/// Put `value` on [`KEY`] from `engine`, by `opts`.
fn put_by(engine: &MemberEngine, value: &[u8], opts: PublishOptions<'_>) {
    // A put the full link drops says so, and goes to the group all the same.
    let _ = engine.publish_on_wire_all(
        KEY,
        &WireKey::literal(),
        value,
        &opts.with_locality(Locality::Remote),
    );
}

/// Put `value`, which may not be dropped.
fn put(engine: &MemberEngine, value: &[u8]) {
    let opts = PublishOptions::put().with_congestion_control(CongestionControl::Block);
    put_by(engine, value, opts);
}

/// The two nodes, each knowing the other as a member of the group and at the end of the link, both
/// turned by the world.
struct Nodes {
    says: EngineHold<MemberEngine>,
    hears: EngineHold<MemberEngine>,
    says_turned: Beside,
    _hears_turned: Beside,
}

impl Nodes {
    fn open(sim: &Sim, once: GroupLinkOnce) -> Self {
        Self::open_hearing(sim, once, |_| {})
    }

    /// [`Self::open`], the one that hears under what `also` selects beside.
    fn open_hearing(sim: &Sim, once: GroupLinkOnce, also: impl FnOnce(&mut SessionPolicy)) -> Self {
        let hears = open_member_under(
            sim,
            SESSION_HOST,
            HEARS,
            |config| config.set_listen([format!("tcp/{LINK_AT}")]),
            |policy| {
                select(policy, once);
                also(policy);
            },
        );
        let hears_turned = sim.beside(&hears);
        let says = open_sayer(sim, host(5), once, (true, true));
        let says_turned = sim.beside(&says);
        let nodes = Self {
            says,
            hears,
            says_turned,
            _hears_turned: hears_turned,
        };
        nodes.meet(sim);
        nodes
    }

    /// Turn the world until each knows the other both ways.
    fn meet(&self, sim: &Sim) {
        // The one that opened first answers the other once its own JOIN is old enough.
        sim.turns_with_time(5, "each node to know the other both ways", || {
            self.says.faces_up() == 1
                && self.hears.faces_up() == 1
                && self.says.group_member_zids() == [vec![HEARS; 4]]
                && self.hears.group_member_zids() == [vec![SAYS; 4]]
        });
        sim.turns_to_rest();
    }

    fn close(self) {
        SessionDrive::close(&*self.says);
        SessionDrive::close(&*self.hears);
    }
}

/// Which way's copy the network is late with.
#[derive(Clone, Copy, Debug)]
enum Late {
    Link,
    Group,
}

impl Late {
    const BOTH: [Self; 2] = [Self::Link, Self::Group];

    fn hold(self, sim: &Sim) {
        match self {
            Self::Link => sim.hold_input_at(LINK_AT),
            Self::Group => sim.hold_datagrams_at(LINK_AT),
        }
    }

    fn carry(self, sim: &Sim) {
        match self {
            Self::Link => sim.carry_input_at(LINK_AT),
            Self::Group => sim.carry_datagrams(),
        }
        sim.turns_to_rest();
    }
}

/// A value the group brings while the callback of the one before it, which the link brought, runs on
/// another thread is heard again as the link's copy comes after that callback, so what a program that
/// keeps the last value of a key is left with is the value put last. The callbacks are counted as
/// they return. The other direction, the link's value beside the group's callback, is a test of
/// `wz_session_core::way_number`: these two threads read by steps, and a step turns a group in the
/// reader's seat, beside which no other step reads. CONTROL: the callback of the second value
/// returned before that of the first. Turned red by a value known as handed though the other way's
/// callback ran beside it (`WayNumbers::begun`).
#[cfg(all(wz_leaders, feature = "model"))]
#[test]
fn the_value_heard_last_is_the_one_put_last_where_both_ways_callbacks_run_at_once() {
    use wz_host_sync::{model::scope, Parker};
    use wz_session_core::policy::ConcurrentReads;

    /// More steps than either way's datagrams and frames take.
    const STEPS: usize = 64;

    super::sim::every_schedule(|sim| {
        let nodes = Nodes::open_hearing(sim, GroupLinkOnce::On, |policy| {
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("a build whose reads lead and follow admits it");
        });
        let returned = Heard::default();
        let (begun, let_go) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
        let held = Mutex::new(Some((begun.clone(), let_go.clone())));
        let into = Arc::clone(&returned);
        let ask = ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                // The first callback alone is held, until the test lets it go.
                let first = held.lock().take();
                if let Some((begun, let_go)) = first {
                    begun.unpark();
                    let_go.park();
                }
                into.lock().push(sample.payload.to_vec());
            }),
        );
        nodes
            .hears
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
            .expect("the session declares the subscriber");
        sim.turns_to_rest();
        let Nodes {
            says,
            hears,
            says_turned,
            _hears_turned: hears_turned,
        } = nodes;
        // The test's two threads read the session from here on.
        drop(hears_turned);
        let step_until = |heard: usize| {
            for _ in 0..STEPS {
                if returned.lock().len() >= heard {
                    return;
                }
                SessionDrive::step_once(&*hears, 0).expect("the session is read");
            }
        };
        Late::Group.hold(sim);
        put(&says, &[1]);
        sim.turns_to_rest();
        scope(|threads| {
            let reading = threads.spawn(|| step_until(1));
            // The first value's callback runs on the other thread.
            begun.park();
            Late::Link.hold(sim);
            put(&says, &[2]);
            Late::Group.carry(sim);
            step_until(1);
            assert_eq!(
                taken(&returned),
                payloads([2]),
                "CONTROL: the second value's callback returned first"
            );
            let_go.unpark();
            reading.join();
        });
        assert_eq!(taken(&returned), payloads([1]));
        let hears_turned = sim.beside(&hears);
        Late::Link.carry(sim);
        assert_eq!(taken(&returned), payloads([2]), "the last value again");
        Nodes {
            says,
            hears,
            says_turned,
            _hears_turned: hears_turned,
        }
        .close();
    });
}

/// The payloads `values` are.
fn payloads(values: impl IntoIterator<Item = u8>) -> Vec<Vec<u8>> {
    values.into_iter().map(|value| vec![value]).collect()
}

/// Values said both ways are handed once each, as the first copy comes, whether that is the link's
/// or the group's; with the policy off, the CONTROL, each is handed twice. Turned red by a copy the
/// second way brings handed again (`Way::told_through`), or a first copy withheld.
#[test]
fn a_value_said_on_a_link_and_through_a_group_is_handed_once_whichever_comes_first() {
    each_seed(|seed| {
        for (once, copies) in [(GroupLinkOnce::On, 1), (GroupLinkOnce::Off, 2)] {
            for late in Late::BOTH {
                let sim = Sim::new(seed);
                let nodes = Nodes::open(&sim, once);
                let heard = subscribe(&nodes.hears, None);
                sim.turns_to_rest();
                late.hold(&sim);
                (1..=3).for_each(|value| put(&nodes.says, &[value]));
                sim.turns_to_rest();
                assert_eq!(
                    taken(&heard),
                    payloads(1..=3),
                    "{once:?}, {late:?}: at once"
                );
                late.carry(&sim);
                let again = if copies == 2 { payloads(1..=3) } else { vec![] };
                assert_eq!(taken(&heard), again, "{once:?}, {late:?}: the late copies");
                nodes.close();
            }
        }
    });
}

/// A session that keeps no numbers hears both copies of a numbered value and reads the number of
/// neither; the CONTROL, one that keeps them, reads each copy's. Turned red by a number read where
/// nothing is judged by it (`Way::of`).
#[test]
fn a_session_that_keeps_no_numbers_reads_none() {
    use GroupLinkOnce::{Off, On};
    for (hearing, copies, read) in [(On, 1, 6), (Off, 2, 0)] {
        let sim = Sim::new(1);
        let nodes = Nodes::open_hearing(&sim, On, |policy| select(policy, hearing));
        let heard = subscribe(&nodes.hears, None);
        sim.turns_to_rest();
        (1..=3).for_each(|value| put(&nodes.says, &[value]));
        sim.turns_to_rest();
        assert_eq!(taken(&heard).len(), 3 * copies, "{hearing:?}");
        assert_eq!(nodes.hears.numbers_read(), read, "{hearing:?}");
        nodes.close();
    }
}

/// A value one of whose copies never comes is handed once, as the other brings it: the group's lost
/// by the network, the link's dropped for want of room by a put that may be dropped, and the link's
/// taken by a link that breaks before it is read. Turned red by a value passed over whose first copy
/// was not handed, or a number told as it is sent.
#[test]
fn a_value_one_way_loses_is_handed_once_by_the_other() {
    each_seed(|seed| {
        for lost in ["by the group", "by a full link", "by a link that breaks"] {
            let sim = Sim::new(seed);
            let nodes = Nodes::open(&sim, GroupLinkOnce::On);
            let heard = subscribe(&nodes.hears, None);
            sim.turns_to_rest();
            match lost {
                "by the group" => {
                    sim.lose_datagram(0);
                    put(&nodes.says, &[1]);
                }
                "by a full link" => {
                    sim.withhold_room(LINK_AT);
                    let drops =
                        PublishOptions::put().with_congestion_control(CongestionControl::Drop);
                    put_by(&nodes.says, &[1], drops);
                    sim.give_room(LINK_AT);
                }
                _ => {
                    sim.hold_input_at(LINK_AT);
                    put(&nodes.says, &[1]);
                    sim.end_stream_at(LINK_AT);
                }
            }
            sim.turns_to_rest();
            assert_eq!(taken(&heard), payloads([1]), "lost {lost}");
            nodes.close();
        }
    });
}

/// The numbers go round past the last and on from the first with each value handed once. Turned red
/// by a number compared as one that never goes round.
#[test]
fn values_whose_numbers_go_round_are_handed_once() {
    each_seed(|seed| {
        for late in Late::BOTH {
            let sim = Sim::new(seed);
            let nodes = Nodes::open(&sim, GroupLinkOnce::On);
            let heard = subscribe(&nodes.hears, None);
            sim.turns_to_rest();
            nodes.says.way_numbers_from(u32::MAX - 1);
            late.hold(&sim);
            (1..=4).for_each(|value| put(&nodes.says, &[value]));
            sim.turns_to_rest();
            late.carry(&sim);
            assert_eq!(taken(&heard), payloads(1..=4), "{late:?} late");
            nodes.close();
        }
    });
}

/// A node that leaves and comes again as itself, its numbers those of its life before, has what it
/// says handed once: none is taken for one of that life. Turned red by a link that comes up with the
/// numbers of the link before it at its place (`WayNumbers::link_up`).
#[test]
fn a_node_that_comes_again_with_the_numbers_it_had_is_heard() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut nodes = Nodes::open(&sim, GroupLinkOnce::On);
        let heard = subscribe(&nodes.hears, None);
        sim.turns_to_rest();
        nodes.says.way_numbers_from(7);
        put(&nodes.says, &[1]);
        sim.turns_to_rest();
        assert_eq!(taken(&heard), payloads([1]), "its first life");
        SessionDrive::close(&*nodes.says);
        sim.turns_until("the node to be gone both ways", || {
            nodes.hears.faces_up() == 0 && nodes.hears.group_member_zids().is_empty()
        });
        nodes.says = open_sayer(&sim, host(6), GroupLinkOnce::On, (true, true));
        nodes.says_turned = sim.beside(&nodes.says);
        nodes.meet(&sim);
        nodes.says.way_numbers_from(7);
        put(&nodes.says, &[2]);
        sim.turns_to_rest();
        assert_eq!(taken(&heard), payloads([2]), "its second life");
        nodes.close();
    });
}

/// A way that falls more than the numbers kept behind loses no value: from the first that is no
/// longer known on it is handed again what it brings, in order, so the newest is the last heard.
/// Turned red by a number too old to be known passed over.
#[test]
fn a_way_far_behind_brings_values_again_and_loses_none() {
    const SAID: u8 = 70;
    const _: () = assert!(SAID as u32 > wz_session_core::way_number::KEPT);
    each_seed(|seed| {
        for late in Late::BOTH {
            let sim = Sim::new(seed);
            let nodes = Nodes::open(&sim, GroupLinkOnce::On);
            let heard = subscribe(&nodes.hears, None);
            sim.turns_to_rest();
            late.hold(&sim);
            (0..SAID).for_each(|value| put(&nodes.says, &[value]));
            sim.turns_to_rest();
            assert_eq!(taken(&heard), payloads(0..SAID), "{late:?} late: at once");
            late.carry(&sim);
            assert_eq!(taken(&heard), payloads(0..SAID), "{late:?} late: again");
            put(&nodes.says, &[SAID]);
            sim.turns_to_rest();
            assert_eq!(taken(&heard), payloads([SAID]), "{late:?} late: caught up");
            nodes.close();
        }
    });
}

/// A subscriber limited to one of the two ways is handed what that way brings, once, though the
/// other copy was handed to those that hear both. Turned red by a repeat passed over for every
/// subscriber.
#[cfg(feature = "link-sets")]
#[test]
fn a_subscriber_of_one_way_alone_hears_that_ways_copy() {
    use wz_session_core::link_restriction::{LinkSlot, LISTENER_SLOTS};
    each_seed(|seed| {
        for late in Late::BOTH {
            let sim = Sim::new(seed);
            let nodes = Nodes::open(&sim, GroupLinkOnce::On);
            let heard = [
                None,
                Some(LISTENER_SLOTS.start),
                LinkSlot::group(0).map(LinkSlot::get),
            ]
            .map(|links| subscribe(&nodes.hears, links));
            sim.turns_to_rest();
            late.hold(&sim);
            put(&nodes.says, &[1]);
            sim.turns_to_rest();
            late.carry(&sim);
            for (heard, hears) in heard.iter().zip(["both ways", "the link", "the group"]) {
                assert_eq!(taken(heard), payloads([1]), "{late:?} late: {hears}");
            }
            nodes.close();
        }
    });
}

/// A subscriber declared between a value's two copies is handed the second, the first it hears; the
/// one there before is then handed both. Turned red by a copy passed over for a subscriber the other
/// did not reach.
#[test]
fn a_subscriber_declared_between_the_copies_hears_the_second() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let nodes = Nodes::open(&sim, GroupLinkOnce::On);
        let before = subscribe(&nodes.hears, None);
        sim.turns_to_rest();
        Late::Group.hold(&sim);
        put(&nodes.says, &[1]);
        sim.turns_to_rest();
        let between = subscribe(&nodes.hears, None);
        Late::Group.carry(&sim);
        assert_eq!(taken(&between), payloads([1]), "the one declared between");
        assert_eq!(taken(&before), payloads([1, 1]), "the one there before");
        nodes.close();
    });
}

/// Another member of the group, with no link to the node that says, hears each value once by the
/// group: a number alone is no reason to pass one over. Turned red by a member's number known
/// where the member has no link.
#[test]
fn a_member_with_no_link_to_the_node_hears_each_value_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let nodes = Nodes::open(&sim, GroupLinkOnce::On);
        let third = open_member_under(
            &sim,
            host(7),
            0xc3,
            |config| config.set_listen([format!("tcp/{}:7447", host(7))]),
            |policy| select(policy, GroupLinkOnce::On),
        );
        let _third_turned = sim.beside(&third);
        let heard = subscribe(&third, None);
        sim.turns_with_time(100, "the third member to know the others", || {
            third.group_member_zids().len() == 2
        });
        (1..=3).for_each(|value| put(&nodes.says, &[value]));
        sim.turns_to_rest();
        assert_eq!(taken(&heard), payloads(1..=3));
        SessionDrive::close(&*third);
        nodes.close();
    });
}

/// What the node that says sent of one put, its link's bytes and the group's last datagram, as its
/// policy is `once` and it goes the ways of `ways`: the link, and the group.
fn said(seed: u64, once: GroupLinkOnce, ways: (bool, bool)) -> (Vec<u8>, Vec<u8>) {
    let sim = Sim::new(seed);
    let hears = open_member_under(
        &sim,
        SESSION_HOST,
        HEARS,
        |config| config.set_listen([format!("tcp/{LINK_AT}")]),
        |policy| select(policy, once),
    );
    let _hears_turned = sim.beside(&hears);
    let mut tap =
        SimUdpSocket::bind(SocketAddr::new(host(9), GROUP_AT.port())).expect("a free port");
    tap.receive_group(GROUP_AT);
    let says = open_sayer(&sim, host(5), once, ways);
    let _says_turned = sim.beside(&says);
    let (linked, grouped) = ways;
    sim.turns_with_time(5, "the ways to be up", || {
        says.faces_up() == usize::from(linked)
            && says.group_member_zids().len() == usize::from(grouped)
    });
    sim.turns_to_rest();
    sim.record_writes_from(host(5));
    put(&says, b"the value");
    sim.turns_to_rest();
    let mut last = Vec::new();
    let mut buf = [0; 2_048];
    while let Ok(Some(got)) = tap.try_recv(&mut buf) {
        last = buf[..got.len].to_vec();
    }
    let on_link = sim.recorded_writes().concat();
    SessionDrive::close(&*says);
    SessionDrive::close(&*hears);
    (on_link, last)
}

/// With the policy off a put is sent as it is by a session that goes one way alone, and with it on
/// so is a put of a session of a link alone or of a group alone: only one that goes both ways
/// carries its number, on both, and no more bytes than a number takes. Turned red by a number given
/// where the policy is off, or to a put that goes one way.
#[test]
fn only_a_put_that_goes_both_ways_under_the_policy_carries_a_number() {
    use wz_session_core::way_number::WAY_NUMBER_MOST_BYTES;
    use GroupLinkOnce::{Off, On};
    each_seed(|seed| {
        let (link, group) = said(seed, Off, (true, true));
        assert!(
            !link.is_empty() && !group.is_empty(),
            "CONTROL: both were sent it"
        );
        assert_eq!(said(seed, On, (true, false)).0, link, "a link alone");
        assert_eq!(said(seed, On, (false, true)).1, group, "a group alone");
        let (numbered_link, numbered_group) = said(seed, On, (true, true));
        for (way, plain, numbered) in [
            ("link", link, numbered_link),
            ("group", group, numbered_group),
        ] {
            let added = numbered.len() - plain.len();
            assert!(
                (2..=WAY_NUMBER_MOST_BYTES).contains(&added),
                "{way}: {added} bytes more"
            );
        }
    });
}

/// A session keeps room for numbers only where its policy is on and it has both a face's place and
/// a group. Turned red by the room taken for any other.
#[test]
fn only_a_session_of_links_and_groups_under_the_policy_keeps_numbers() {
    use GroupLinkOnce::{Off, On};
    let sim = Sim::new(1);
    let kept = |once, ways| {
        let engine = open_sayer(&sim, host(5), once, ways);
        let kept = engine.way_number_places();
        SessionDrive::close(&*engine);
        kept
    };
    assert_eq!(kept(On, (false, true)), None, "a group alone");
    let nodes = Nodes::open(&sim, On);
    for engine in [&nodes.says, &nodes.hears] {
        let places = engine.way_number_places().expect("it keeps numbers");
        assert!(places >= 2, "a face's place and the group's");
    }
    nodes.close();
    let nodes = Nodes::open(&sim, Off);
    assert_eq!(nodes.says.way_number_places(), None, "the policy off");
    nodes.close();
}

/// A get is no value: a node it reaches both ways answers it once for each, under the policy too, and
/// the program hears both answers unless the get keeps the latest reply of a key, as one that names
/// no consolidation does. Turned red by a query that carries a number and is passed over, or by a
/// monotonic get that drops the second of two replies of one key.
#[test]
fn a_get_answered_both_ways_is_heard_twice_unless_it_keeps_the_latest() {
    use super::get::{ask, remote_get};
    use super::queryable::{declare, reply_own};
    use wz_session_core::query_mode::ConsolidationMode;
    let modes = [
        (Some(ConsolidationMode::None), 2),
        (Some(ConsolidationMode::Monotonic), 2),
        (Some(ConsolidationMode::Latest), 1),
        (None, 1),
    ];
    each_seed(|seed| {
        for once in [GroupLinkOnce::On, GroupLinkOnce::Off] {
            let sim = Sim::new(seed);
            let nodes = Nodes::open(&sim, once);
            let asked = Arc::new(Mutex::new(0));
            let count = Arc::clone(&asked);
            declare(&nodes.hears, KEY, move |engine, query, row| {
                *count.lock() += 1;
                reply_own(engine, query, row, b"answer").expect("the query is answered");
            });
            sim.turns_to_rest();
            for (mode, heard) in modes {
                let opts = match mode {
                    Some(mode) => remote_get().with_consolidation(mode),
                    None => remote_get(),
                };
                let (sent, get) = ask(&*nodes.says, KEY, &opts, None);
                sent.expect("the get goes");
                sim.turns_to_rest();
                let get = get.lock().unwrap();
                assert!(get.ended, "{once:?}, {mode:?}: the get is over");
                assert_eq!(
                    get.replies.len(),
                    heard,
                    "{once:?}, {mode:?}: answers heard"
                );
                assert_eq!(core::mem::take(&mut *asked.lock()), 2, "both ways");
            }
            nodes.close();
        }
    });
}
