// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A droppable put kept out of its group's send place by a thread that runs no more for as long as it
//! waits: it is laid for the group and answered, and leaves before what is sent of its priority after it.
//! The orders of the two threads are searched by the model checker (`wz_host_sync::model`).

use wz_host_sync::model::scope;

use super::super::sim::drawn_schedules;
use super::*;

/// The key of the puts here.
const KEY: &str = "demo/group/laid";

/// A put of `marked`, a datagram of its own, on the group of `member`.
fn put(
    member: &MemberEngine,
    marked: u8,
    congestion: CongestionControl,
) -> Result<usize, FanoutError> {
    member.publish_on_wire_all(
        KEY,
        &WireKey::literal(),
        &[marked; PAYLOAD.len()],
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    )
}

/// A droppable delete on the group of `member`.
fn delete(member: &MemberEngine) -> Result<usize, FanoutError> {
    member.publish_on_wire_all(
        KEY,
        &WireKey::literal(),
        &[],
        &PublishOptions::del()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop),
    )
}

/// The puts of `marks` made by another thread of the program, one after another, while this one holds the
/// place of `member`'s group and runs no more: each is answered as sent, and none left meanwhile.
fn laid_beside_a_holder(sim: &Sim, member: &MemberEngine, marks: &[u8]) {
    let sent = sim.sent_to_group(GROUP_AT);
    scope(|threads| {
        member
            .holding_the_group_place(|| {
                let other = threads.spawn(|| {
                    for mark in marks {
                        assert_eq!(put(member, *mark, CongestionControl::Drop), Ok(0), "{mark}");
                    }
                });
                other.join();
            })
            .expect("the group's row holds its send part");
    });
    assert_eq!(sim.sent_to_group(GROUP_AT), sent, "CONTROL: held");
}

/// The marks of the puts `reader` holds, in the order they were sent.
fn marks_read(reader: &mut SimUdpSocket) -> Vec<u8> {
    let marked = |datagram: Vec<u8>| {
        let mut runs = datagram.windows(PAYLOAD.len());
        runs.find(|run| run.iter().all(|byte| *byte == run[0]))
            .map(|run| run[0])
    };
    read_all(reader).into_iter().filter_map(marked).collect()
}

/// Puts made while another thread holds the group's place and runs no more are answered as sent and heard
/// once each, in their order, as the session is read next. Turned red by a put dropped at a held place
/// (`Session::group_leg_place`), or by a row its reader leaves with puts laid for it
/// (`Session::send_owed_places`).
#[test]
fn a_put_kept_out_of_the_groups_place_is_sent_at_the_next_read() {
    drawn_schedules(|sim| {
        let member = filling_member_of(sim, |_| {}, |_| {});
        let mut reader = group_reader();
        laid_beside_a_holder(sim, &member, &[1, 2]);
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!(marks_read(&mut reader), [1, 2]);
        assert_eq!(member.messages_lost_on_the_books(), 0);
        SessionDrive::close(&*member);
    });
}

