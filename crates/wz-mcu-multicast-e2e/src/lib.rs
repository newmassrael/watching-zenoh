// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]
// Whole crate gated on `lwip_real_build` (set by build.rs from the lwip-sys
// `DEP_LWIP_LWIP_REAL_BUILD` metadata). Without it — a cross build with no
// `WZ_LWIP_PORT` — `wz::session_lwip::multicast_drive` is empty, so
// `run_multicast_session` does not exist; the gate collapses the body to
// nothing rather than failing to resolve. Mirrors wz-link-lwip /
// wz-session-lwip / wz-mcu-session-acceptor.
#![cfg(lwip_real_build)]

//! wz-mcu-multicast-e2e — the MCU multicast transport e2e SSOT (R311mi).
//!
//! `run_multicast_e2e` (the heap form, the `heap` feature's; the `fixed-memory`
//! feature has `run_multicast_e2e_fixed` over `MulticastE2eStatics`) exercises the full
//! MCU multicast feature profile end
//! to end over a REAL lwIP loopback, through the Stage 4b
//! [`wz::session_lwip::multicast_drive::run_multicast_session`] sync drive
//! loop. The multicast machinery is the shared [`wz_session_core`] SSOT; this
//! crate is only the e2e TOPOLOGY + verdict, factored into one
//! `ClockSource`-generic function so the host integration test and the
//! `deploy/mcu-multicast-e2e` footprint bin share a single implementation.
//!
//! ## The scenario (the full profile in one round trip)
//!
//! The node shares the loopback with one other member: a socket of its own on
//! a port of its own, since one host holds one socket on a port. The member
//! sends to the node's port and the node's group sends to the member's, so each
//! reads what the other sent; what the node sends that comes back to its own
//! socket is dropped by its link.
//!
//! 1. **transport-multicast** — the member's JOIN (a `zid` distinct from
//!    ours, advertising the same `batch_size` so
//!    [`judge_join`](wz_session_core::multicast_join::judge_join) admits it)
//!    creates the §3.2 peer entry keyed by the member's `(src_addr, src_port)`.
//! 2. **transport-fragmentation (TX)** — an oversize `z_put` queued on the
//!    loop's `next_tx` pull-seam exceeds the (deliberately tiny, 64-byte)
//!    `batch_size`, so the group's transmit state splits it into a
//!    `T_MID_FRAGMENT` chain that is multicast to the group, where the member
//!    reads more than one fragment of it.
//! 3. **reassembly (RX) + codec-push** — the member's own oversize Put, split
//!    by a transmit state of its own at the same budget, mints consecutive SNs from its
//!    JOIN's advertised `next_sn 0` so the per-peer SN gate admits the chain in
//!    order, and the node's R311mf Fragment RX arm reassembles + re-parses it
//!    back into the SAME single `Push` the whole-`T_MID_FRAME` path would fan.
//! 4. **the graceful departure (R2375)** — the node then re-enters the loop
//!    asking to stop, which multicasts the departing Close and takes §3.1
//!    Running -> Stopped with the peer table cleared. The MCU profile could not
//!    reach that transition until R2375: the loop had no stop signal, so an MCU
//!    member left silently and its peers held it until the lease expired. This
//!    is the last §3.1 terminal, and it is proven here ON-TARGET as well as on
//!    the host.
//!
//! ## Runtime proof: the host lane AND the on-target QEMU lane (R311y190)
//!
//! Multicast self-loopback needs `LWIP_LOOPIF_MULTICAST` + `LWIP_TESTMODE` +
//! `ip4_set_default_multicast_netif(netif_get_loopif())`. The HOST lwIP port
//! ships these, so the host integration test (using
//! `wz_link_lwip::lwip_test_link`'s routed link + a frozen clock) is ONE home
//! for this round trip. R311y190 added the SECOND home: the `loopback-multicast`
//! deploy build routes the loop netif via the no_std
//! [`LwipLink::route_multicast_over_loopback`] seam against the testmode
//! `lwip-sys/port/cross-test-mcast` port, so the deploy bin runs the SAME round
//! trip ON-TARGET (Cortex-M3/M4/M7 under QEMU, run-ci Layer Q.6). That is a
//! LOOPBACK transport-plumbing proof on the real CPU — NOT real-network multicast
//! (a production deploy joins on its ethernet netif; QEMU mps2 has no peer NIC,
//! so loopback is the on-target CI ceiling). WITHOUT `loopback-multicast` the
//! deploy bin passes a plain [`LwipLink::init`] link and stays build +
//! footprint-size only (`join_ok=false` on QEMU). The caller supplies the
//! [`LwipLink`] so this one function serves the host lane, the footprint
//! artifact, AND the on-target QEMU proof.

