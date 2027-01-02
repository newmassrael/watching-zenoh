// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose `datagram-fragment-pacing` policy is on, over the engine's own IP links on the
//! simulated network (`tests::sim`): the fragments of a put too long for one datagram leave its
//! UDP link `DATAGRAM_FRAGMENT_BURST` at a time, each burst after the first
//! `DATAGRAM_FRAGMENT_GAP_US` past the last write of the one before, as the tokio engine paces
//! them; with the policy off, upstream's behaviour, they leave back to back. The world's clock is
//! the session's, and a hold the link asks of its socket spends it (`SimUdpSocket::hold_for`), so
//! a gap is read off the times the network saw each datagram.

#[cfg(not(feature = "tx-lend-only"))]
use wz_session_core::fragment_pacing::PacingUnstated;
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::{DatagramFragmentPacing, SessionPolicy};

use super::sim::SimIpLinks;
use crate::engine::{admit_fragment_pacing, stack_holds};
use crate::{OpenError, PacingRefused};

/// The policies of the build's defaults with `datagram-fragment-pacing` at `pacing`.
fn under(pacing: DatagramFragmentPacing) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_datagram_fragment_pacing(pacing)
        .expect("the test build keeps both values of datagram-fragment-pacing in its domain");
    policy
}

/// The limits of the build's defaults stating `burst` and `gap_us`, the two numbers the
/// policy paces by, which wz does not state for a session.
fn stating(burst: usize, gap_us: usize) -> SessionLimits {
    let mut limits = SessionLimits::defaults();
    limits
        .select_datagram_fragment_burst(burst)
        .expect("a burst in the domain");
    limits
        .select_datagram_fragment_gap_us(gap_us)
        .expect("a gap in the domain");
    limits
}

/// The open admits the policy on where the build sends from bytes and the stack's datagram
/// sockets hold a sender that waits in place, and refuses it by name where they do not: a build
/// that sends only from lent slots (`PacingRefused::LendOnly`), and one whose senders wait in place
/// over a socket that cannot hold them, or whose stack joins groups that cannot hold a sender
/// (`PacingRefused::NoHold`), such as the program's own. The
/// policy off, upstream's behaviour, is admitted on every stack. Turned red by an open that admits
/// a session it cannot pace, or refuses one it can (`engine::admit_fragment_pacing`).
#[test]
fn the_open_admits_pacing_only_where_the_build_and_the_stack_can_pace() {
    let off = under(DatagramFragmentPacing::Off);
    let on = under(DatagramFragmentPacing::On);
    let stated = stating(4, 1_000);
    assert_eq!(
        admit_fragment_pacing(stack_holds::<SimIpLinks>(), &off, &stated),
        Ok(())
    );
    let lend_only = Err(OpenError::FragmentPacing(PacingRefused::LendOnly));
    let holding = if wz_session_core::tx_buf::TX_LEND_ONLY {
        lend_only.clone()
    } else {
        Ok(())
    };
    assert_eq!(
        admit_fragment_pacing(stack_holds::<SimIpLinks>(), &on, &stated),
        holding,
        "the world's sockets hold"
    );
    #[cfg(all(feature = "app-transport", any(feature = "group", feature = "listen")))]
    {
        // Its groups cannot hold a sender, whatever the build's sends wait in.
        let not_holding = if wz_session_core::tx_buf::TX_LEND_ONLY {
            lend_only
        } else {
            Err(OpenError::FragmentPacing(PacingRefused::NoHold))
        };
        assert_eq!(
            admit_fragment_pacing(stack_holds::<super::AppLinks>(), &off, &stated),
            Ok(())
        );
        assert_eq!(
            admit_fragment_pacing(stack_holds::<super::AppLinks>(), &on, &stated),
            not_holding,
            "the program's socket holds no sender"
        );
    }
}