/// A droppable put that finds the group's place taken is answered within its one wait however long the
/// thread that keeps it from the place stands still: with the place in its hands, or given it as it slept
/// for it and not yet awake. That thread's put stands still after each number of the points it passes. The
/// droppable put is then sent or counted lost, once, and one refused is counted. CONTROL: in some order the
/// place was the sleeping thread's and the put took it, its own wait over. Turned red by a wait for the place that ends
/// with the other's take alone (`RawLock::try_lock_for`).
#[test]
fn a_put_that_finds_the_groups_place_taken_is_answered_in_its_wait() {
    use super::super::sim::in_one_order;
    use core::sync::atomic::Ordering;
    use wz_host_sync::model::{now_ns, stand_back_after, stood_back};
    use wz_host_sync::Parker;
    const STILL_NS: u64 = 1_000_000_000;
    let mut late = Vec::new();
    for handed in [false, true] {
        let mut waited_and_sent = false;
        for points in 0.. {
            let (stood, waited_us, own, found) = in_one_order(move |sim| {
                let member = filling_member_of(sim, |_| {}, |_| {});
                let mut reader = group_reader();
                let (stood, waited_ns, own) = scope(|threads| {
                    let start = || {
                        let other = threads.spawn(|| {
                            stand_back_after(points, STILL_NS);
                            let sent = put(&member, 0xb, CongestionControl::Block);
                            assert_eq!(sent, Ok(0), "the put that stood still");
                            stood_back()
                        });
                        // Until the other sleeps, stands still or is done.
                        Parker::new().park_timeout_ns(1);
                        other
                    };
                    let other = if handed {
                        let held = member.holding_the_group_place(start);
                        held.expect("the group's row holds its send part")
                    } else {
                        start()
                    };
                    let began = now_ns();
                    let own = put(&member, 0xd, CongestionControl::Drop);
                    let waited_ns = now_ns() - began;
                    (other.join(), waited_ns, own)
                });
                let _ = SessionDrive::read(&*member, false);
                let sent = marks_read(&mut reader)
                    .iter()
                    .filter(|mark| **mark == 0xd)
                    .count();
                let lost = member.messages_lost_on_the_books() as usize;
                let refused = own == Err(FanoutError::HeldConduit);
                let case = format!("{handed}, {points}: {own:?}, {lost} lost");
                assert_eq!(sent + lost, 1, "{case}");
                assert!(own == Ok(0) || refused && lost == 1, "{case}");
                SessionDrive::close(&*member);
                let found = member.takes.puts_found_held.load(Ordering::Relaxed);
                (stood, waited_ns / 1_000, own, found)
            });
            if !stood {
                break;
            }
            waited_and_sent |= own == Ok(0) && waited_us == DROP_WAIT;
            if found > 0 && waited_us > DROP_WAIT {
                late.push((handed, points, waited_us));
            }
        }
        assert!(waited_and_sent || !handed, "CONTROL: took the place handed");
    }
    assert!(
        late.is_empty(),
        "answered late (handed, points, us): {late:?}"
    );
}

/// A droppable put on a group is answered within its one wait before a drop, and a look beside it, wherever
/// it stood as another thread took the session and runs no more: on a group that has room, and on a full
/// one. It leaves, or is counted lost once. CONTROL: in some order it did not leave, and from a group
/// that has room in some it did. Turned red by a take of the session that no time bounds on the put's way
/// (`Session::live_in_turn`, `Session::count_missed_on`).
#[cfg(feature = "send-wait")]
#[test]
fn a_put_on_the_group_is_answered_in_its_wait_wherever_the_session_is_kept_from_it() {
    use super::super::sim::in_one_order;
    use wz_host_sync::model::{now_ns, stand_back_after, stood_back};
    use wz_host_sync::Parker;
    const MS_NS: u64 = 1_000_000;
    /// The put's wait, a look, and the two turns of the clock a wait may end within.
    const MOST_NS: u64 = DROP_WAIT * 1_000 + 3 * MS_NS;
    let (mut late, mut runs) = (Vec::new(), Vec::new());
    for full in [false, true] {
        let mut came_to = [0; 2];
        for points in 0.. {
            let (stood, took_ns, own, left) = in_one_order(move |sim| {
                let member = filling_member_of(sim, |_| {}, |_| {});
                sim.spend_idle_waits();
                let mut reader = group_reader();
                if full {
                    sim.fill_group(GROUP_AT);
                }
                let clock = sim.clock();
                let answered = Parker::new();
                let (stood, took_ns, own) = scope(|threads| {
                    let holder = threads.spawn(|| {
                        member.holding_as_a_step(|| {
                            // The session's clock goes by as the host's does.
                            for _ in 0..200 {
                                if answered.park_timeout_ns(MS_NS) {
                                    break;
                                }
                                clock.advance_ms(1);
                            }
                        });
                    });
                    stand_back_after(points, 0);
                    let began = now_ns();
                    let own = put(&member, 0xd, CongestionControl::Drop);
                    let took_ns = now_ns() - began;
                    let stood = stood_back();
                    answered.unpark();
                    holder.join();
                    (stood, took_ns, own)
                });
                let _ = SessionDrive::read(&*member, false);
                let left = marks_read(&mut reader).len();
                let lost = member.messages_lost().expect("no call of the session's");
                assert_eq!(
                    left + lost as usize,
                    1,
                    "full {full}, {points}: {own:?}, {lost} lost"
                );
                SessionDrive::close(&*member);
                (stood, took_ns, own, left != 0)
            });
            came_to[usize::from(left)] += 1;
            if took_ns > MOST_NS {
                late.push((full, points, took_ns / 1_000, own));
            }
            if !stood {
                break;
            }
        }
        runs.push((came_to, full));
    }
    assert!(
        late.is_empty(),
        "answered late (full, points, us, answer): {late:?}"
    );
    for ([unheard, heard], full) in runs {
        assert!(
            unheard > 0 && (full || heard > 0),
            "CONTROL: {full}: {heard} left"
        );
    }
}