// Fixed-memory step S9c -- the heap form below is the one this crate always had, byte
// for byte (the footprint gate measures its image, and a refactor that shared code with
// the new form moved that image by 468 bytes), and it links `alloc` as before. The
// `fixed-memory` feature adds a form that links no `alloc`: statics, a pump in a cell
// of a table and the step loop in place of `run_multicast_session` (`fixed`). Built
// without `heap` (S9e), no crate of the graph links `alloc` either: the session tier
// frames a Put into one lent buffer and lends each received record where it lies. A
// build has one of the two forms: the heap form draws its socket from the heap
// constructors `static-link-storage` (which `fixed-memory` names) takes away.
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
extern crate alloc;

#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use alloc::vec::Vec;

#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::link_lwip::rx_sockets::{bind_session_multicast_rx, SESSION_MULTICAST_GROUP_DEFAULT};
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::runtime_coop::CoopRuntime;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::session_lwip::multicast_drive::{
    run_multicast_session, run_multicast_session_with_shutdown, LwipMulticastDriver,
};

#[cfg(feature = "fixed-memory")]
mod fixed;
#[cfg(feature = "fixed-memory")]
pub use fixed::run_multicast_e2e_fixed;
#[cfg(feature = "fixed-memory")]
pub use fixed::MulticastE2eStatics;

// Re-export the trait a consumer must impl to supply monotonic time, so the
// host test and the bin depend only on THIS crate (single-dep facade
// boundary) rather than reaching into the wz facade themselves.
pub use wz::runtime_coop::ClockSource;
// Re-export the link handle so the deploy bin constructs the `&LwipLink` this
// function takes (a plain `LwipLink::init()`) without naming the wz facade —
// the same single-dep boundary. (The host test instead builds a routed link
// via the wz-link-lwip test-support `lwip_test_link`.)
pub use wz::link_lwip::LwipLink;
// Re-export the drive outcome so the host test asserts the SPECIFIC terminal
// (`IterationLimit`) without a direct wz-session-core dep (same single-dep
// boundary as the acceptor's ReassemblyDropReason re-export).
pub use wz_session_core::multicast_params::MulticastOutcome;

#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use core::net::SocketAddr;
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz::session_lwip::multicast_drive::{GroupTransmit, GroupTransport};
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::driver_loop::{DriverLoopOutcome, IterationEvent};
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher};
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz_session_core::multicast_join::JOIN_MAX_BYTES;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::multicast_params::MulticastDriveConfig;
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz_session_core::multicast_params::MulticastParams;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::multicast_tx::multicast_put_literal;
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz_session_core::multicast_tx::multicast_tx_offer_put_literal;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::network_message::NetworkMessage;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::owned_send::OwnedSend;
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz_session_core::policy::SessionPolicy;
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz_session_core::session_zid::SessionZid;
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz_session_core::wire_const::T_MID_FRAGMENT;
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
use wz_session_core::WhatAmI;

