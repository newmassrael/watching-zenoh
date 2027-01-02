// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session counted since its open (`wz_capi_port::SessionApi::session_counts`): the
//! losses of every link it held and what it let go of, and the transport counters where the build
//! keeps them, kept past each link's life. The two
//! ends are the engine itself over a stream of the simulated world (`tests::sim`), a listener and
//! clients that dial it one after another, under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{SessionApi, SessionCounts, SessionDrive};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host each client opens its link from.
const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// A peer of the world that listens at [`LISTENER_AT`] and dials nothing.
fn listening(sim: &Sim) -> HandedSession {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{LISTENER_AT}")]);
    sim.open_handed(SESSION_HOST, config)
}

/// A client of the world that dials the listener as zid `id`.
fn dialling(sim: &Sim, id: u8) -> HandedSession {
    let config = client_config()
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(id),
            ..asks
        })
        .dial(vec![format!("tcp/{LISTENER_AT}")]);
    sim.open_handed(DIALLER_HOST, config)
}

/// What `side` counted since its open; the counts of an open session are always read.
fn counts(side: &HandedSession) -> SessionCounts {
    SessionApi::session_counts(&**side).expect("an open session reads its counts")
}

/// Whether `side` holds its one link, its declarations told both ways.
fn linked(side: &HandedSession) -> bool {
    side.face_link_facts_at(0)
        .is_some_and(|(_, _, facts)| facts.declarations_synced)
}

/// Every count of `later` is at least that of `earlier`.
fn never_fell(earlier: &SessionCounts, later: &SessionCounts) -> bool {
    let each = |counts: &SessionCounts| {
        [
            counts.tx_bytes,
            counts.rx_bytes,
            counts.tx_n_msgs,
            counts.rx_n_msgs,
            counts.links_lost,
            counts.declared_links_lost,
            counts.messages_lost,
            counts.frames_lost,
            counts.messages_dropped,
            counts.dispatch_dropped,
            counts.unread_key_dropped,
            counts.frames_missed,
            counts.frames_refused,
            counts.history_dropped,
            counts.history_not_kept,
            counts.bytes_unacknowledged,
        ]
    };
    each(earlier)
        .iter()
        .zip(each(later))
        .all(|(earlier, later)| *earlier <= later)
}

/// A build with no transport counters says so of each of them, and never that nothing was sent or
/// received; nothing was lost nor let go of, and the counts that say so are kept in either build.
/// Turned red by a count left at 0 where the build keeps none (`SessionCounts::NONE_KEPT`).
fn read_as_kept(counts: &SessionCounts, case: &str) {
    let transport = [
        counts.tx_bytes,
        counts.rx_bytes,
        counts.tx_n_msgs,
        counts.rx_n_msgs,
    ];
    if cfg!(feature = "transport-stats") {
        assert!(
            !transport.contains(&SessionCounts::UNREAD),
            "{case}: {counts:?}"
        );
    } else {
        assert_eq!(transport, [SessionCounts::UNREAD; 4], "{case}: {counts:?}");
    }
    assert_eq!(
        [
            counts.messages_lost,
            counts.frames_lost,
            counts.messages_dropped,
            counts.dispatch_dropped,
            counts.unread_key_dropped,
            counts.frames_missed,
            counts.frames_refused,
            counts.bytes_unacknowledged,
        ],
        [0; 8],
        "{case}: {counts:?}"
    );
    assert_eq!(
        counts.declared_links_lost == SessionCounts::UNREAD,
        !cfg!(feature = "link-loss-detail"),
        "{case}: {counts:?}"
    );
}

/// The listener's counts keep what each client's link counted once the link went, while the
/// session's live transport counters, which read the links up alone, lose it; a second client's
/// link counts on from there, and each departure moves `links_lost`. The CONTROL is the live
/// report, which falls to no byte received once each link went. Turned red by totals of
/// the links held alone (a retire left out where the supervisor lets a link go), by a count a
/// link's life resets, or by a closed session read as open.
#[test]
fn a_sessions_counts_keep_what_its_lost_links_counted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim);
        assert_eq!(
            counts(&listener).links_lost,
            0,
            "seed {seed:#x}: no link yet, none lost"
        );
        let mut before = counts(&listener);
        for (life, id) in [(1, 0xc1), (2, 0xc3)] {
            let client = dialling(&sim, id);
            sim.turns_until("the client's link to come up", || {
                linked(&listener) && linked(&client)
            });
            let up = counts(&listener);
            assert!(
                never_fell(&before, &up),
                "seed {seed:#x}, life {life}: {before:?} then {up:?}"
            );
            read_as_kept(&up, &format!("seed {seed:#x}, life {life}, up"));
            #[cfg(feature = "transport-stats")]
            assert!(
                up.rx_bytes > before.rx_bytes && up.tx_bytes > before.tx_bytes,
                "seed {seed:#x}, life {life}: the link's handshake was read, written and counted"
            );
            assert_eq!(up.links_lost, life - 1, "seed {seed:#x}, life {life}");
            #[cfg(feature = "transport-stats")]
            assert!(
                listener.transport_stats().rx.bytes > 0,
                "seed {seed:#x}, life {life}: the live report reads the link that is up"
            );
            SessionDrive::close(&*client);
            sim.turns_until("the listener to lose the link", || {
                listener.face_link_facts_at(0).is_none()
            });
            let gone = counts(&listener);
            assert!(
                never_fell(&up, &gone),
                "seed {seed:#x}, life {life}: {up:?} then {gone:?}"
            );
            assert_eq!(gone.links_lost, life, "seed {seed:#x}, life {life}");
            read_as_kept(&gone, &format!("seed {seed:#x}, life {life}, gone"));
            #[cfg(feature = "transport-stats")]
            assert!(
                gone.rx_bytes > before.rx_bytes,
                "seed {seed:#x}, life {life}: what the lost link received stays counted"
            );
            #[cfg(feature = "transport-stats")]
            assert_eq!(
                listener.transport_stats().rx.bytes,
                0,
                "CONTROL, seed {seed:#x}, life {life}: the live report reads no link up"
            );
            before = gone;
        }
        SessionDrive::close(&*listener);
        assert_eq!(
            SessionApi::session_counts(&*listener),
            None,
            "seed {seed:#x}: a closed session reads none"
        );
    });
}