/// A droppable put that finds the place of its group held and then that of the link beside it, each until
/// the put answered, is given one wait before a drop for the two and a look for the second, and not a
/// wait for each: it is answered as sent and laid for both, and both hear it. What is read is how long
/// its turns were given, and no clock. CONTROL: it found both places held. Turned red by a wait its
/// groups' legs begin and its links' are not told of (`Session::put_on_group_rows`).
#[cfg(all(feature = "multicast-beside-unicast", wz_peer_progress))]
#[test]
fn a_put_kept_out_of_its_groups_place_and_its_links_waits_once_in_all() {
    use core::sync::atomic::Ordering;
    use wz_host_sync::Parker;
    use wz_runtime_coop::session_drive::LOOK_US;

    drawn_schedules(|sim| {
        let (member, peers) = super::one_limit::member_beside(sim, 1, |_| {}, |_| {});
        let member: &MemberEngine = &member;
        let mut reader = group_reader();
        let clock = sim.clock();
        let (group_taken, link_taken) = (Parker::new(), Parker::new());
        let (group_ends, link_ends) = (Parker::new(), Parker::new());
        let own = scope(|threads| {
            let group = threads.spawn(|| {
                member
                    .holding_the_group_place(|| {
                        group_taken.unpark();
                        // The put waits on this place by now: its wait goes by on the session's clock
                        // as it does on the host's.
                        Parker::new().park_timeout_ns(1_000_000);
                        clock.advance_ms(DROP_WAIT / 1_000);
                        group_ends.park();
                    })
                    .expect("the group's row holds its send part");
            });
            let link = threads.spawn(|| {
                member
                    .holding_the_send_place_of(0, || {
                        link_taken.unpark();
                        link_ends.park();
                    })
                    .expect("the peer's face holds its link at the first place");
            });
            group_taken.park();
            link_taken.park();
            let own = put(member, 7, CongestionControl::Drop);
            group_ends.unpark();
            link_ends.unpark();
            group.join();
            link.join();
            own
        });
        assert_eq!(own, Ok(0), "answered as sent");
        let found = member.takes.puts_found_held.load(Ordering::SeqCst);
        assert_eq!(found, 2, "CONTROL: both places were held");
        let given_us = member.takes.turns_given_us.load(Ordering::SeqCst);
        assert_eq!(given_us, DROP_WAIT + LOOK_US, "one wait, and a look");
        SessionDrive::read(member, false).expect("the session reads");
        assert_eq!(marks_read(&mut reader), [7]);
        assert_eq!(member.messages_lost_on_the_books(), 0);
        drop(peers);
        SessionDrive::close(member);
    });
}