/// The multicast transport group + port the e2e binds + multicasts to:
/// `224.0.0.224:7446` (zenoh's `Z_CONFIG_MULTICAST_LOCATOR_DEFAULT`).
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const PORT: u16 = 7446;
/// The bounded peer-table capacity for the dispatcher. One peer (ours, at the
/// loopback source) is admitted; 4 is ample headroom.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const MAX_PEERS: usize = 4;
/// Iteration cap on the drive loop. The fragment chain completes within the
/// first few iterations (one fragment delivered per loopback poll); the
/// remainder spin the (frozen-clock no-op) JOIN/sweep branches. Bounds a
/// regression so a stuck loop fails fast instead of hanging.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const MAX_ITERS: usize = 32;
/// The tiny group-wide frame budget that forces the oversize Put to fragment.
/// `judge_join` admits a peer JOIN only when its advertised `batch_size`
/// matches the receiver's, so BOTH the self params and the member's JOIN
/// carry this value (a mismatch would silently reject the JOIN and the
/// member's fragments would hit an `UnknownPeer` drop).
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const BATCH_SIZE: u16 = 64;
/// The oversize payload length. 200 bytes exceeds the 64-byte batch budget
/// (so the frame fragments) while staying under the owned-push codec's
/// payload cap — the same sizing the AP + C1m fragmentation tests use.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const PAYLOAD_LEN: usize = 200;
/// The literal keyexpr the Put publishes on.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const KEYEXPR: &str = "demo/mc";
/// Our own zenoh id (the §3.2 self key).
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const SELF_ZID: SessionZid = SessionZid::from_array([0xAA, 0xBB, 0xCC, 0xDD]);
/// The member's zenoh id — distinct from ours so its JOIN is admitted,
/// creating the peer entry its fragments match.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const PEER_ZID: SessionZid = SessionZid::from_array([0x01, 0x02, 0x03, 0x04]);

/// The full e2e result: the multicast drive [`MulticastOutcome`] plus the
/// per-stage signals. The host test asserts the strong combination
/// (`peer_admitted` + `tx_fragmented` + `saw_push` + `!saw_drop`); the deploy
/// bin maps it to a semihost exit code (and prints the fields so a degraded
/// run is locatable on target).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MulticastE2eReport {
    /// The drive loop's terminal outcome. `None` when the multicast socket
    /// bind/join failed (no IGMP netif — the deploy bin booted on an
    /// environment without multicast, e.g. QEMU loopback; the loop never
    /// ran). `Some(IterationLimit)` on a clean bounded run.
    pub outcome: Option<MulticastOutcome>,
    /// `bind_session_multicast_rx` succeeded — the socket bound AND the IGMP
    /// group join succeeded. False on an environment with no IGMP-capable
    /// netif up (the loop is not driven; the rest of the report is inert).
    pub join_ok: bool,
    /// The node's oversize Put left it as more than one `T_MID_FRAGMENT`
    /// datagram at the 64-byte budget, as the member read them; the member's
    /// chain is split at the same budget, so a passing `saw_push` exercised
    /// the Fragment RX arm, not the whole-Frame arm.
    pub tx_fragmented: bool,
    /// Exactly one peer (the member, by its JOIN) is in the §3.2 table after
    /// the run — our own beacon never reaches it.
    pub peer_admitted: bool,
    /// The §3.2 peer-table population after the run (1 on success).
    pub active_peers: usize,
    /// The member's fragment chain, reassembled by the node, surfaced as a
    /// `Push` `FramePayload` — the codec-push + reassembly RX data-plane proof.
    pub saw_push: bool,
    /// A reassembly chain was dropped at ingest (out-of-order / capacity /
    /// `UnknownPeer`). Must be false: the in-order chain reassembles cleanly.
    pub saw_drop: bool,
    /// R2375 — the §3.1 Running -> Stopped terminal: after the bounded round
    /// trip the node RE-ENTERS the loop asking to leave, and the departure
    /// drive came back [`MulticastOutcome::Stopped`] with the peer table
    /// cleared. `false` on a node that never got that far (no join).
    ///
    /// The MCU profile could not take this transition until R2375 — the loop
    /// had no stop signal, so an MCU member left the group silently and every
    /// peer held its entry until the lease expired. Reported separately from
    /// `outcome` on purpose: `outcome` stays the BOUNDED phase's terminal, so
    /// the round-trip signals above keep meaning exactly what they meant.
    pub departed: bool,
}