/// wz states no burst and no gap: an open whose policy is on over a stack that can pace, and
/// whose limits leave either number at 0, is refused by that limit's name, before anything is
/// taken. The policy off reads neither. Turned red by an admission that paces on a number nobody
/// stated (`engine::admit_fragment_pacing`'s ask of `fragment_pacing::admit`).
#[cfg(not(feature = "tx-lend-only"))]
#[test]
fn an_open_under_pacing_that_states_no_burst_or_gap_is_refused_by_its_name() {
    let on = under(DatagramFragmentPacing::On);
    let off = under(DatagramFragmentPacing::Off);
    let unstated = |which: PacingUnstated| -> Result<(), OpenError> {
        Err(OpenError::FragmentPacing(PacingRefused::Unstated(which)))
    };
    assert_eq!(
        admit_fragment_pacing(stack_holds::<SimIpLinks>(), &on, &stating(4, 1_000)),
        Ok(()),
        "CONTROL: both stated"
    );
    assert_eq!(
        admit_fragment_pacing(stack_holds::<SimIpLinks>(), &on, &stating(0, 1_000)),
        unstated(PacingUnstated::Burst)
    );
    assert_eq!(
        admit_fragment_pacing(stack_holds::<SimIpLinks>(), &on, &stating(4, 0)),
        unstated(PacingUnstated::Gap)
    );
    if option_env!("WZ_LIMIT_DATAGRAM_FRAGMENT_BURST").is_none() {
        assert_eq!(
            admit_fragment_pacing(stack_holds::<SimIpLinks>(), &on, &SessionLimits::defaults()),
            unstated(PacingUnstated::Burst),
            "the build's defaults state no burst"
        );
    }
    assert_eq!(
        admit_fragment_pacing(
            stack_holds::<SimIpLinks>(),
            &off,
            &SessionLimits::defaults()
        ),
        Ok(())
    );
}

/// The fragments of a session's put on the world's network, in a build that sends from bytes.
#[cfg(not(feature = "tx-lend-only"))]
mod on_the_wire {
    use wz_capi_port::WireKey;
    use wz_session_core::fragment_pacing::is_fragment;
    use wz_session_core::policy::DatagramFragmentPacing;
    use wz_session_core::publish_options::PublishOptions;

    use super::super::sim::{Sim, STAND_IN_AT};
    use super::super::CatchAll;
    use super::under;

    /// The seed the tests here run on.
    const SEED: u64 = 0x9ace_d0e5;

    /// The fragments a burst holds, and the gap after one, in microseconds.
    const BURST: usize = 2;
    const GAP_US: u64 = 5_000;

    /// A payload of some batches, which leaves as a chain of more fragments than a burst, short
    /// enough for the stand-in to rejoin (its chains are held to zenoh-pico's bound).
    static CHAIN: [u8; 3_500] = [b'f'; 3_500];

    /// State [`BURST`] and [`GAP_US`] in the limits of `config`.
    fn pace(config: &mut crate::tests::Stated) {
        config
            .limits
            .select_datagram_fragment_burst(BURST)
            .expect("a burst in the domain");
        config
            .limits
            .select_datagram_fragment_gap_us(usize::try_from(GAP_US).expect("a small gap"))
            .expect("a gap in the domain");
    }

    /// The sending times of the fragments among `timed`, each a time and a first byte.
    fn fragments_of(timed: Vec<(u64, u8)>) -> Vec<u64> {
        timed
            .into_iter()
            .filter(|&(_, header)| is_fragment(&[header]))
            .map(|(sent_us, _)| sent_us)
            .collect()
    }