/// A droppable put that waits for the room of its group and of the link beside it, and finds the group's
/// place held by a thread that runs no more once it comes back, is answered within what is left of its
/// one wait, laid for the group. CONTROL: it waited for the room, and found the place held. Turned red by
/// a pass after the first that waits for the place with no bound (`GroupsBehind::of`), which leaves the
/// two threads waiting for each other.
#[cfg(all(feature = "multicast-beside-unicast", wz_peer_progress))]
#[test]
fn a_put_back_from_a_wait_waits_for_its_groups_place_in_what_is_left() {
    use core::sync::atomic::Ordering;
    use std::sync::Arc;
    use wz_host_sync::Parker;

    let kept = super::one_limit::Scene::kept(wz_host_test_support::seeds::SEEDS[0], 1);
    drawn_schedules(move |sim| {
        let (member, peers) = super::one_limit::member_beside(sim, 1, |_| {}, |_| {});
        let member: &MemberEngine = &member;
        sim.withhold_room(peers[0].1);
        for _ in 0..kept {
            assert_eq!(put(member, 6, CongestionControl::Block), Ok(0));
        }
        sim.fill_group_refusing(GROUP_AT, 0, FULL_FOR);
        let (waits, held) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
        let answered = Parker::new();
        sim.beside_withheld_room({
            let (waits, held) = (Arc::clone(&waits), Arc::clone(&held));
            move || {
                waits.unpark();
                held.park();
            }
        });
        let own = scope(|threads| {
            let holder = threads.spawn(|| {
                waits.park();
                member
                    .holding_the_group_place(|| {
                        held.unpark();
                        answered.park();
                    })
                    .expect("the group's row holds its send part");
            });
            let own = put(member, 7, CongestionControl::Drop);
            answered.unpark();
            holder.join();
            own
        });
        assert_eq!(own, Ok(0), "laid for the group");
        let found = member.takes.puts_found_held.load(Ordering::SeqCst);
        assert!(found > 0, "CONTROL: the place was held");
        let given_us = member.takes.turns_given_us.load(Ordering::SeqCst);
        assert!(given_us <= DROP_WAIT, "given {given_us} us more");
        drop(peers);
        SessionDrive::close(member);
    });
}

/// A put made once the holder let go leaves behind the one laid before it, whichever thread made either.
/// Turned red by a send on the group that offers its own first (`GroupTx::owed_first`).
#[test]
fn a_put_on_the_group_leaves_behind_one_laid_before_it() {
    drawn_schedules(|sim| {
        for congestion in [CongestionControl::Drop, CongestionControl::Block] {
            let member = filling_member_of(sim, |_| {}, |_| {});
            let mut reader = group_reader();
            laid_beside_a_holder(sim, &member, &[1]);
            assert_eq!(put(&member, 2, congestion), Ok(0));
            assert_eq!(marks_read(&mut reader), [1, 2], "{congestion:?}");
            SessionDrive::close(&*member);
        }
    });
}

/// A put laid for a group whose socket has no room stays laid until it has, and a droppable one made
/// meanwhile is dropped behind it, told its caller and counted once. Turned red by a put laid that is let
/// go of at the first want of room (`GroupTx::send_laid`), or by a row that is not due while one lies
/// laid for it (`GroupPump::due_us`).
#[test]
fn a_put_laid_for_a_full_group_waits_for_its_room() {
    drawn_schedules(|sim| {
        let member = filling_member_of(sim, |_| {}, |_| {});
        sim.spend_idle_waits();
        let mut reader = group_reader();
        laid_beside_a_holder(sim, &member, &[1]);
        sim.fill_group(GROUP_AT);
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!(marks_read(&mut reader), [] as [u8; 0], "CONTROL: no room");
        assert_eq!(member.messages_lost_on_the_books(), 0);
        sim.drain_group(GROUP_AT);
        SessionDrive::read(&*member, false).expect("the session reads");
        assert_eq!(marks_read(&mut reader), [1], "once it has room");
        assert_eq!(member.messages_lost_on_the_books(), 0);
        SessionDrive::close(&*member);
    });
}