/// The frames of a group's nodes that a member did not read, each written by the test.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "push"
))]
mod of_a_group {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::PeerLists;
    use wz_runtime_coop::udp_link::DatagramSocket;
    use wz_session_core::frame_encode::{build_fragment_wire, encode_frame_with_push};
    use wz_session_core::handshake_encode::encode_multicast_close_into_slice;
    use wz_session_core::multicast_join::encode_join;
    use wz_session_core::multicast_params::MulticastParams;
    use wz_session_core::policy::{GroupJoinRule, SessionPolicy};
    use wz_session_core::push_build::build_push_literal;
    use wz_session_core::qos::Priority;
    use wz_session_core::session_zid::SessionZid;
    use wz_session_core::sn::{mask_from_res, MulticastTxConduits};

    use super::super::group_wire::params;
    use super::super::sim::SimUdpSocket;
    use super::super::world_group::{open_member_under, MemberEngine, GROUP_AT};
    use super::*;
    use crate::EngineHold;

    /// A node of the group, which says what the test has it say.
    struct Node {
        socket: SimUdpSocket,
        zid: u8,
    }

    impl Node {
        fn new(zid: u8) -> Self {
            Self::on(zid, 7_500)
        }

        /// A node of the id `zid` on `port` of its host.
        fn on(zid: u8, port: u16) -> Self {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 1, zid));
            let socket = SimUdpSocket::bind(SocketAddr::new(host, port)).expect("a free port");
            socket.send_to_group_of(GROUP_AT);
            Self { socket, zid }
        }

        /// The node's socket is closed, and opened anew on `port`.
        fn moves_to(&mut self, port: u16) {
            if self.socket.local().port() != port {
                *self = Self::on(self.zid, port);
            }
        }

        /// The node's datagram, read by `member`.
        fn sends(&mut self, sim: &Sim, member: &EngineHold<MemberEngine>, datagram: &[u8]) {
            let _ = self.socket.send_to(GROUP_AT, datagram);
            sim.rest(member);
        }

        /// The node's JOIN, which says it sends `reliable` and `best_effort` next.
        fn join(&self, reliable: u64, best_effort: u64) -> Vec<u8> {
            let params = MulticastParams {
                zid: SessionZid::from_array([self.zid; 4]),
                ..params(self.zid)
            };
            let mut next = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
            for (channel, count) in [(true, reliable), (false, best_effort)] {
                for _ in 0..count {
                    next.mint(Priority::DEFAULT, channel);
                }
            }
            encode_join(&params, &next)
        }
    }

    /// A frame of one put, numbered `sn`.
    fn frame(sn: u64, reliable: bool) -> Vec<u8> {
        let push = build_push_literal("demo/counted", b"v").expect("a put");
        encode_frame_with_push(sn, push, reliable)
    }

    /// A frame of one put of `value`, numbered `sn`.
    #[cfg(feature = "queryable")]
    fn frame_of(sn: u64, value: &[u8]) -> Vec<u8> {
        let push = build_push_literal("demo/counted", value).expect("a put");
        encode_frame_with_push(sn, push, true)
    }

    /// A member of the group under `rule`, which holds `members` others at most.
    fn member(sim: &Sim, rule: GroupJoinRule, members: usize) -> EngineHold<MemberEngine> {
        open_member_under(
            sim,
            SESSION_HOST,
            0xa1,
            |config| config.groups[0].profile.max_sessions = Some(members),
            |policy| {
                policy
                    .select_group_join_rule(rule)
                    .expect("a test build carries every value");
            },
        )
    }

    /// The frames missed and refused, with nothing counted that was received and let go of.
    fn unread(member: &EngineHold<MemberEngine>) -> (u64, u64) {
        let counts = SessionApi::session_counts(&**member).expect("an open session");
        assert_eq!(
            (counts.messages_dropped, counts.unread_key_dropped),
            (0, 0),
            "{counts:?}"
        );
        (counts.frames_missed, counts.frames_refused)
    }

    /// How many values a subscriber of `member`, declared here, is handed.
    fn heard_by(member: &EngineHold<MemberEngine>) -> Arc<AtomicUsize> {
        let heard = Arc::new(AtomicUsize::new(0));
        let into = heard.clone();
        member
            .declare_entity_on_wire(
                "demo/**",
                wz_capi_port::WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    wz_session_core::locality::Locality::Any,
                    wz_capi_port::SubscriberSink::shared(
                        move |_: &wz_session_core::sink::SampleRef<'_>| {
                            into.fetch_add(1, Ordering::SeqCst);
                        },
                    ),
                ),
            )
            .expect("the member declares the subscriber");
        heard
    }

    /// The rules the build carries.
    fn rules() -> impl Iterator<Item = GroupJoinRule> {
        [GroupJoinRule::Pico, GroupJoinRule::Zenoh]
            .into_iter()
            .filter(|rule| {
                let carried = SessionPolicy::defaults()
                    .select_group_join_rule(*rule)
                    .is_ok();
                // A build that holds the rule at one value tests that value alone.
                assert!(
                    carried || *rule == GroupJoinRule::Zenoh,
                    "zenoh-pico's is in every build"
                );
                carried
            })
    }

    /// Each number of a member's two channels that never came is counted once, by the frame, the
    /// fragment or the JOIN that shows it, and none that came, came late, or was left out by its
    /// sender. Under zenoh's rule a JOIN shows none, and the frame after it does. Turned red by a gap
    /// of the best-effort channel passed over, by one counted at the JOIN and at the frame behind it
    /// (`MulticastDispatcher::frames_missed_by`), or by a member that began again read as one that
    /// lost what it had sent.
    #[test]
    fn each_frame_a_member_sent_and_the_group_lost_is_counted_once() {
        each_seed(|seed| {
            for rule in rules() {
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 2);
                let mut node = Node::new(7);
                let joined = u64::from(rule == GroupJoinRule::Pico) * 4;
                let fragment =
                    |sn, first| build_fragment_wire(sn, b"a part", true, first, first, false, None);
                let left_out = build_fragment_wire(8, &[], true, false, false, true, None);
                let steps = [
                    ("its first JOIN", node.join(0, 0), 0),
                    ("its first frame", frame(0, true), 0),
                    ("two lost before it", frame(3, true), 2),
                    ("one that came late", frame(1, true), 2),
                    ("two best-effort ones lost", frame(2, false), 4),
                    ("a first fragment", fragment(4, true), 4),
                    ("a fragment lost before it", fragment(6, false), 5),
                    ("one its sender left out", left_out, 5),
                    ("a JOIN past two of each", node.join(11, 5), 5 + joined),
                    (
                        "the reliable one behind it",
                        frame(11, true),
                        7 + joined / 2,
                    ),
                    ("the best-effort one behind it", frame(5, false), 9),
                    ("a JOIN that shows none", node.join(12, 6), 9),
                    ("one that began again", node.join(0, 0), 9),
                    ("its first frame again", frame(0, true), 9),
                ];
                for (what, datagram, missed) in steps {
                    node.sends(&sim, &member, &datagram);
                    let what = format!("{what}, {rule:?} (seed {seed:#x})");
                    assert_eq!(unread(&member), (missed, 0), "{what}");
                }
                SessionDrive::close(&*member);
            }
        });
    }

    /// A value longer than what the sockets of a group hold unread, put by two members at once, is heard by
    /// neither of the other: each put is whole on the wire and answers so, and neither member's losses are
    /// of messages it sent (`messages_lost`). Each tells of the other's fragments its own socket let go of,
    /// one for each (`frames_missed`), by the next value, which is heard. The CONTROL is a socket that holds
    /// all of it. Turned red by a fragment missed that is counted nowhere, or twice.
    #[cfg(all(
        feature = "connectivity",
        feature = "query",
        feature = "queryable",
        feature = "udp-listen"
    ))]
    #[test]
    fn a_value_past_what_a_groups_sockets_hold_is_told_by_its_fragments_missed() {
        use wz_capi_port::WireKey;
        use wz_session_core::publish_options::PublishOptions;
        /// What a build that holds the least rejoins, in datagrams as short as a JOIN allows.
        const LONG: usize = 3_000;
        const BATCH: u16 = 80;
        each_seed(|seed| {
            for lost in [0, 1, 19] {
                let sim = Sim::new(seed);
                let host = |last| IpAddr::V4(Ipv4Addr::new(10, 0, 1, last));
                let members = [1, 2].map(|id| {
                    open_member_under(
                        &sim,
                        host(id),
                        id,
                        |config| config.groups[0].profile.batch_size = BATCH,
                        |_| {},
                    )
                });
                let heard = [0, 1].map(|at| heard_by(&members[at]));
                let _turned = [0, 1].map(|at| sim.beside(&members[at]));
                sim.turns_with_time(5, "each to know the other", || {
                    (members.iter()).all(|of| of.group_member_zids().len() == 1)
                });
                sim.turns_to_rest();
                let put = |at: usize, value: &[u8]| {
                    let before = sim.sent_to_group(GROUP_AT);
                    members[at]
                        .publish_on_wire_all(
                            "demo/counted",
                            &WireKey::literal(),
                            value,
                            &PublishOptions::put(),
                        )
                        .expect("the group takes the value");
                    sim.sent_to_group(GROUP_AT) - before
                };
                let case = format!("{lost} fragments lost (seed {seed:#x})");
                let holds = |datagrams| {
                    for id in [1, 2] {
                        sim.hold_at_most(SocketAddr::new(host(id), GROUP_AT.port()), datagrams);
                    }
                };
                // How many datagrams carry the value, which both hear.
                let carry = put(0, &[1; LONG]);
                assert!(carry > 19, "CONTROL: {carry} datagrams, {case}");
                sim.turns_to_rest();
                let told = || {
                    [0, 1].map(|at| {
                        let of = SessionApi::session_counts(&*members[at]).expect("it is open");
                        let missed = (of.frames_missed, of.frames_refused);
                        let lost = (of.messages_lost, of.frames_lost, of.messages_dropped);
                        (heard[at].swap(0, Ordering::SeqCst), missed, lost)
                    })
                };
                let [_, (heard_before, ..)] = told();
                assert_eq!(heard_before, 1, "CONTROL: {case}");
                let counted = told();
                // Neither reads before both have put.
                holds(carry - lost);
                assert_eq!([put(0, &[2; LONG]), put(1, &[3; LONG])], [carry; 2]);
                holds(usize::MAX);
                sim.turns_to_rest();
                for at in [0, 1] {
                    assert_eq!(put(at, b"next"), 1, "{case}");
                }
                sim.turns_to_rest();
                // Each hears the other's next value, and the long one where it came whole.
                let came = 1 + usize::from(lost == 0);
                let expected = counted.map(|(_, (missed, refused), not_told)| {
                    (came, (missed + lost as u64, refused), not_told)
                });
                assert_eq!(told(), expected, "{case}");
                assert!(expected.iter().all(|of| of.2 == (0, 0, 0)), "{case}");
                for member in &members {
                    SessionDrive::close(&**member);
                }
            }
        });
    }

    /// A best-effort frame lost right ahead of a JOIN is counted though the member's reliable channel
    /// said nothing since the JOIN before it, whether it ever did or not: by that JOIN, or under
    /// zenoh's rule by the frame behind it. The CONTROLs are a JOIN that shows none, and a member that
    /// began again, which lost nothing. Turned red by a JOIN that states the reliable number the one
    /// before it did read as one of a member that began again
    /// (`MulticastDispatcher::frames_missed_by`).
    #[test]
    fn a_best_effort_frame_lost_ahead_of_a_join_is_counted_while_the_reliable_channel_rests() {
        each_seed(|seed| {
            for (rule, reliable) in rules().flat_map(|rule| [(rule, 0), (rule, 3)]) {
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 2);
                let mut node = Node::new(7);
                let joined = u64::from(rule == GroupJoinRule::Pico);
                let steps = [
                    ("its first JOIN", node.join(reliable, 0), 0),
                    ("its first frame", frame(0, false), 0),
                    ("CONTROL: a JOIN that shows none", node.join(reliable, 1), 0),
                    ("a JOIN past the one lost", node.join(reliable, 2), joined),
                    ("the frame behind it", frame(2, false), 1),
                    ("the one lost, come late", frame(1, false), 1),
                    ("CONTROL: one that began again", node.join(0, 0), 1),
                    ("its first frame again", frame(0, false), 1),
                ];
                for (what, datagram, missed) in steps {
                    node.sends(&sim, &member, &datagram);
                    let what = format!("{what}, {rule:?}, {reliable} (seed {seed:#x})");
                    assert_eq!(unread(&member), (missed, 0), "{what}");
                }
                SessionDrive::close(&*member);
            }
        });
    }

    /// What a node sent and the group lost as its socket moved to another address is counted, by the first
    /// JOIN it says there: the numbers go on, and no frame after that JOIN shows the gap. So is what it lost
    /// as it moves once more. The CONTROLs are a move that lost nothing, and a node that began again at the
    /// other address, which lost nothing either. Turned red by a count that asks the address of the JOIN
    /// alone (`MulticastDispatcher::frames_missed_by`).
    #[test]
    fn what_a_member_lost_as_its_address_moved_is_counted() {
        each_seed(|seed| {
            for (rule, lost) in rules().flat_map(|rule| [0, 1, 3].map(|lost| (rule, lost))) {
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 8);
                let mut node = Node::new(7);
                let (mut next, mut missed) = (1, 0);
                let join = node.join(0, 0);
                node.sends(&sim, &member, &join);
                node.sends(&sim, &member, &frame(0, true));
                let first = node.socket.local().port();
                for moves in 1..=2 {
                    let case = format!("{lost} lost, move {moves}, {rule:?} (seed {seed:#x})");
                    node.moves_to(first + moves);
                    let join = node.join(next + lost, 0);
                    node.sends(&sim, &member, &join);
                    missed += lost;
                    assert_eq!(unread(&member), (missed, 0), "the JOIN there, {case}");
                    next += lost;
                    for _ in 0..2 {
                        node.sends(&sim, &member, &frame(next, true));
                        next += 1;
                    }
                    let join = node.join(next, 0);
                    node.sends(&sim, &member, &join);
                    assert_eq!(unread(&member), (missed, 0), "counted once, {case}");
                }
                node.moves_to(first + 3);
                let join = node.join(0, 0);
                node.sends(&sim, &member, &join);
                node.sends(&sim, &member, &frame(0, true));
                let case = format!("{lost} lost, {rule:?} (seed {seed:#x})");
                assert_eq!(unread(&member), (missed, 0), "CONTROL: begun again, {case}");
                SessionDrive::close(&*member);
            }
        });
    }

    /// The frames of a member that came from another address before its JOIN there were refused, and are
    /// none of those it lost: each number it sent is read, refused or missed. The CONTROLs are a move with
    /// none refused behind one with some, and a node no member was met by before. Turned red by frames of an
    /// address no row knows that are noted nowhere, or by a note that outlives the JOIN it was for
    /// (`MulticastDispatcher::turned_away_head`).
    #[test]
    fn what_came_from_a_new_address_ahead_of_its_join_is_refused_and_not_missed() {
        each_seed(|seed| {
            for rule in rules() {
                let case = format!("{rule:?} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 8);
                let mut node = Node::new(7);
                let first = node.socket.local().port();
                let join = node.join(0, 0);
                node.sends(&sim, &member, &join);
                node.sends(&sim, &member, &frame(0, true));
                let mut stranger = Node::new(9);
                stranger.sends(&sim, &member, &frame(4, true));
                assert_eq!(unread(&member), (0, 1), "one not met yet, {case}");
                node.moves_to(first + 1);
                for sn in [1, 3] {
                    node.sends(&sim, &member, &frame(sn, true));
                }
                assert_eq!(unread(&member), (0, 3), "ahead of its JOIN, {case}");
                let join = node.join(5, 0);
                node.sends(&sim, &member, &join);
                assert_eq!(unread(&member), (2, 3), "two lost beside them, {case}");
                node.sends(&sim, &member, &frame(5, true));
                let join = stranger.join(5, 0);
                stranger.sends(&sim, &member, &join);
                assert_eq!(unread(&member), (2, 3), "CONTROL: met first, {case}");
                for (port, next) in [(first + 2, 8), (first + 1, 11)] {
                    node.moves_to(port);
                    let join = node.join(next, 0);
                    node.sends(&sim, &member, &join);
                    node.sends(&sim, &member, &frame(next, true));
                }
                assert_eq!(unread(&member), (6, 3), "CONTROL: none refused, {case}");
                SessionDrive::close(&*member);
            }
        });
    }

    /// A node that is back at an address it stood at lost none of what was heard of it at another: its JOIN
    /// counts what none of its addresses heard, and no more. Turned red by a JOIN judged by what was heard
    /// at its own address alone (`MulticastDispatcher::frames_missed_by`).
    #[test]
    fn what_was_heard_of_a_member_at_another_address_is_not_missed() {
        each_seed(|seed| {
            for (rule, lost) in rules().flat_map(|rule| [0, 2].map(|lost| (rule, lost))) {
                let case = format!("{lost} lost, {rule:?} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 8);
                let mut node = Node::new(7);
                let first = node.socket.local().port();
                let mut next = 0;
                for port in [first, first + 1, first] {
                    node.moves_to(port);
                    if next != 0 {
                        next += lost;
                    }
                    let join = node.join(next, 0);
                    node.sends(&sim, &member, &join);
                    for _ in 0..3 {
                        node.sends(&sim, &member, &frame(next, true));
                        next += 1;
                    }
                }
                assert_eq!(unread(&member), (2 * lost, 0), "{case}");
                SessionDrive::close(&*member);
            }
        });
    }

    /// What a node lost once it began again at another address is counted, though what was heard of it at the
    /// one before lies further on: numbers go on in one life alone. Turned red by a row of a life before
    /// taken for one of this (`MulticastDispatcher::goes_former`).
    #[test]
    fn what_a_node_lost_since_it_began_again_elsewhere_is_counted() {
        each_seed(|seed| {
            for rule in rules() {
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 8);
                let mut node = Node::new(7);
                let first = node.socket.local().port();
                for (port, frames) in [(first, 10), (first + 1, 2)] {
                    node.moves_to(port);
                    let join = node.join(0, 0);
                    node.sends(&sim, &member, &join);
                    for sn in 0..frames {
                        node.sends(&sim, &member, &frame(sn, true));
                    }
                }
                let case = format!("{rule:?} (seed {seed:#x})");
                assert_eq!(unread(&member), (0, 0), "CONTROL: none yet, {case}");
                let join = node.join(4, 0);
                node.sends(&sim, &member, &join);
                node.sends(&sim, &member, &frame(4, true));
                assert_eq!(unread(&member), (2, 0), "two lost, {case}");
                SessionDrive::close(&*member);
            }
        });
    }

    /// A node that counts apart at each of two addresses, its JOINs from both by turns, lost at each what its
    /// own count there says, and no frame that came ahead of a JOIN and is read behind it is refused under
    /// zenoh's rule, by which a JOIN seeds nothing. Turned red by one count held against the other
    /// (`MulticastDispatcher::missed_by_all`), or by a JOIN that seeds a member heard at another address
    /// whatever was heard there (`MulticastDispatcher::heard_beside`).
    #[test]
    fn what_a_node_that_counts_apart_at_two_addresses_lost_is_counted_at_each() {
        each_seed(|seed| {
            for rule in rules() {
                let case = format!("{rule:?} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 8);
                let mut node = Node::new(7);
                let first = node.socket.local().port();
                let mut at = [(first, 0), (first + 1, 200_000)];
                let mut missed = 0;
                for turn in 0..4 {
                    for (port, next) in &mut at {
                        node.moves_to(*port);
                        if turn != 0 {
                            *next += 2;
                            missed += 2;
                        }
                        let join = node.join(*next, 0);
                        node.sends(&sim, &member, &join);
                        node.sends(&sim, &member, &frame(*next, true));
                        *next += 1;
                    }
                    assert_eq!(unread(&member), (missed, 0), "turn {turn}, {case}");
                }
                if rule == GroupJoinRule::Zenoh {
                    let heard = heard_by(&member);
                    let (port, next) = at[0];
                    node.moves_to(port);
                    let join = node.join(next + 1, 0);
                    node.sends(&sim, &member, &join);
                    node.sends(&sim, &member, &frame(next, true));
                    assert_eq!(heard.load(Ordering::SeqCst), 1, "behind its JOIN, {case}");
                }
                SessionDrive::close(&*member);
            }
        });
    }

    /// The frames of several members refused at their new addresses ahead of their JOINs there are noted
    /// apart, and none is counted missed. Turned red by a note of the last address alone
    /// (`MulticastDispatcher::notes_stranger`).
    #[test]
    fn members_that_move_at_once_are_told_apart_until_their_joins() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let member = member(&sim, GroupJoinRule::Pico, 8);
            // At addresses that fall to one row, in a table of any small number of them.
            let mut nodes =
                [0, 1, 2, 3].map(|nth| (Node::new(7 + nth), 7_600 + 119 * u16::from(nth)));
            for (node, _) in &mut nodes {
                let join = node.join(0, 0);
                node.sends(&sim, &member, &join);
                node.sends(&sim, &member, &frame(0, true));
            }
            for sn in [1, 2] {
                for (node, port) in &mut nodes {
                    node.moves_to(*port);
                    node.sends(&sim, &member, &frame(sn, true));
                }
            }
            for (node, _) in &mut nodes {
                let join = node.join(3, 0);
                node.sends(&sim, &member, &join);
                node.sends(&sim, &member, &frame(3, true));
            }
            assert_eq!(unread(&member), (0, 8), "seed {seed:#x}");
            SessionDrive::close(&*member);
        });
    }

    /// Each frame and each fragment of a node that is no member is counted: before its JOIN, as the
    /// group's table turns it away, once a row is free and until it takes one, and after its Close; a
    /// JOIN is none. Turned red by a count of the nodes turned away or of their JOINs, or by one that
    /// passes over a node not met yet (`MulticastDispatcher::turned_away_head`).
    #[test]
    fn each_frame_of_a_node_that_is_no_member_is_counted() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let member = member(&sim, GroupJoinRule::Pico, 2);
            let [mut first, mut second, mut third] = [7, 8, 9].map(Node::new);
            let says = |node: &mut Node, datagram: &[u8], refused: u64, what: &str| {
                node.sends(&sim, &member, datagram);
                assert_eq!(unread(&member), (0, refused), "{what} (seed {seed:#x})");
            };
            let mut close = [0; 8];
            let len = encode_multicast_close_into_slice(&mut close).expect("a close");
            let close = &close[..len];
            let part = build_fragment_wire(1, b"a part", true, true, true, false, None);
            for node in [&mut first, &mut second] {
                let join = node.join(0, 0);
                says(node, &join, 0, "a node with a row");
                says(node, &frame(0, true), 0, "its frame");
            }
            says(&mut third, &frame(0, true), 1, "one not met yet");
            let join = third.join(0, 0);
            says(&mut third, &join, 1, "one turned away");
            says(&mut third, &frame(0, true), 2, "its frame");
            says(&mut third, &part, 3, "its fragment");
            says(&mut third, &join, 3, "turned away again");
            says(&mut first, close, 3, "a member that leaves");
            says(
                &mut third,
                &frame(2, true),
                4,
                "a row is free, and it is no member",
            );
            let join = third.join(3, 0);
            says(&mut third, &join, 4, "it takes the row");
            says(&mut third, &frame(3, true), 4, "its frame is read");
            says(&mut second, close, 4, "a member that leaves");
            says(&mut third, close, 4, "the other leaves");
            let join = second.join(1, 0);
            says(&mut second, &join, 4, "one back, and room for another");
            says(
                &mut first,
                &frame(1, true),
                5,
                "one that left, and not met since",
            );
            SessionDrive::close(&*member);
        });
    }

    /// Each message of a member that the session let go of for its length is counted once: a put and a
    /// query on a key its key arena has no room for, named by a number and the rest of the key, and a
    /// message in fragments past the longest it rejoins, whatever fragments of it follow the one that
    /// took it past. The CONTROLs are a put on the key the number names, which the session keeps, and a
    /// message in fragments within the bound. Turned red by a drop that is told in the log alone (`dropped::tell` with no
    /// `dropped::count`), or by one counted at each fragment.
    #[cfg(feature = "queryable")]
    #[test]
    fn each_message_of_a_member_past_the_sessions_lengths_is_counted_once() {
        use wz_session_core::caps::PEER_KEYS_RUN_LONGER;
        use wz_session_core::driver_loop::OwedToProjection;
        use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_request};
        use wz_session_core::push_build::build_push_aliased;
        use wz_session_core::request_build::build_request_query;
        use wz_session_core::wire_key::WireKey;
        use wz_session_core_test_support as fx;
        /// The longest message the session rejoins.
        const LONGEST: usize = 3_000;
        // A build that projects a message the lent form does not represent hands it.
        if OwedToProjection::BUILT || !PEER_KEYS_RUN_LONGER {
            return;
        }
        let base = format!("demo/{}", "k".repeat(1_000));
        // Room for the key a number names, and not for a longer one beside it.
        let kept = wz_session_core::key_arena::block_bytes(base.len()).expect("a key's block");
        let limits =
            super::super::entity_tables::lowered(|l| l.select_key_arena_bytes(kept + kept / 2));
        let key = |rest| WireKey::from_parts(7, Some(rest)).expect("a key by its number");
        // The records of a frame, behind its header and its number of one byte.
        let message = |value: &[u8]| frame_of(0, value)[2..].to_vec();
        let (within, over) = (message(&[1; LONGEST - 100]), message(&[2; 2 * LONGEST]));
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let member = open_member_under(
                &sim,
                SESSION_HOST,
                0xa1,
                |config| {
                    config.link_rx.max_message_size = LONGEST;
                    config.limits = limits;
                },
                |_| {},
            );
            let mut node = Node::new(7);
            let dropped = |what: &str, messages: u64| {
                let counts = SessionApi::session_counts(&*member).expect("an open session");
                let others = (counts.unread_key_dropped, counts.frames_missed);
                assert_eq!(
                    (counts.messages_dropped, others),
                    (messages, (0, 0)),
                    "{what} (seed {seed:#x})"
                );
            };
            let join = node.join(0, 0);
            node.sends(&sim, &member, &join);
            let declares = fx::declare_envelope_decl_kexpr(fx::decl_kexpr(7, &base));
            let declares = encode_frame_with_declare(0, fx::stamped(declares), true);
            node.sends(&sim, &member, &declares);
            let put = |sn, rest| {
                let push = build_push_aliased(7, rest, b"v").expect("a put");
                encode_frame_with_push(sn, push, true)
            };
            let query = |sn, rest| {
                let query = build_request_query(5, key(rest)).expect("a query");
                encode_frame_with_request(sn, query, true)
            };
            for (what, datagram, messages) in [
                ("a put on the key it keeps", put(1, None), 0),
                ("a put on one it has no room for", put(2, Some("/x")), 1),
                ("a query on one", query(3, "/x"), 2),
            ] {
                node.sends(&sim, &member, &datagram);
                dropped(what, messages);
            }
            let mut sn = 4;
            for (what, message, messages) in [
                ("fragments within the bound", &within, 2),
                ("fragments past the bound", &over, 3),
                ("fragments past it again", &over, 4),
            ] {
                let parts: Vec<&[u8]> = message.chunks(1_000).collect();
                for (at, part) in parts.iter().enumerate() {
                    let more = at + 1 < parts.len();
                    let fragment = build_fragment_wire(sn, part, true, more, at == 0, false, None);
                    node.sends(&sim, &member, &fragment);
                    sn += 1;
                }
                dropped(what, messages);
            }
            node.sends(&sim, &member, &frame(sn, true));
            dropped("CONTROL: a put after them", 4);
            SessionDrive::close(&*member);
        });
    }

    /// What a member's frame, or a message it sends in fragments, holds from a message that does not
    /// decode on is counted, one for all of it, and the messages before it are handed: the frame
    /// passed the gate of the member's numbers, so nothing else tells of it. The CONTROLs are the
    /// same two whole. Turned red by a walk that ends at such a message in silence
    /// (`network_message::pull::hand_records`).
    #[test]
    fn what_a_member_sends_that_does_not_decode_is_counted_once() {
        // The records of a frame of one put, behind its header and its number of one byte.
        let put = frame(0, true)[2..].to_vec();
        let whole = [put.as_slice(), &put].concat();
        let cut = &whole[..whole.len() - 1];
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let member = open_member_under(&sim, SESSION_HOST, 0xa1, |_| {}, |_| {});
            let mut node = Node::new(7);
            let join = node.join(0, 0);
            node.sends(&sim, &member, &join);
            let framed = |sn, records: &[u8]| {
                let mut datagram = frame(sn, true);
                datagram.truncate(2);
                datagram.extend_from_slice(records);
                vec![datagram]
            };
            let parted = |sn, records: &[u8]| {
                let (head, tail) = records.split_at(records.len() / 2);
                vec![
                    build_fragment_wire(sn, head, true, true, true, false, None),
                    build_fragment_wire(sn + 1, tail, true, false, false, false, None),
                ]
            };
            for (what, datagrams, messages) in [
                ("CONTROL: a frame that decodes", framed(0, &whole), 0),
                ("a frame that does not", framed(1, cut), 1),
                ("CONTROL: fragments that decode", parted(2, &whole), 1),
                ("fragments that do not", parted(4, cut), 2),
                ("CONTROL: a frame after them", framed(6, &whole), 2),
            ] {
                for datagram in &datagrams {
                    node.sends(&sim, &member, datagram);
                }
                let counts = SessionApi::session_counts(&*member).expect("an open session");
                assert_eq!(
                    (counts.messages_dropped, counts.frames_missed),
                    (messages, 0),
                    "{what} (seed {seed:#x})"
                );
            }
            SessionDrive::close(&*member);
        });
    }

    /// A member's reliable frame of a put, a record whose id is of neither space and a put is read as far
    /// as the record, as one with a record that does not decode is: the first put is handed and the last is
    /// not, what was passed over is counted once and told as an error, and the group and the member stand,
    /// whose next put is handed. The CONTROL is the same frame without the record. Turned red by a member
    /// or a group ended for it, or by a record passed over in silence.
    #[test]
    fn a_record_of_neither_space_ends_a_members_frame_and_not_the_group() {
        each_seed(|seed| {
            for (record, handed, dropped) in [
                (&[][..], 2, 0),
                (&[0x08, 0x01], 1, 1),
                (&[0x18, 0x01], 1, 1),
            ] {
                let what = format!("{record:02x?} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let member = open_member_under(&sim, SESSION_HOST, 0xa1, |_| {}, |_| {});
                let heard = heard_by(&member);
                let mut node = Node::new(7);
                let join = node.join(0, 0);
                node.sends(&sim, &member, &join);
                #[cfg(feature = "query")]
                {
                    super::super::warnings::keep();
                    super::super::warnings::take_errors();
                }
                let put = frame(0, true)[2..].to_vec();
                let datagram = [&frame(0, true)[..], record, &put].concat();
                node.sends(&sim, &member, &datagram);
                assert_eq!(heard.load(Ordering::SeqCst), handed, "{what}");
                let counts = SessionApi::session_counts(&*member).expect("an open session");
                assert_eq!(counts.messages_dropped, dropped, "{what}");
                #[cfg(feature = "query")]
                if wz_session_core::dropped::DroppedLog::WRITES {
                    let told = super::super::warnings::take_errors();
                    assert_eq!(told.len() as u64, dropped, "{what}: {told:?}");
                    assert!(
                        told.iter().all(|line| line.contains("names no kind")),
                        "{what}: {told:?}"
                    );
                }
                node.sends(&sim, &member, &frame(1, true));
                assert_eq!(heard.load(Ordering::SeqCst), handed + 1, "{what}: the next");
                SessionDrive::close(&*member);
            }
        });
    }

    /// A member's put on a text that is no key expression is heard by nobody and counted once, as a link's
    /// is (`tests::dropped`). The CONTROLs are the put on a key a subscriber hears and the one on a key
    /// nobody asks for. Turned red by a put handed to nobody with no look at its key
    /// (`Session::met_none`).
    #[test]
    fn a_members_put_on_a_text_that_is_no_key_is_counted() {
        use std::sync::atomic::AtomicU64;
        each_seed(|seed| {
            for (pattern, key, handed, dropped) in [
                ("**", "demo/counted", 1, 0),
                ("**", "demo//counted", 0, 1),
                ("demo/other", "demo/counted", 0, 0),
                ("demo/other", "demo/counted/", 0, 1),
            ] {
                let what = format!("{key} beside {pattern} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let member = open_member_under(&sim, SESSION_HOST, 0xa1, |_| {}, |_| {});
                let heard = Arc::new(AtomicU64::new(0));
                let into = heard.clone();
                member
                    .declare_entity_on_wire(
                        pattern,
                        wz_capi_port::WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            wz_session_core::locality::Locality::Any,
                            wz_capi_port::SubscriberSink::shared(
                                move |_: &wz_session_core::sink::SampleRef<'_>| {
                                    into.fetch_add(1, Ordering::SeqCst);
                                },
                            ),
                        ),
                    )
                    .expect("the member declares the subscriber");
                let mut node = Node::new(7);
                let join = node.join(0, 0);
                node.sends(&sim, &member, &join);
                for sn in 0..2 {
                    let push = build_push_literal(key, b"v").expect("a put");
                    node.sends(&sim, &member, &encode_frame_with_push(sn, push, true));
                }
                assert_eq!(heard.load(Ordering::SeqCst), 2 * handed, "{what}");
                let counts = SessionApi::session_counts(&*member).expect("an open session");
                assert_eq!(counts.messages_dropped, 2 * dropped, "{what}");
                SessionDrive::close(&*member);
            }
        });
    }

    /// A put and a query a member names by a number and the rest of a key longer than the session's own are
    /// handed under the whole of it, as a link's are (`tests::long_keys`), and what they took of the key
    /// arena goes back. Turned red by a group's record handed by another body than a link's.
    #[cfg(feature = "queryable")]
    #[test]
    fn a_put_and_a_query_of_a_member_on_a_long_key_are_handed_whole() {
        use std::sync::Mutex;
        use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_request};
        use wz_session_core::push_build::build_push_aliased;
        use wz_session_core::request_build::build_request_query;
        use wz_session_core_test_support as fx;
        if !wz_session_core::caps::PEER_KEYS_RUN_LONGER {
            return;
        }
        let base = format!("demo/{}", "k".repeat(1_100));
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let member = open_member_under(&sim, SESSION_HOST, 0xa1, |_| {}, |_| {});
            let handed: Arc<Mutex<Vec<String>>> = Arc::default();
            let into = handed.clone();
            member
                .declare_entity_on_wire(
                    "demo/**",
                    wz_capi_port::WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        wz_session_core::locality::Locality::Any,
                        wz_capi_port::SubscriberSink::shared(
                            move |sample: &wz_session_core::sink::SampleRef<'_>| {
                                into.lock().unwrap().push(sample.keyexpr.to_owned());
                            },
                        ),
                    ),
                )
                .expect("the member declares the subscriber");
            let into = handed.clone();
            super::super::queryable::declare(&member, "demo/**", move |_, query, _row| {
                into.lock().unwrap().push(query.keyexpr.to_owned());
            });
            let mut node = Node::new(7);
            let join = node.join(0, 0);
            node.sends(&sim, &member, &join);
            let declares = fx::declare_envelope_decl_kexpr(fx::decl_kexpr(7, &base));
            let declares = encode_frame_with_declare(0, fx::stamped(declares), true);
            node.sends(&sim, &member, &declares);
            let used = member.key_counts().used;
            let push = build_push_aliased(7, Some("/x"), b"v").expect("a put");
            node.sends(&sim, &member, &encode_frame_with_push(1, push, true));
            let key = wz_session_core::wire_key::WireKey::from_parts(7, Some("/x"));
            let query = build_request_query(5, key.expect("a key by its number"));
            let query = encode_frame_with_request(2, query.expect("a query"), true);
            node.sends(&sim, &member, &query);
            assert_eq!(
                *handed.lock().unwrap(),
                [format!("{base}/x"), format!("{base}/x")]
            );
            assert_eq!(member.key_counts().used, used, "the room of each went back");
            SessionDrive::close(&*member);
        });
    }

    /// Each frame of a node not met yet is counted until its first JOIN, whichever node came meanwhile. The
    /// next reliable one of a node let go of as its lease ran out is read, as is what follows it: the node is
    /// back by it, and a best-effort one, which brings none back, is counted. Turned red by a frame counted
    /// of a node that goes on, or by a node back by a best-effort one (`MulticastDispatcher::judge_head`), by
    /// frames counted of a node the table turned away alone, or by one counted that is missed too
    /// (`MulticastDispatcher::turned_away_head`).
    #[test]
    fn a_frame_of_a_node_let_go_of_by_its_lease_is_read_and_one_of_a_node_not_met_is_counted() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let member = member(&sim, GroupJoinRule::Pico, 2);
            let [mut silent, mut other] = [7, 8].map(Node::new);
            let says = |node: &mut Node, datagram: &[u8], refused: u64, what: &str| {
                node.sends(&sim, &member, datagram);
                assert_eq!(unread(&member), (0, refused), "{what} (seed {seed:#x})");
            };
            let goes = || {
                sim.advance_ms(params(7).lease_ms + 1_000);
                sim.rest(&member);
                assert_eq!(
                    member.group_member_zids().len(),
                    0,
                    "CONTROL: each is let go of"
                );
            };
            let part = build_fragment_wire(2, b"a part", true, true, true, false, None);
            let join = silent.join(0, 0);
            says(&mut silent, &join, 0, "a node with a row");
            says(&mut silent, &frame(0, true), 0, "its frame");
            goes();
            says(&mut silent, &frame(1, true), 0, "its frame, back by it");
            assert_eq!(member.group_member_zids().len(), 1, "back");
            says(&mut silent, &part, 0, "its fragment");
            goes();
            says(&mut silent, &frame(0, false), 1, "its best-effort frame");
            assert_eq!(member.group_member_zids().len(), 0, "not back by that");
            says(&mut other, &frame(0, true), 2, "one not met yet");
            let join = other.join(1, 0);
            says(&mut other, &join, 2, "another node takes a row");
            says(&mut silent, &frame(1, false), 3, "one more of those");
            says(&mut silent, &frame(3, true), 3, "its reliable one is read");
            says(&mut silent, &frame(2, false), 3, "as is a best-effort one");
            assert_eq!(member.group_member_zids().len(), 2, "both there");
            SessionDrive::close(&*member);
        });
    }

    /// The frames of a node that its lease ran out for, lost while it was let go of, are counted once, by
    /// the frame it is back by or the JOIN, under either rule. The CONTROLs are one back that lost
    /// nothing, and one that began again. Turned red by numbers that go with the member let go of
    /// (`PeerCommon::clear`), by frames the node is back by that count none before them
    /// (`MulticastDispatcher::judge_head`), or by numbers of a former life
    /// (`MulticastDispatcher::frames_missed_by`).
    #[test]
    fn each_frame_lost_of_a_node_let_go_of_by_its_lease_is_counted_as_it_is_back() {
        each_seed(|seed| {
            for rule in rules() {
                let sim = Sim::new(seed);
                let member = member(&sim, rule, 2);
                let mut node = Node::new(7);
                let left_out = build_fragment_wire(4, &[], true, false, false, true, None);
                let lives = [
                    vec![
                        ("its first JOIN", node.join(0, 0), 0),
                        ("its frame", frame(0, true), 0),
                    ],
                    vec![
                        ("back by a frame, behind one lost", frame(2, true), 1),
                        ("one its sender left out", left_out, 1),
                        ("a best-effort one, behind one lost", frame(1, false), 2),
                        ("one it sent before, come again", frame(0, true), 2),
                    ],
                    vec![
                        ("back by a JOIN, three lost", node.join(7, 3), 5),
                        ("its frame", frame(7, true), 5),
                        ("a JOIN that shows none", node.join(8, 3), 5),
                    ],
                    vec![
                        ("CONTROL: back, none lost", node.join(8, 3), 5),
                        ("its frame", frame(8, true), 5),
                    ],
                    vec![
                        ("CONTROL: one that began again", node.join(0, 0), 5),
                        ("its first frame again", frame(0, true), 5),
                    ],
                ];
                for (life, steps) in lives.into_iter().enumerate() {
                    for (what, datagram, missed) in steps {
                        node.sends(&sim, &member, &datagram);
                        let what = format!("{what}, {rule:?}, life {life} (seed {seed:#x})");
                        assert_eq!(unread(&member), (missed, 0), "{what}");
                    }
                    sim.advance_ms(params(7).lease_ms + 1_000);
                    sim.rest(&member);
                    assert_eq!(
                        member.group_member_zids().len(),
                        0,
                        "CONTROL, life {life}: it is let go of"
                    );
                }
                SessionDrive::close(&*member);
            }
        });
    }

    /// A token told gone with a node its lease ran out for, whose row went to another before the node
    /// came back, is counted once as a declaration let go of: with the node, where another node takes
    /// the row that remembered it, and by itself, where the token of another takes its row past the
    /// session's quota of them. The CONTROLs are the node back in another life, whose tokens ended with
    /// the one before, and a node that takes no row of another. Turned red by a row taken with nothing
    /// said (`MulticastDispatcher::takes_row`), or by a token bound in the place of another as in an
    /// empty one (`DeclareCame::lost_a_row`).
    #[test]
    fn each_token_let_go_of_for_room_while_its_node_is_away_is_counted() {
        use wz_capi_port::{ListenerAsk, LivelinessSink, WireKey};
        use wz_session_core::declare::liveliness_sample::LivelinessSample;
        use wz_session_core::frame_encode::encode_frame_with_declare;
        use wz_session_core::limit_binding::Quota;
        use wz_session_core_test_support as fx;
        // The rows the table has before it grows, each of which remembers a node here.
        const ROWS: usize = if crate::arena::MADE_MEMBERS == 0 {
            1
        } else {
            crate::arena::MADE_MEMBERS
        };
        let token = |id: u64| {
            let key = format!("demo/alive/{id}");
            let token = fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(&key)));
            encode_frame_with_declare(0, fx::stamped(token), true)
        };
        let dropped = |member: &EngineHold<MemberEngine>| {
            let counts = SessionApi::session_counts(&**member).expect("an open session");
            (counts.messages_dropped, counts.unread_key_dropped)
        };
        let watches = |member: &EngineHold<MemberEngine>| {
            let sink = LivelinessSink::shared(|_: LivelinessSample<'_>| {});
            let ask = ListenerAsk::liveliness_subscriber(false, sink);
            member
                .declare_entity_on_wire("demo/alive/**", WireKey::literal(), None, ask)
                .expect("the engine has liveliness");
        };
        let lease_ms = params(7).lease_ms;
        each_seed(|seed| {
            for comes_back in [false, true] {
                let case = format!("comes back {comes_back} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let member = member(&sim, GroupJoinRule::Pico, ROWS);
                watches(&member);
                let mut nodes: Vec<Node> = (0..ROWS)
                    .map(|nth| Node::new(7 + u8::try_from(nth).expect("a host of the net")))
                    .collect();
                for node in &mut nodes {
                    let join = node.join(0, 0);
                    node.sends(&sim, &member, &join);
                    node.sends(&sim, &member, &token(5));
                }
                assert_eq!(member.group_member_zids().len(), ROWS, "CONTROL: {case}");
                sim.advance_ms(lease_ms + 1_000);
                sim.rest(&member);
                assert_eq!(member.group_member_zids().len(), 0, "CONTROL: {case}");
                assert_eq!(dropped(&member), (0, 0), "CONTROL: each kept, {case}");
                let mut comes = if comes_back {
                    nodes.swap_remove(0)
                } else {
                    Node::new(250)
                };
                let join = comes.join(0, 0);
                comes.sends(&sim, &member, &join);
                assert_eq!(member.group_member_zids().len(), 1, "CONTROL: {case}");
                assert_eq!(dropped(&member), (u64::from(!comes_back), 0), "{case}");
                SessionDrive::close(&*member);
            }

            let case = format!("past the quota (seed {seed:#x})");
            let sim = Sim::new(seed);
            let limits = super::super::entity_tables::lowered(|limits| {
                limits.select_max_remote_decls(Quota::at_most(1))
            });
            let member = open_member_under(
                &sim,
                SESSION_HOST,
                0xa1,
                |config| config.limits = limits,
                |_| {},
            );
            watches(&member);
            let [mut silent, mut other] = [7, 8].map(Node::new);
            let join = silent.join(0, 0);
            silent.sends(&sim, &member, &join);
            silent.sends(&sim, &member, &token(5));
            sim.advance_ms(lease_ms / 2);
            sim.rest(&member);
            let join = other.join(0, 0);
            other.sends(&sim, &member, &join);
            sim.advance_ms(lease_ms / 2 + 1_000);
            sim.rest(&member);
            assert_eq!(member.group_member_zids().len(), 1, "CONTROL: {case}");
            assert_eq!(dropped(&member), (0, 0), "CONTROL: {case}");
            other.sends(&sim, &member, &token(5));
            assert_eq!(dropped(&member), (1, 0), "{case}");
            SessionDrive::close(&*member);
        });
    }
}
