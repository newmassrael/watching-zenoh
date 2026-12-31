// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Puts of a session in one group that no join of the group carries: made before the first JOIN
//! left, between two joins, or before the JOIN of a join after a loss left. Each is answered as sent
//! where the session states `send-without-link = accept`, so the session's counts are all that tells
//! of it, and each is counted there once. In both forms of the engine's calls, the member stepped by
//! the test's turns.

use std::sync::Arc;

use wz_capi_port::{FanoutError, SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::SendWithoutLink;
use wz_session_core::publish_options::PublishOptions;

use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
use super::rejoined_after;
use super::sim::each_seed;
use crate::EngineHold;

/// The puts made while no join carries one, a turn after each.
const PUTS: u64 = 4;

/// How long after a loss a group is joined again in the tests that wait for it.
const REJOIN_MS: usize = 100;

/// A session in one group, over the stack of `network`.
struct Member {
    turns: Turns,
    network: Arc<Network>,
    session: EngineHold<WorldMember>,
}

impl Member {
    /// One that answers a put its group's link does not carry as `unsent` says and joins a lost group
    /// again `rejoin_ms` later, its stack full from the start where `full`.
    fn open(seed: u64, unsent: SendWithoutLink, rejoin_ms: usize, full: bool) -> Self {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        if full {
            network.full.lock().unwrap().push(1);
        }
        let config = member_config(1, GROUP).under(rejoined_after(rejoin_ms));
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_send_without_link(unsent)
            .expect("the test build's domain holds every value");
        // An open that waits for its group stands until the first JOIN leaves, which the turns make.
        let session = turns
            .open_holding_under(&network, 1, config, policy, crate::OpenKeyIds::none())
            .expect("the member joins");
        Self {
            turns,
            network,
            session,
        }
    }

    /// One whose group is up, its stack taking datagrams.
    fn joined(seed: u64, unsent: SendWithoutLink, rejoin_ms: usize) -> Self {
        let member = Self::open(seed, unsent, rejoin_ms, false);
        member
            .turns
            .until("the group to be up", || member.network.beacons_of(1) > 0);
        member
    }

    fn put(&self) -> Result<(), FanoutError> {
        let options = PublishOptions::put().with_locality(Locality::Remote);
        self.session
            .publish_on_wire_all("demo/group/unjoined", &WireKey::literal(), b"v", &options)
            .map(|_| ())
    }

    /// The messages the session counts lost since it opened.
    fn lost(&self) -> u64 {
        self.session
            .session_counts()
            .expect("the session is open")
            .messages_lost
    }

    fn sent(&self) -> usize {
        self.network.datagrams.lock().unwrap().len()
    }

    /// [`PUTS`] puts, a turn after each, none of which leaves: each is answered `told`, and the count
    /// of the messages lost rises by `counted` with it, whatever the turns between them do.
    fn puts_go_nowhere(&self, told: Result<(), FanoutError>, counted: u64) {
        let (sent, lost) = (self.sent(), self.lost());
        for nth in 1..=PUTS {
            assert_eq!(self.put(), told, "put {nth}");
            assert_eq!(self.lost(), lost + nth * counted, "put {nth}");
            self.turns.turn();
        }
        assert_eq!(self.lost(), lost + PUTS * counted, "after the last turn");
        assert_eq!(self.sent(), sent, "CONTROL: nothing left");
    }

    /// The stack takes datagrams again, the JOIN leaves, and a put behind it is sent and counted lost
    /// nowhere.
    fn sends_once_joined(&self) {
        let beacons = self.network.beacons_of(1);
        self.network.full.lock().unwrap().clear();
        self.network.writable(1);
        self.turns
            .until("the JOIN to leave", || self.network.beacons_of(1) > beacons);
        let (sent, lost) = (self.sent(), self.lost());
        assert_eq!(self.put(), Ok(()));
        assert!(self.sent() > sent, "CONTROL: the group took the put");
        assert_eq!(self.lost(), lost, "CONTROL: a put sent is not lost");
    }

    fn close(self) {
        SessionDrive::close(&*self.session);
    }
}

/// A put before the first JOIN of the session's first join left, which a full stack holds back, is
/// counted lost once under `accept`, and under `refuse` comes back to its caller, as one no link took
/// does, and is counted nowhere. Run under each seed of `SEEDS`.
#[test]
fn a_put_before_the_first_join_left_is_counted_lost() {
    for (unsent, told, counted) in [
        (SendWithoutLink::Accept, Ok(()), 1),
        (SendWithoutLink::Refuse, Err(FanoutError::LinkLost), 0),
    ] {
        each_seed(|seed| {
            let member = Member::open(seed, unsent, REJOIN_MS, true);
            assert_eq!(member.network.joins_of(1), 1, "CONTROL: joined");
            assert_eq!(member.network.beacons_of(1), 0, "CONTROL: no JOIN left");
            member.puts_go_nowhere(told, counted);
            member.sends_once_joined();
            member.close();
        });
    }
}

/// The puts on a group whose link was lost and that is not joined again: each is counted lost once
/// under `accept`, the one that meets the loss among them, before any step has read it, and the
/// count stands once the step that reads the join's end has. Run under each seed of `SEEDS`.
#[test]
fn a_put_between_two_joins_is_counted_lost() {
    each_seed(|seed| {
        let member = Member::joined(seed, SendWithoutLink::Accept, u32::MAX as usize);
        member.network.cut_off(1);
        member.puts_go_nowhere(Ok(()), 1);
        member.close();
    });
}

/// A put on a lost group its session refuses comes back to its caller with the loss, so it is counted
/// nowhere. Run under each seed of `SEEDS`.
#[test]
fn a_put_a_lost_group_refuses_is_not_counted_lost() {
    each_seed(|seed| {
        let member = Member::joined(seed, SendWithoutLink::Refuse, u32::MAX as usize);
        member.network.cut_off(1);
        member.turns.until("a step to let go of the join", || {
            member.put() == Err(FanoutError::LinkLost)
        });
        member.turns.turn();
        member.puts_go_nowhere(Err(FanoutError::LinkLost), 0);
        member.close();
    });
}

/// A put on a group joined again, before that join's first JOIN left, is counted lost once under
/// `accept`. Run under each seed of `SEEDS`.
#[test]
fn a_put_before_the_join_of_a_group_joined_again_left_is_counted_lost() {
    each_seed(|seed| {
        let member = Member::joined(seed, SendWithoutLink::Accept, REJOIN_MS);
        member.network.full.lock().unwrap().push(1);
        member.network.cut(1);
        member.turns.until("the group to be joined again", || {
            member.network.joins_of(1) > 1
        });
        member.puts_go_nowhere(Ok(()), 1);
        assert_eq!(member.network.joins_of(1), 2, "CONTROL: in the one join");
        member.sends_once_joined();
        member.close();
    });
}

/// What was counted lost on a join whose first JOIN never left is counted still once that join is
/// over: its stack says its link closed while the JOIN is held back, and the group is joined again.
/// Run under each seed of `SEEDS`.
#[test]
fn what_a_join_that_never_opened_lost_is_counted_once_it_is_over() {
    each_seed(|seed| {
        let member = Member::joined(seed, SendWithoutLink::Accept, REJOIN_MS);
        let beacons = member.network.beacons_of(1);
        member.network.full.lock().unwrap().push(1);
        for (nth, joins) in (0..).zip(2..=3) {
            member.network.cut(1);
            member.turns.until("the group to be joined again", || {
                member.network.joins_of(1) == joins
            });
            assert_eq!(member.network.beacons_of(1), beacons, "CONTROL: held");
            assert_eq!(member.lost(), nth * PUTS, "kept of the join before");
            member.puts_go_nowhere(Ok(()), 1);
        }
        member.sends_once_joined();
        member.close();
    });
}

/// What was counted lost on a join given up, its first JOIN not left by the time an open is given, is
/// counted still once the group is joined again. Run under each seed of `SEEDS`.
#[cfg(feature = "group-join-retry")]
#[test]
fn what_a_join_given_up_lost_is_counted_still() {
    each_seed(|seed| {
        let member = Member::joined(seed, SendWithoutLink::Accept, REJOIN_MS);
        member.network.full.lock().unwrap().push(1);
        member.network.cut(1);
        member.turns.until("the group to be joined again", || {
            member.network.joins_of(1) == 2
        });
        member.puts_go_nowhere(Ok(()), 1);
        for _ in 0..100 {
            member.turns.for_ms(1_000);
            if member.network.joins_of(1) > 2 {
                break;
            }
        }
        assert!(member.network.joins_of(1) > 2, "CONTROL: given up");
        assert_eq!(member.lost(), PUTS, "kept of the join given up");
        member.close();
    });
}
