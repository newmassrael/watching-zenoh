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
use crate::engine::admit_fragment_pacing;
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
    assert_eq!(admit_fragment_pacing::<SimIpLinks>(&off, &stated), Ok(()));
    let lend_only = Err(OpenError::FragmentPacing(PacingRefused::LendOnly));
    let holding = if wz_session_core::tx_buf::TX_LEND_ONLY {
        lend_only.clone()
    } else {
        Ok(())
    };
    assert_eq!(
        admit_fragment_pacing::<SimIpLinks>(&on, &stated),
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
            admit_fragment_pacing::<super::AppLinks>(&off, &stated),
            Ok(())
        );
        assert_eq!(
            admit_fragment_pacing::<super::AppLinks>(&on, &stated),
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
        admit_fragment_pacing::<SimIpLinks>(&on, &stating(4, 1_000)),
        Ok(()),
        "CONTROL: both stated"
    );
    assert_eq!(
        admit_fragment_pacing::<SimIpLinks>(&on, &stating(0, 1_000)),
        unstated(PacingUnstated::Burst)
    );
    assert_eq!(
        admit_fragment_pacing::<SimIpLinks>(&on, &stating(4, 0)),
        unstated(PacingUnstated::Gap)
    );
    if option_env!("WZ_LIMIT_DATAGRAM_FRAGMENT_BURST").is_none() {
        assert_eq!(
            admit_fragment_pacing::<SimIpLinks>(&on, &SessionLimits::defaults()),
            unstated(PacingUnstated::Burst),
            "the build's defaults state no burst"
        );
    }
    assert_eq!(
        admit_fragment_pacing::<SimIpLinks>(&off, &SessionLimits::defaults()),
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

    /// The sending times of the fragments a session under `pacing` sent the stand-in for one put of
    /// [`CHAIN`], once the stand-in rejoined it.
    fn fragment_times(pacing: DatagramFragmentPacing) -> Vec<u64> {
        let sim = Sim::new(SEED);
        let router = sim.stand_in(CatchAll::Held);
        let policy = under(pacing);
        let mut config = sim.config();
        config
            .limits
            .select_datagram_fragment_burst(BURST)
            .expect("a burst in the domain");
        config
            .limits
            .select_datagram_fragment_gap_us(usize::try_from(GAP_US).expect("a small gap"))
            .expect("a gap in the domain");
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
        let times: Vec<u64> = sim
            .timed_to(STAND_IN_AT)
            .into_iter()
            .filter(|&(_, header)| is_fragment(&[header]))
            .map(|(sent_us, _)| sent_us)
            .collect();
        assert!(
            times.len() > BURST,
            "CONTROL: the put left as more fragments than a burst: {times:?}"
        );
        times
    }

    /// With the policy on, the fragments of a burst leave back to back and the first of the next
    /// burst no sooner than the gap after the last write: no fragment is on the wire after a burst
    /// before the gap. Turned red by a session that never hands its link the pacer
    /// (`SessionLinkActions::enter_established`'s `pace_fragments`), or a link that writes a fragment
    /// whose wait is not spent (`StreamFlow::keep_paced`).
    #[test]
    fn a_paced_session_leaves_the_gap_after_each_burst_of_fragments() {
        let times = fragment_times(DatagramFragmentPacing::On);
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

    /// With the policy off, as upstream's, the fragments leave back to back: no gap is left. The
    /// CONTROL of the test above. Turned red by a session that paces its link with the policy off
    /// (`SessionLinkActions::enter_established` reading the policy).
    #[test]
    fn an_unpaced_session_leaves_its_fragments_back_to_back() {
        let times = fragment_times(DatagramFragmentPacing::Off);
        assert!(
            times.windows(2).all(|pair| pair[1] - pair[0] < GAP_US),
            "no gap between fragments with the policy off: {times:?}"
        );
    }
}