/// A droppable put that waits for its full group's room, its link's place held by a thread that runs no more,
/// is laid for the link and answered as sent, as one of no group is: the peer hears it once as the session is
/// read next. CONTROL: no datagram left for the group. Turned red by a first pass made in the wait that lays
/// nothing (`Session::later_pass`), whose put the peer never hears.
#[cfg(all(feature = "multicast-beside-unicast", wz_face_places, wz_send_waits))]
#[test]
fn a_put_kept_out_of_its_links_place_as_it_waits_for_its_group_is_laid_for_the_link() {
    use crate::tests::CatchAll;
    drawn_schedules(|sim| {
        let to = SocketAddr::new(SESSION_HOST, 7447);
        let listens = |config: &mut crate::tests::Stated| {
            config.lease_ms = 180_000;
            config.max_faces = 1;
            config.set_listen(vec![format!("tcp/{to}")]);
        };
        let member = filling_member_of(sim, listens, |_| {});
        let client = wz_session_core::WhatAmI::Client;
        let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        let peer = sim.tcp_stand_in_dialling_with(host, to, 0xc1, client, CatchAll::Held);
        sim.reads_until(&member, "the peer's link", || {
            peer.established() && member.faces_up() == 1
        });
        sim.rest(&member);
        sim.spend_idle_waits();
        sim.fill_group(GROUP_AT);
        let sent = sim.sent_to_group(GROUP_AT);
        let own = scope(|threads| {
            member.holding_the_send_place_of(0, || {
                let own = threads.spawn(|| put(&member, 1, CongestionControl::Drop));
                own.join()
            })
        });
        assert_eq!(own, Some(Ok(0)), "laid for the link");
        assert_eq!(sim.sent_to_group(GROUP_AT), sent, "CONTROL: no room");
        sim.rest(&member);
        let heard = peer.seen(|seen| seen.samples.len());
        assert_eq!(heard, 1, "once, as the session was read");
        SessionDrive::close(&*member);
    });
}

/// A close sends what is laid for its group ahead of the group's end, and waits for the group's room for it
/// as for a link's: what no room comes for is counted lost, once each. Turned red by a close that leaves the
/// group with puts laid (`Session::end_kept_puts`), or by a group let go of with them uncounted
/// (`let_go_laid`).
#[test]
fn a_close_sends_what_is_laid_for_its_group_or_counts_it_lost() {
    // Outside the model: the looks of a close at a group that stays full are more than it runs.
    each_seed(|seed| {
        for (full_us, left) in [(0, 0), (FULL_FOR, 0), (u64::MAX, 2)] {
            let case = format!("full for {full_us} us, seed {seed:#x}");
            let sim = Sim::new(seed);
            let none = |config: &mut crate::tests::Stated| config.tx_queue.wait_before_drop_us = 0;
            let member = filling_member_of(&sim, none, |_| {});
            sim.waits_block();
            sim.spend_idle_waits();
            let mut reader = group_reader();
            // The put that waits for no turn is laid at once, whichever thread the holder is.
            member
                .holding_the_group_place(|| {
                    for mark in [1, 2] {
                        assert_eq!(put(&member, mark, CongestionControl::Drop), Ok(0), "{case}");
                    }
                })
                .expect("the group's row holds its send part");
            assert_eq!(marks_read(&mut reader), [] as [u8; 0], "CONTROL: {case}");
            sim.fill_group_for(GROUP_AT, full_us);
            SessionDrive::close(&*member);
            assert_eq!(marks_read(&mut reader), [1, 2][left..], "{case}");
            assert_eq!(member.messages_lost_on_the_books(), left as u64, "{case}");
        }
    });
}

/// The thread that stands still in [`beside_a_close`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stands {
    Put,
    Close,
}