/// Drive the MCU multicast transport e2e to a verdict over the supplied
/// [`LwipLink`].
///
/// `link` is the lwIP link the loop pumps. The host test passes a
/// `wz_link_lwip::lwip_test_link` link (multicast TX routed over the
/// IGMP-capable loop netif, so the self-loopback round trip is observable);
/// the deploy bin's `loopback-multicast` build routes multicast over the loop
/// netif too (via [`LwipLink::route_multicast_over_loopback`] on the testmode
/// `cross-test-mcast` port), so `join_ok` + the round trip succeed ON-TARGET
/// under QEMU (Layer Q.6); its plain [`LwipLink::init`] default build routes
/// nothing, so `join_ok` comes back false on QEMU (footprint artifact) and true
/// only on real hardware with an IGMP netif.
///
/// `clock_source` is the monotonic time the [`CoopRuntime`] reads. The host
/// test passes a frozen clock (no JOIN-interval / lease deadline ever
/// elapses, so the run is fully deterministic — the fragment chain is
/// delivered FIFO over loopback and reassembles in order); the deploy bin
/// passes its SysTick clock.
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
pub fn run_multicast_e2e<C: ClockSource>(link: &LwipLink, clock_source: C) -> MulticastE2eReport {
    run_multicast_e2e_with_progress(link, clock_source, |_stage| {})
}

/// The stage a running multicast e2e is IN, announced once on entering it
/// through `run_multicast_e2e_with_progress`.
///
/// R3189 (open-debt item 815). The e2e is one call to a bare-metal image, and a
/// guest that stops making progress inside it used to leave the harness one
/// line, `... e2e starting`, and a 30 s timeout. The image prints
/// [`MulticastStage::name`] on each entry, so the LAST such line a hung boot
/// printed is the stage it is stalled in. A stage never entered (the run ended
/// earlier, e.g. a join that failed) is never announced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MulticastStage {
    /// Binding the multicast RX socket and joining the group.
    JoinGroup,
    /// The bounded drive: the peer JOIN, the oversize Put's fragments and
    /// their reassembly into one `Push`.
    RoundTrip,
    /// The second drive asking the node to leave: the departing Close and the
    /// Running -> Stopped transition.
    Departure,
}

impl MulticastStage {
    /// A short stable token for the stage, for a console line.
    pub const fn name(self) -> &'static str {
        match self {
            MulticastStage::JoinGroup => "join-group",
            MulticastStage::RoundTrip => "round-trip",
            MulticastStage::Departure => "departure",
        }
    }
}

