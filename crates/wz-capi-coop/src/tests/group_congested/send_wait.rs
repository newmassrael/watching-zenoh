// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program's wait for what its session sent (`Session::send_wait`) on a group: a frame the group's
//! full socket refused, which the link holds under `multicast-send-hold`, is waited for as what a
//! link's stream left is, and each member of the group is a receiver.

use super::*;

/// The time each wait is given.
const GIVEN_MS: u32 = 500;

/// The wait of `member`, stepped by it as a program steps its session.
fn waited(member: &MemberEngine, given_ms: u32) -> Option<usize> {
    member.send_wait(given_ms, &|most_ms| {
        SessionDrive::step_once(member, most_ms)
    })
}

/// A token declared while the group's socket has no room is waited for until the group is told it, in
/// every build, the group's link holding nothing. The CONTROLs are the wait before it, which finds
/// nothing, and the reader, which got nothing while the socket was full. Turned red by a wait that
/// does not read what the group's join has yet to be told (`GroupNotes::holds_declarations`).
#[cfg(feature = "liveliness")]
#[test]
fn a_wait_ends_as_the_group_is_told_what_was_declared() {
    use wz_capi_port::ListenerAsk;
    const TOKEN: &str = "demo/waited/token";
    each_seed(|seed| {
        let (sim, member) = open_filling(seed, |_| {});
        sim.spend_idle_waits();
        assert_eq!(waited(&member, GIVEN_MS), Some(0), "CONTROL seed {seed:#x}");
        let mut reader = group_reader();
        let names_the_token = |read: &[Vec<u8>]| {
            read.iter()
                .filter(|datagram| {
                    let mut texts = datagram.windows(TOKEN.len());
                    texts.any(|text| text == TOKEN.as_bytes())
                })
                .count()
        };
        sim.fill_group(GROUP_AT);
        member
            .declare_entity_on_wire(TOKEN, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the token is declared");
        assert_eq!(waited(&member, 0), Some(1), "seed {seed:#x}: untold");
        assert_eq!(
            names_the_token(&read_all(&mut reader)),
            0,
            "CONTROL seed {seed:#x}"
        );
        sim.drain_group(GROUP_AT);
        assert_eq!(waited(&member, GIVEN_MS), Some(0), "seed {seed:#x}: room");
        assert_eq!(
            names_the_token(&read_all(&mut reader)),
            1,
            "seed {seed:#x}: told as the wait ended"
        );
        SessionDrive::close(&*member);
    });
}

/// A wait for a group whose socket is full ends at its time and says one of them holds some still,
/// and once the socket has room it ends with the put sent, once, and nothing lost. The CONTROLs are the
/// wait before the put, which finds nothing, and the reader, which got nothing while the socket was
/// full. Turned red by a wait that does not ask the group's link what it keeps
/// (`GroupTx::holds_unsent`), which ends at once.
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_wait_ends_as_the_groups_socket_took_what_it_was_handed() {
    const GIVEN_US: u64 = GIVEN_MS as u64 * 1_000;
    each_seed(|seed| {
        let (sim, member) = open_holding(seed);
        sim.spend_idle_waits();
        assert_eq!(waited(&member, GIVEN_MS), Some(0), "CONTROL seed {seed:#x}");
        let mut reader = group_reader();
        let holds_the_put = |read: &[Vec<u8>]| {
            read.iter()
                .filter(|datagram| datagram.windows(PAYLOAD.len()).any(|part| part == PAYLOAD))
                .count()
        };
        sim.fill_group(GROUP_AT);
        put_with(&sim, &member, CongestionControl::Drop);
        let from_us = sim.clock().now_us();
        assert_eq!(waited(&member, 0), Some(1), "seed {seed:#x}: held");
        assert_eq!(
            sim.clock().now_us(),
            from_us,
            "seed {seed:#x}: a look waits for nothing"
        );
        assert_eq!(waited(&member, GIVEN_MS), Some(1), "seed {seed:#x}: full");
        let took_us = sim.clock().now_us() - from_us;
        // A wait of the world that has something to turn ends with the clock standing, and is counted
        // as the time it was made for.
        assert!(
            (GIVEN_US - DROP_WAIT..GIVEN_US + DROP_WAIT).contains(&took_us),
            "seed {seed:#x}: ended after {took_us} us"
        );
        assert_eq!(
            holds_the_put(&read_all(&mut reader)),
            0,
            "CONTROL seed {seed:#x}"
        );
        sim.drain_group(GROUP_AT);
        assert_eq!(waited(&member, GIVEN_MS), Some(0), "seed {seed:#x}: room");
        assert_eq!(
            holds_the_put(&read_all(&mut reader)),
            1,
            "seed {seed:#x}: sent as the wait ended"
        );
        assert_eq!(member.messages_lost(), Some(0), "seed {seed:#x}");
        SessionDrive::close(&*member);
    });
}

/// A wait for a group whose socket is full, or for the batch a program keeps open that a full socket
/// took nothing of, sleeps until the socket has room and asks no more often while it is full for twice as
/// long. The CONTROLs are the look that finds the put held, and the reader, which gets it once. Turned red
/// by a wait that looks at the group again each millisecond, or by one that names no room for the open
/// batch, which ends at its time.
#[cfg(feature = "push")]
#[test]
fn a_wait_makes_no_look_between_its_beginning_and_the_groups_room() {
    use wz_capi_port::BatchStep;
    /// A few for the room that came, and one in each bound of a read's wait of the time given.
    const MOST_WAITS: usize = 10;
    let open: fn(u64) -> (Sim, EngineHold<MemberEngine>);
    #[cfg(feature = "multicast-send-hold")]
    {
        open = open_holding;
    }
    #[cfg(not(feature = "multicast-send-hold"))]
    {
        open = |seed| open_filling(seed, |_| {});
    }
    each_seed(|seed| {
        for (batched, full_us) in [
            (false, FULL_FOR),
            (false, 2 * FULL_FOR),
            (true, FULL_FOR),
            (true, 2 * FULL_FOR),
        ] {
            let case = format!("seed {seed:#x}, batched {batched}, full for {full_us} us");
            // Without a hold a put its group has no room for is refused, and none is waited for.
            if !batched && cfg!(not(feature = "multicast-send-hold")) {
                continue;
            }
            let (sim, member) = open(seed);
            sim.spend_idle_waits();
            let mut reader = group_reader();
            if batched && member.batch_all(BatchStep::Start) != 1 {
                continue;
            }
            sim.fill_group_for(GROUP_AT, full_us);
            put_with(&sim, &member, CongestionControl::Block);
            assert_eq!(waited(&member, 0), Some(1), "CONTROL {case}: held");
            let _ = sim.take_waits();
            assert_eq!(waited(&member, GIVEN_MS), Some(0), "{case}");
            let asked = sim.take_waits();
            let heard = read_all(&mut reader);
            let puts = heard
                .iter()
                .filter(|datagram| datagram.windows(PAYLOAD.len()).any(|part| part == PAYLOAD));
            assert_eq!(puts.count(), 1, "CONTROL {case}");
            assert!(
                asked.len() <= MOST_WAITS,
                "{case}: waits asked for {asked:?} us"
            );
            SessionDrive::close(&*member);
        }
    });
}

/// Each member of a group is a receiver the session knows, from its JOIN until it leaves. The CONTROL
/// is the member alone in its group, which knows none. Turned red by a count of the links alone.
#[cfg(feature = "push")]
#[test]
fn each_member_of_a_group_is_a_receiver_known() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let sender = filling_member_of(&sim, |_| {}, |_| {});
        assert_eq!(sender.receivers_known(), Some(0), "CONTROL seed {seed:#x}");
        let host = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 3));
        let other = open_member_under(&sim, host, 0xb2, |_| {}, |_| {});
        let _handed = [&sender, &other].map(|member| sim.beside(member));
        sim.turns_with_time(10, "the member to be known", || {
            sender.receivers_known() == Some(1)
        });
        SessionDrive::close(&*other);
        sim.turns_with_time(10, "the member to leave", || {
            sender.receivers_known() == Some(0)
        });
        SessionDrive::close(&*sender);
    });
}
