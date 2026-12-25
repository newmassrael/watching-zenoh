// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Decision D4 of `docs/session-lifecycle-intent.md` on the fixed-memory host: a dial made for
//! a node closes at an InitAck from another one.
//!
//! The host dials a far end on the lwIP loopback. The far end answers the `InitSyn` with an
//! InitAck from `FIXTURE_LISTENER_ZID` and reads the next datagram the dialler sends. A dial
//! made for another zid ends with INVALID, upstream's reason, and never sends an OpenSyn. What it
//! tells the far end is the build's `establishment-failure`: a Close carrying the reason under
//! `close-with-reason`, nothing under `fin`. A dial made for the zid the InitAck carries sends its
//! OpenSyn. The same far end gives every answer, so the refusal can only be the zid's.
//!
//! It runs on the node's real profile, as `session_dial_exhaustion` does: `session-slot` for
//! the session tables and `static-link-storage` for the sockets.

// Decision D4 of docs/session-lifecycle-intent.md -- a dial the fixed-memory host makes for a
// node ends at an InitAck from another one, with INVALID and no OpenSyn; on the node's real
// profile, as the exhaustion test above runs it.
#![cfg(all(
    feature = "session-unicast-open",
    feature = "session-unicast-accept",
    feature = "pubsub-put",
    feature = "codec-close",
    feature = "session-slot",
    feature = "static-link-storage"
))]

use std::net::Ipv4Addr;
use std::rc::Rc;

use wz_codecs::wire_const::{T_MID_CLOSE, T_MID_OPEN};
use wz_link_lwip::rx_sockets::{SessionRxPool, SessionRxSocket, SESSION_RX_SLOT_SIZE};
use wz_link_lwip::LwipLink;
use wz_runtime_coop::session_drive::{PumpSlots, SessionDriveConfig, SessionRole};
use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopTime, RuntimeCell};
use wz_session_core::byte_cells::ByteCells;
use wz_session_core::close_reason::CloseReason;
use wz_session_core::datagram_peer::is_init_syn;
use wz_session_core::policy::EstablishmentFailure;
use wz_session_core::session_init_params::{cookie_bytes, SessionInitParams};
use wz_session_core::session_slot::SessionSlots;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::WhatAmI;
use wz_session_lwip::datagram::{lwip_ip_stack, LwipBody, LwipPump};
use wz_session_lwip::session_host::{DialTarget, OpenedSession, SessionHost};
use wz_session_lwip::LwipLinks;
use wz_session_wire_fixtures::{craft_initack_wire_with_caps, FIXTURE_LISTENER_ZID};

/// A clock that never moves: no deadline fires, so the dialler sends nothing the far end did
/// not ask for.
#[derive(Clone, Default)]
struct Frozen;
impl ClockSource for Frozen {
    fn now_us(&self) -> u64 {
        0
    }
}

/// A deterministic stand-in for a board's TRNG.
struct Counting(u8);
impl wz_session_core::entropy::EntropySource for Counting {
    fn try_fill_bytes(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        for b in buf {
            self.0 = self.0.wrapping_add(1);
            *b = self.0;
        }
        Ok(())
    }
}

type LinkRc = Rc<LwipLink>;
type Slots = SessionSlots<
    wz_runtime_coop::CoopRuntime<Frozen, LwipBody<LinkRc>>,
    CoopTime<Frozen>,
    LwipBody<LinkRc>,
    Counting,
    1,
>;
type Pumps = PumpSlots<Frozen, LwipPump<LinkRc>, 1, LwipBody<LinkRc>>;

/// The dialler's sequence-number and request-id resolutions (2 and 2) and batch size: the
/// InitAck answers them unchanged, so nothing but its zid can refuse it.
const SN_RES_BYTE: u8 = 2 | (2 << 2);
const BATCH: u16 = 1024;

fn params() -> SessionInitParams {
    SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: wz_session_core::session_zid::SessionZid::from_array([0xb0; 4]),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: BATCH,
        lease_ms: 10_000,
        keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
        initial_sn: 0,
        cookie: cookie_bytes([]),
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        limits: wz_session_core::limits::SessionLimits::BUILD,
        cookie_signing_key: SigningKey::from_slice(&[7u8; 32]).expect("key").into(),
        region: None,
    }
}