/// [`run_multicast_e2e`] that also announces each [`MulticastStage`] through
/// `on_stage` as the e2e ENTERS it (R3189, open-debt item 815).
///
/// `on_stage` runs between the e2e's phases, so a bare-metal image prints one
/// console line and a host test pushes into a vector. A caller that wants no
/// announcements uses [`run_multicast_e2e`], whose no-op compiles away.
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
pub fn run_multicast_e2e_with_progress<C: ClockSource, S: FnMut(MulticastStage)>(
    link: &LwipLink,
    clock_source: C,
    mut on_stage: S,
) -> MulticastE2eReport {
    let group = SESSION_MULTICAST_GROUP_DEFAULT;
    on_stage(MulticastStage::JoinGroup);

    // ── Bind the multicast RX socket + join the group. On an environment
    //    without an IGMP-capable netif (the deploy bin on QEMU loopback) this
    //    fails; report join_ok=false and return — the loop has nothing to
    //    drive. On the host (routed loop netif) and on real IGMP hardware it
    //    succeeds.
    let Ok(socket) = bind_session_multicast_rx(link, group, PORT) else {
        return MulticastE2eReport::no_join();
    };

    // ── The other member: a socket of its own on MEMBER_PORT, beside the node's,
    //    since one host holds one socket on a port. The node's group sends there,
    //    so the member reads what the node sent, and the member sends to the
    //    node's port, where the node reads it. What the node sends that comes
    //    back to its own socket is dropped by its link.
    let Ok(mut member) = MemberSocket::bind(link, MEMBER_PORT) else {
        let _ = link.leave_multicast_group(group);
        return MulticastE2eReport::no_join();
    };
    let policy = resolve_policy();

    // The oversize payload: deterministic bytes, length 200 > batch_size 64.
    let payload: Vec<u8> = (0..PAYLOAD_LEN as u32)
        .map(|i| (i.wrapping_mul(13)) as u8)
        .collect();
    let peer = member_params(&policy);
    let Some(member_tx) = GroupTransmit::<C>::new(&peer, None, &peer.limits) else {
        let _ = link.leave_multicast_group(group);
        return MulticastE2eReport::no_join();
    };
    member_sends(&member, &member_tx, group, &payload);

    let mut driver = LwipMulticastDriver::new(socket, group, MEMBER_PORT);
    let mut dispatcher = MulticastDispatcher::<MAX_PEERS>::new(MulticastConfig::new(5_000));
    // A runtime the heap has no room for runs no loop, as a group the node could not join.
    let Some(runtime) = CoopRuntime::try_new(clock_source) else {
        let _ = link.leave_multicast_group(group);
        return MulticastE2eReport::no_join();
    };
    let mut self_params = params(SELF_ZID, &policy);
    self_params.batch_size = BATCH_SIZE;

    // One queued Put on the reliable channel; the pull-seam yields it once,
    // then None (the loop keeps serving RX + the JOIN beacon).
    let mut pending: Option<OwnedSend> = multicast_put_literal(KEYEXPR, &payload).ok();

    let mut saw_push = false;
    let mut saw_drop = false;
    on_stage(MulticastStage::RoundTrip);
    let outcome = run_multicast_session(
        &mut dispatcher,
        MulticastDriveConfig {
            params: &self_params,
            tick_ms: 5,
            max_iters: Some(MAX_ITERS),
        },
        &policy,
        &runtime,
        link,
        &mut driver,
        |event| match event {
            IterationEvent::Poll(DriverLoopOutcome::FramePayload { messages, .. }) => {
                if messages
                    .iter()
                    .any(|m| matches!(m, NetworkMessage::Push(_)))
                {
                    saw_push = true;
                }
            }
            IterationEvent::ReassemblyDropped(_) => saw_drop = true,
            _ => {}
        },
        || pending.take(),
    );

    let active_peers = dispatcher.active_peers();
    // What the node's last step sent reaches the member's socket with the next
    // pump of the loop netif.
    link.poll_loopback();
    let tx_fragmented = fragments_read(&mut member) > 1;

    // ── R2375 — LEAVE THE GROUP ANNOUNCED. Re-enter the SAME dispatcher asking
    //    to stop: the loop multicasts the departing Close, drives §3.1 Running
    //    -> Stopped and clears the peer table. Until this round the MCU profile
    //    could not do this — the loop had no stop signal — so an MCU member
    //    went quiet and every group peer held its entry until the lease
    //    expired. The AP router hat has driven the same transition since R2333;
    //    this is the MCU host that was missing.
    //
    //    A SECOND drive rather than arming the predicate on the first: the
    //    round-trip signals above are read off the dispatcher AFTER the loop,
    //    and a stop folded into that drive would clear the peer table before
    //    `active_peers` could witness it. Two phases keep each terminal
    //    measuring one thing — the same reason the unit twin is two-phase.
    on_stage(MulticastStage::Departure);
    let departure = run_multicast_session_with_shutdown(
        &mut dispatcher,
        MulticastDriveConfig {
            params: &self_params,
            tick_ms: 5,
            max_iters: Some(MAX_ITERS),
        },
        &policy,
        &runtime,
        link,
        &mut driver,
        |_event| {},
        || None,
        || true,
    );
    let departed = departure == MulticastOutcome::Stopped && dispatcher.active_peers() == 0;

    // Symmetric leave (best-effort; the bin exits the process anyway, the host
    // test runs in its own process — kept for cleanliness / parity with C1m).
    // The IGMP leave AFTER the zenoh-level departure above: the Close has to
    // ride the membership it is announcing on.
    let _ = link.leave_multicast_group(group);

    MulticastE2eReport {
        outcome: Some(outcome),
        join_ok: true,
        tx_fragmented,
        peer_admitted: active_peers == 1,
        active_peers,
        saw_push,
        saw_drop,
        departed,
    }
}

/// The port of the e2e's other member: a socket of its own beside the node's, since one
/// host holds one socket on a port. The node's group sends to it, so the member reads what
/// the node sent; the member sends to `PORT`, where the node reads it.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const MEMBER_PORT: u16 = 7448;
/// The longest datagram the member sends or reads: a JOIN, or one of the group's batch.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const MEMBER_DATAGRAM: usize = if JOIN_MAX_BYTES > BATCH_SIZE as usize {
    JOIN_MAX_BYTES
} else {
    BATCH_SIZE as usize
};
/// The datagrams the member's socket queues: the node's beacons and its Put's fragments
/// of the bounded drive, the fragments among the first.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
const MEMBER_QUEUE: usize = 16;
/// The member's socket.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
type MemberSocket = wz::link_lwip::LwipUdpSocket<MEMBER_DATAGRAM, MEMBER_QUEUE>;