/// A droppable put, or a delete, of a member the library drives or its program does, beside the close
/// of the session, while this thread keeps the group's place past the put's wait: the thread that
/// `stands` stands still for a second after `points` of the points it passes, and the close comes
/// `after_ns` behind the put. Whether it did, and
/// whether the put was sent: the group then heard it ahead of the Close and none is counted lost, and any
/// other is told the close.
fn beside_a_close(
    deletes: bool,
    by_the_library: bool,
    stands: Stands,
    (points, after_ns): (usize, u64),
) -> (bool, bool) {
    use super::super::sim::in_one_order;
    use wz_host_sync::model::{stand_back_after, stood_back};
    use wz_host_sync::Parker;
    use wz_session_core::wire_const::T_MID_CLOSE;
    const STILL_NS: u64 = 1_000_000_000;
    in_one_order(move |sim| {
        let case =
            format!("deletes {deletes}, library {by_the_library}, {stands:?} {points} {after_ns}");
        let member = filling_member_of(sim, |_| {}, |_| {});
        if by_the_library {
            member.driven_by_the_library();
        }
        let mut reader = group_reader();
        let (own, stood) = scope(|threads| {
            let held = member.holding_the_group_place(|| {
                let own = threads.spawn(|| {
                    if stands == Stands::Put {
                        stand_back_after(points, STILL_NS);
                    }
                    let own = if deletes {
                        delete(&member)
                    } else {
                        put(&member, 0xd, CongestionControl::Drop)
                    };
                    (own, stood_back())
                });
                Parker::new().park_timeout_ns(after_ns);
                let closed = threads.spawn(|| {
                    if stands == Stands::Close {
                        stand_back_after(points, STILL_NS);
                    }
                    SessionDrive::close(&*member);
                    stood_back()
                });
                Parker::new().park_timeout_ns(2 * DROP_WAIT * 1_000);
                (own, closed)
            });
            let (own, closed) = held.expect("the group's row holds its send part");
            let ((own, stood), closed) = (own.join(), closed.join());
            let stood = match stands {
                Stands::Put => stood,
                Stands::Close => closed,
            };
            (own, stood)
        });
        let heard = read_all(&mut reader);
        let last = heard.last().map(|said| said[0] & 0x1f);
        assert_eq!(last, Some(T_MID_CLOSE), "{case}: the Close is the last");
        let named = |said: &&Vec<u8>| said.windows(KEY.len()).any(|at| at == KEY.as_bytes());
        let sent = heard.iter().filter(named).count();
        let lost = member.messages_lost_on_the_books();
        assert_eq!(
            sent,
            usize::from(own.is_ok()),
            "{case}: {own:?}, {lost} lost"
        );
        match own {
            Ok(_) => assert_eq!(lost, 0, "{case}"),
            Err(told) => assert_eq!(told, FanoutError::SessionClosed, "{case}"),
        }
        (stood, sent != 0)
    })
}

/// A droppable put that finds its group's place taken as the session closes is on the group ahead of the
/// Close where it was answered as sent, and told the close otherwise, wherever either of the two threads
/// stands still. CONTROL: some order gives each. Turned red by a put laid once the close looked at what
/// lies laid for the last time (`Session::end_kept_puts`).
#[test]
fn a_put_kept_out_of_the_groups_place_beside_a_close_leaves_before_it_or_is_told_it() {
    for deletes in [false, true] {
        for by_the_library in [false, true] {
            for stands in [Stands::Put, Stands::Close] {
                let mut came_to = [0; 2];
                // The close comes as the put begins to wait for the place, or once its wait is over.
                for after_ns in [1, (DROP_WAIT + 1) * 1_000] {
                    for points in 0.. {
                        let at = (points, after_ns);
                        let (stood, sent) = beside_a_close(deletes, by_the_library, stands, at);
                        came_to[usize::from(sent)] += 1;
                        if !stood {
                            break;
                        }
                    }
                }
                let case = format!("deletes {deletes}, library {by_the_library}, {stands:?}");
                assert!(
                    came_to.iter().all(|runs| *runs > 0),
                    "CONTROL: {case}: {came_to:?}"
                );
            }
        }
    }
}

/// What a close of a member beside a put on its group whose thread stands still came to.
struct CameTo {
    /// How long the close took in all, in microseconds.
    took_us: u64,
    /// The marks of the puts answered as sent.
    answered: Vec<u8>,
    /// The marks the group heard.
    heard: Vec<u8>,
    /// The messages the log says never left.
    said: usize,
}