    /// The sending times of the fragments a session under `pacing` sent the stand-in for one put of
    /// [`CHAIN`], once the stand-in rejoined it.
    fn fragment_times(pacing: DatagramFragmentPacing) -> Vec<u64> {
        let sim = Sim::new(SEED);
        let router = sim.stand_in(CatchAll::Held);
        let policy = under(pacing);
        let mut config = sim.config();
        pace(&mut config);
        let engine = sim.open_ip_under(config, policy);
        sim.steps_until(&engine, 10, "the link to come up", || {
            engine.faces_up() == 1
        });
        // A send that finds the paced ring full waits for its due on the world's clock.
        sim.spend_idle_waits();
        sim.time_datagrams();
        engine
            .publish_on_wire_all(
                "demo/chain",
                &WireKey::literal(),
                &CHAIN,
                &PublishOptions::put(),
            )
            .expect("a put the link carries");
        sim.steps_with_time(&engine, 1, "the stand-in to rejoin the chain", || {
            router.seen(|seen| {
                seen.samples
                    .iter()
                    .any(|(_, payload)| payload.as_slice() == CHAIN.as_slice())
            })
        });
        let times = fragments_of(sim.timed_to(STAND_IN_AT));
        assert!(
            times.len() > BURST,
            "CONTROL: the put left as more fragments than a burst: {times:?}"
        );
        times
    }

    /// The sending times of the fragments a member of a group under `pacing` sent the group for one
    /// put of [`CHAIN`], read as another member's host receives them.
    #[cfg(feature = "group")]
    fn group_fragment_times(pacing: DatagramFragmentPacing) -> Vec<u64> {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};

        use wz_session_core::locality::Locality;
        use wz_session_core::wire_const::FLAG_T_FRAGMENT_M;

        use super::super::sim::SESSION_HOST;
        use super::super::world_group::{open_member_under, GROUP_AT};