impl MulticastE2eReport {
    /// The report of a run whose sockets could not be bound or whose join failed: the loop
    /// never ran and the rest of the report is inert.
    #[cfg(any(feature = "heap", feature = "fixed-memory"))]
    fn no_join() -> Self {
        Self {
            outcome: None,
            join_ok: false,
            tx_fragmented: false,
            peer_admitted: false,
            active_peers: 0,
            saw_push: false,
            saw_drop: false,
            departed: false,
        }
    }
}

/// The member's socket as the group transport its transmit state sends on: what it sends goes to
/// the node's port, and it reads nothing.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
struct MemberGroup<'s> {
    socket: &'s MemberSocket,
    group: u32,
}

#[cfg(any(feature = "heap", feature = "fixed-memory"))]
impl GroupTransport for MemberGroup<'_> {
    fn open(&mut self) -> bool {
        true
    }

    fn close(&mut self) {}

    fn service(&self) {}

    fn carrier_up(&self) -> bool {
        true
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        let _ = self.socket.send_to(self.group, PORT, datagram);
    }

    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        false
    }
}

/// The member's parameters: a zid distinct from the node's, at the node's `batch_size`
/// (`judge_join` admits only a match).
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
fn member_params(policy: &SessionPolicy) -> MulticastParams {
    let mut peer = params(PEER_ZID, policy);
    peer.batch_size = BATCH_SIZE;
    peer
}

/// The member's half of the round trip, sent to the node's port before the node's drive
/// through `transmit`, the member's own transmit state made over [`member_params`]: its JOIN,
/// advertising `next_sn 0` on a fresh ring, then the oversize Put, which the transmit state's
/// walk cuts into a fragment chain at that batch on the number the JOIN advertised, and which the
/// node reassembles. The transmit state frames into the slots of its driver, so the member asks
/// the heap for nothing on a build without one.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
fn member_sends<C: ClockSource>(
    member: &MemberSocket,
    transmit: &GroupTransmit<C>,
    group: u32,
    payload: &[u8],
) {
    let mut socket = MemberGroup {
        socket: member,
        group,
    };
    let _ = transmit.beacon(&mut socket);
    if let Some(offer) = multicast_tx_offer_put_literal(KEYEXPR, payload) {
        transmit.send(&mut socket, &offer);
    }
}

/// How many of the datagrams the member read from the node are fragments: the node's Put
/// split at the group's batch, as it left the node.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
fn fragments_read(member: &mut MemberSocket) -> usize {
    let mut fragments = 0;
    while let Some(datagram) = member.try_recv() {
        if datagram
            .data
            .first()
            .is_some_and(|header| header & 0x1f == T_MID_FRAGMENT)
        {
            fragments += 1;
        }
    }
    fragments
}

/// A multicast params fixture (the C1m `run_multicast_session` test shape): a
/// peer JOIN built with one `zid` is admitted by a loop running another. The
/// caller overrides `batch_size` to the tiny value that forces fragmentation
/// (and matches it on both sides so `validate_join` admits the peer).
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
fn params(zid: SessionZid, policy: &SessionPolicy) -> MulticastParams {
    // The e2e reads no run-time document, so it resolves no limits: the build's are its group's.
    let limits = wz_session_core::limits::SessionLimits::BUILD;
    MulticastParams {
        whatami: WhatAmI::Peer,
        zid,
        lease_ms: 5_000,
        join_interval_ms: 1,
        seq_num_res: 0x02,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: false,
        compression: false,
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(policy, &limits),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        join_rule: wz_session_core::multicast_params::GroupJoinRule::Pico,
        max_sessions: None,
        policy: *policy,
        limits,
    }
}

/// The snapshot of the e2e's group session. The e2e opens that session from a configuration
/// of its own, so it is the session's creator, and this is where it resolves the snapshot: the
/// build defaults until it reads a run-time document.
#[cfg(any(feature = "heap", feature = "fixed-memory"))]
fn resolve_policy() -> SessionPolicy {
    SessionPolicy::defaults()
}