/// A close of a member the library drives or its program does, beside a put of `congestion` on its group
/// whose thread stands still after `at` of its steps for twice as long as a close may take, and, where
/// `another`, behind a droppable put that another thread made meanwhile: `None` where the first has no
/// such step.
fn close_beside_a_put_that_stands(
    by_the_library: bool,
    congestion: CongestionControl,
    another: bool,
    at: usize,
) -> Option<CameTo> {
    use super::super::sim::in_one_order;
    use super::super::warnings;
    use wz_host_sync::model::{now_ns, stand_back_after, stood_back};
    use wz_host_sync::Parker;
    in_one_order(move |sim| {
        let member = filling_member_of(sim, |_| {}, |_| {});
        if by_the_library {
            member.driven_by_the_library();
        }
        let mut reader = group_reader();
        let sends = |mark, congestion| put(&member, mark, congestion).is_ok().then_some(mark);
        warnings::keep();
        let came_to = scope(|threads| {
            let first = threads.spawn(|| {
                warnings::keep();
                stand_back_after(at, 1_000 * STANDS_US);
                let answered = sends(0xb, congestion);
                (answered, warnings::never_left(1, false), stood_back())
            });
            // Until the put stands or is done.
            Parker::new().park_timeout_ns(1);
            let second = another.then(|| sends(0xd, CongestionControl::Drop));
            let began = now_ns();
            SessionDrive::close(&*member);
            let took_us = (now_ns() - began) / 1_000;
            let (answered, said, stood) = first.join();
            stood.then(|| CameTo {
                took_us,
                answered: answered.into_iter().chain(second.flatten()).collect(),
                heard: Vec::new(),
                said: said + warnings::never_left(1, false),
            })
        })?;
        Some(CameTo {
            heard: marks_read(&mut reader),
            ..came_to
        })
    })
}

/// All a close waits for, in microseconds.
const CLOSE_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;

/// How long a thread stands still inside its put, in microseconds.
const STANDS_US: u64 = 2 * CLOSE_US;

/// A close ends within its one time wherever a thread stands still inside a put on its group: with the
/// group's place in its hands, a lock of the session's, or none. Each put answered as sent, that one and
/// one made meanwhile by another thread, is heard or said in the log to have never left, once. Turned red
/// by a wait of the close that reads no time of its own, and by a close that goes with what another thread
/// holds left to nobody. Off the forms that leave the rest of a close to the thread it waits for
/// (`wz_close_hands_on`), as `task-deadlines` says of a build without it ("wait as long as the task's
/// threads take, as zenoh-pico's"), the close waits for that thread and no longer.
#[test]
fn a_close_ends_within_its_time_wherever_a_put_on_its_group_stands() {
    let (mut late, mut untold) = (Vec::new(), Vec::new());
    for (by_the_library, another) in [(false, false), (false, true), (true, false), (true, true)] {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let case = format!("library {by_the_library}, {congestion:?}, another {another}");
            let mut stood = 0;
            while let Some(came_to) =
                close_beside_a_put_that_stands(by_the_library, congestion, another, stood)
            {
                let CameTo {
                    took_us,
                    answered,
                    heard,
                    said,
                } = came_to;
                // Past the thread's stand the close has its own time again.
                let within_us = match cfg!(wz_close_hands_on) {
                    true => CLOSE_US,
                    false => STANDS_US + CLOSE_US,
                };
                if took_us > within_us {
                    late.push(format!("{case} {stood}: {took_us}"));
                }
                let heard_of = answered.iter().filter(|mark| heard.contains(mark)).count();
                if heard_of + said != answered.len() || heard_of != heard.len() {
                    untold.push(format!(
                        "{case} {stood}: {answered:?} answered, {heard:?} heard, {said} said"
                    ));
                }
                stood += 1;
            }
            assert!(stood > 0, "CONTROL: {case}: the put stood");
        }
    }
    assert!(
        late.is_empty() && untold.is_empty(),
        "late: {late:#?}, untold: {untold:#?}"
    );
}

/// A program's wait for what its session sent waits for a put laid for the group, and ends once it left.
/// Turned red by a wait that does not read what lies laid for the group's row.
#[cfg(feature = "send-wait")]
#[test]
fn a_wait_for_what_was_sent_waits_for_a_put_laid_for_the_group() {
    drawn_schedules(|sim| {
        let member = filling_member_of(sim, |_| {}, |_| {});
        let waited = |given_ms| {
            member.send_wait(given_ms, &|| {
                let _ = SessionDrive::step_once(&*member, 0);
            })
        };
        assert_eq!(waited(0), Some(0), "CONTROL");
        laid_beside_a_holder(sim, &member, &[1]);
        assert_eq!(waited(0), Some(1), "laid");
        assert_eq!(waited(500), Some(0), "sent");
        SessionDrive::close(&*member);
    });
}