/// Dial the far end for `expected`, answer its `InitSyn` with an InitAck from
/// `FIXTURE_LISTENER_ZID`, and return the next datagram the dialler sent, if it sent one, and the
/// reason its session recorded for its end.
fn after_the_init_ack(
    expected: [u8; 16],
    sink_port: u16,
    cell: &'static RuntimeCell<Frozen, 4, 256, 4>,
    sessions: &'static Slots,
    pumps: &'static Pumps,
    sockets: &'static SessionRxPool<1>,
) -> (Option<Vec<u8>>, Option<CloseReason>) {
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link: LinkRc = Rc::new(link);
    let runtime = cell
        .start::<LwipBody<LinkRc>>(Frozen)
        .expect("the runtime starts once");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let host: SessionHost<Frozen, LinkRc, Counting, 1, 1> = SessionHost::new(
        CoopLocalSet::try_new(&runtime).expect("the heap has room"),
        sessions,
        pumps,
        lwip_ip_stack(
            LwipLinks::new(link.clone(), sockets),
            Ipv4Addr::LOCALHOST,
            Box::leak(Box::new(ByteCells::<SESSION_RX_SLOT_SIZE, 1>::new())),
        ),
    );
    let mut sink: SessionRxSocket =
        wz_link_lwip::test_bind::session_rx(&link, sink_port).expect("bind the far end");

    let opened: OpenedSession<Frozen, LwipBody<LinkRc>> = host
        .dial(
            DialTarget::node(
                std::net::SocketAddr::from(([127, 0, 0, 1], sink_port)),
                expected,
            ),
            Counting(0xb0),
            params,
            SessionDriveConfig {
                timeouts: SessionTimeouts::spec_defaults(),
                role: SessionRole::Initiator,
                max_iters: None,
            },
            |_| |_: wz_session_core::driver_loop::IterationEvent<'_, '_>| {},
        )
        .expect("the host has a socket, a slot, a pump cell and a task cell");

    let turn = |sink: &mut SessionRxSocket| {
        local.run_until_idle();
        link.poll_loopback();
        link.check_timeouts();
        sink.try_recv()
    };
    let init_syn = (0..8)
        .find_map(|_| turn(&mut sink))
        .expect("the dial sent its InitSyn");
    assert!(
        is_init_syn(init_syn.data.as_slice()),
        "the first datagram is the InitSyn"
    );
    let init_ack = craft_initack_wire_with_caps(&[0xC0, 0x01], SN_RES_BYTE, BATCH);
    sink.send_to(init_syn.src_addr, init_syn.src_port, &init_ack)
        .expect("the far end answers");
    let next = (0..8).find_map(|_| turn(&mut sink));
    (
        next.map(|next| next.data.as_slice().to_vec()),
        opened.actions.close_reason(),
    )
}

/// Turned red by an InitAck of another node taken as the one asked for, which sends the OpenSyn,
/// and by an end told otherwise than the build's `establishment-failure` says.
#[test]
fn a_dial_the_fixed_memory_host_makes_for_another_node_closes_invalid_at_the_init_ack() {
    static RUNTIME: RuntimeCell<Frozen, 4, 256, 4> = RuntimeCell::new();
    static SESSIONS: Slots = SessionSlots::new();
    static PUMPS: Pumps = PumpSlots::new();
    static SOCKETS: SessionRxPool<1> = SessionRxPool::new();
    let mut another = [0u8; 16];
    another[..4].copy_from_slice(&[0xB0, 0xB1, 0xB2, 0xB3]);
    let (next, reason) = after_the_init_ack(another, 7821, &RUNTIME, &SESSIONS, &PUMPS, &SOCKETS);
    assert_eq!(reason, Some(CloseReason::Invalid));
    match params().policy.establishment_failure() {
        EstablishmentFailure::CloseWithReason => {
            let next = next.expect("the dialler sent a datagram after the InitAck");
            assert_eq!(
                next.first().map(|h| h & 0x1f),
                Some(T_MID_CLOSE),
                "the datagram after the InitAck is a Close, not an OpenSyn: {next:02x?}"
            );
            assert_eq!(
                next.get(1).copied(),
                Some(CloseReason::Invalid as u8),
                "and it carries INVALID: {next:02x?}"
            );
        }
        // As zenoh-pico's dial: the far end reads neither a Close nor an OpenSyn.
        EstablishmentFailure::Fin => {
            assert_eq!(next, None, "nothing follows the InitAck");
        }
    }
}

#[test]
fn a_dial_the_fixed_memory_host_makes_for_the_node_that_answers_goes_on_to_the_open() {
    static RUNTIME: RuntimeCell<Frozen, 4, 256, 4> = RuntimeCell::new();
    static SESSIONS: Slots = SessionSlots::new();
    static PUMPS: Pumps = PumpSlots::new();
    static SOCKETS: SessionRxPool<1> = SessionRxPool::new();
    let mut the_node = [0u8; 16];
    the_node[..FIXTURE_LISTENER_ZID.len()].copy_from_slice(&FIXTURE_LISTENER_ZID);
    let (next, reason) = after_the_init_ack(the_node, 7822, &RUNTIME, &SESSIONS, &PUMPS, &SOCKETS);
    let next = next.expect("the dialler sent a datagram after the InitAck");
    assert_eq!(
        next.first().map(|h| h & 0x1f),
        Some(T_MID_OPEN),
        "the datagram after the InitAck is the OpenSyn: {next:02x?}"
    );
    assert_eq!(reason, None);
}