        /// The group's batch: a fourth of [`CHAIN`] at the most.
        const BATCH: u16 = 1_024;
        const OTHER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));

        let sim = Sim::new(SEED);
        let member = |host, id| {
            open_member_under(
                &sim,
                host,
                id,
                |config| {
                    pace(config);
                    config.batch_size = BATCH;
                    let profile = &mut config.groups[0].profile;
                    profile.batch_size = BATCH;
                    // No beacon but the open's leaves in the test.
                    profile.lease_ms = 180_000;
                    profile.join_interval_ms = 60_000;
                },
                |policy| {
                    policy
                        .select_datagram_fragment_pacing(pacing)
                        .expect("a build of the feature keeps both values in its domain");
                },
            )
        };
        let sender = member(SESSION_HOST, 1);
        let _receiver = member(OTHER_HOST, 2);
        sim.spend_idle_waits();
        sim.time_datagrams();
        sender
            .publish_on_wire_all(
                "demo/chain",
                &WireKey::literal(),
                &CHAIN,
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the group carries");
        let sent = || sim.timed_to(SocketAddr::new(OTHER_HOST, GROUP_AT.port()));
        sim.steps_with_time(&sender, 1, "the last fragment to leave", || {
            sent()
                .iter()
                .any(|&(_, header)| is_fragment(&[header]) && header & FLAG_T_FRAGMENT_M == 0)
        });
        let times = fragments_of(sent());
        assert!(
            times.len() > BURST,
            "CONTROL: the put left as more fragments than a burst: {times:?}"
        );
        times
    }

    /// The bursts of `times` lie [`GAP_US`] apart at the least, and the fragments of one closer.
    fn lies_in_bursts(times: &[u64]) {
        for (at, pair) in times.windows(2).enumerate() {
            let next = at + 1;
            let apart = pair[1] - pair[0];
            if next % BURST == 0 {
                assert!(
                    apart >= GAP_US,
                    "fragment {next} opens a burst, {apart} us after the last: {times:?}"
                );
            } else {
                assert!(
                    apart < GAP_US,
                    "fragment {next} is within its burst, {apart} us after the last: {times:?}"
                );
            }
        }
    }

    /// The fragments of `times` left with no gap between them.
    fn lies_back_to_back(times: &[u64]) {
        assert!(
            times.windows(2).all(|pair| pair[1] - pair[0] < GAP_US),
            "no gap between fragments with the policy off: {times:?}"
        );
    }

    /// With the policy on, the fragments of a burst leave back to back and the first of the next
    /// burst no sooner than the gap after the last write: no fragment is on the wire after a burst
    /// before the gap. Turned red by a session that never hands its link the pacer
    /// (`SessionLinkActions::enter_established`'s `pace_fragments`), or a link that writes a fragment
    /// whose wait is not spent (`StreamFlow::keep_paced`).
    #[test]
    fn a_paced_session_leaves_the_gap_after_each_burst_of_fragments() {
        lies_in_bursts(&fragment_times(DatagramFragmentPacing::On));
    }

    /// A group's fragments are paced as a link's are, by the policy and the limits of the session
    /// that joined it. The CONTROL is the same put with the policy off, whose fragments leave back
    /// to back. Turned red by a group's link never handed the pacer, or handed another burst or gap
    /// than the session's limits state (`SessionLinkActions::enter_established`).
    #[cfg(feature = "group")]
    #[test]
    fn a_paced_group_leaves_the_gap_after_each_burst_of_fragments() {
        lies_in_bursts(&group_fragment_times(DatagramFragmentPacing::On));
        lies_back_to_back(&group_fragment_times(DatagramFragmentPacing::Off));
    }

    /// A paced fragment the host's socket has no room for at its due leaves as the socket has some: the
    /// session's reads ask for no more waits however long it is full. The CONTROL is the put, a fragment
    /// of it kept as the socket fills. Turned red by a kept fragment the link offers again each
    /// millisecond (`StreamFlow::paced_due_us`).
    #[cfg(all(feature = "push", wz_runtime_link_owes))]
    #[test]
    fn a_paced_fragment_waits_for_the_sockets_room_and_not_for_the_clock() {
        use wz_capi_port::SessionDrive;
        use wz_runtime_coop::ClockSource;

        use super::super::sim::SESSION_HOST;

        /// [`CHAIN`] and some more, so a fragment past a burst is kept as the put returns.
        static LONGER: [u8; 4_500] = [b'f'; 4_500];
        /// One in each bound of a read's wait, and a few for the fragments that leave by their dues.
        const MOST_WAITS: usize = 20;
        for full_us in [20 * GAP_US, 40 * GAP_US] {
            let sim = Sim::new(SEED);
            let _router = sim.stand_in(CatchAll::Held);
            let mut config = sim.config();
            pace(&mut config);
            let engine = sim.open_ip_under(config, under(DatagramFragmentPacing::On));
            sim.steps_until(&engine, 10, "the link to come up", || {
                engine.faces_up() == 1
            });
            sim.spend_idle_waits();
            sim.time_datagrams();
            engine
                .publish_on_wire_all(
                    "demo/chain",
                    &WireKey::literal(),
                    &LONGER,
                    &PublishOptions::put(),
                )
                .expect("a put the link carries");
            let from_us = sim.clock().now_us();
            sim.fill_datagrams_for(SESSION_HOST, full_us);
            let left = fragments_of(sim.timed_to(STAND_IN_AT)).len();
            let _ = sim.take_waits();
            while sim.clock().now_us() < from_us + 2 * full_us {
                SessionDrive::read(&*engine, false).expect("the session reads");
            }
            let asked = sim.take_waits();
            let times = fragments_of(sim.timed_to(STAND_IN_AT));
            let behind = &times[left..];
            assert!(!behind.is_empty(), "CONTROL: none kept of {times:?}");
            assert!(
                behind.iter().all(|&at_us| at_us >= from_us + full_us),
                "CONTROL: sent while full: {times:?}"
            );
            assert!(
                behind[0] < from_us + full_us + GAP_US,
                "full until {} us, sent at {times:?}, waits asked for {asked:?} us",
                from_us + full_us
            );
            assert!(
                asked.len() <= MOST_WAITS,
                "full for {full_us} us: waits asked for {asked:?} us"
            );
            SessionDrive::close(&*engine);
        }
    }

    /// With the policy off, as upstream's, the fragments leave back to back: no gap is left. The
    /// CONTROL of the test above. Turned red by a session that paces its link with the policy off
    /// (`SessionLinkActions::enter_established` reading the policy).
    #[test]
    fn an_unpaced_session_leaves_its_fragments_back_to_back() {
        lies_back_to_back(&fragment_times(DatagramFragmentPacing::Off));
    }
}
