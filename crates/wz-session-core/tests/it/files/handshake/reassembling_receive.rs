// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The receive in place that reassembles: what becomes of a chain of fragments as the link's units
//! come, whose key it is staged under and by which rule, and what the sink is told of it. Every
//! unit is written here as its bytes, so nothing the session writes is held against itself.

use super::world::{
    drive_to_established, fixture_session_init_params, new_session_actions, new_session_engine,
    LifecycleRecordingDriver, SessionLinkActions, SetClock, TestEngine,
};
use std::sync::Arc;
use wz_session_core::chain_staging::{ChainStaging, HeapStaging};
use wz_session_core::drive::{
    dispatch_datagram, dispatch_datagram_reassembling, DatagramPath, DatagramReader, ReadFor,
};
use wz_session_core::driver_loop::{
    DriverLoopOutcome, EventSink, InPlaceFragment, IterationEvent, ReassemblyDropReason,
};
use wz_session_core::reassembly_dispatch::{
    ChainPeers, FacePeers, ManyPeers, PoolOverflow, ReassemblyConfig, ReassemblyDispatcher,
};
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};
use wz_session_wire_fixtures::{craft_initack_wire, craft_openack_wire, FIXTURE_LISTENER_ZID};

/// The zid of the peer of a session whose handshake no test here reads.
const PEER: [u8; 4] = [0x0A; 4];

/// A reliable Fragment with more to come (`0x06 | R | M`), its number in one byte.
fn more(sn: u8, payload: &[u8]) -> Vec<u8> {
    [&[0x66, sn], payload].concat()
}

/// A reliable Frame of no record (`0x05 | R`).
fn empty_frame(sn: u8) -> Vec<u8> {
    vec![0x25, sn]
}

/// A link's receive, and the session and the machine it reads for.
struct Receive {
    actions: Arc<SessionLinkActions>,
    engine: TestEngine,
    reader: DatagramReader,
}

impl Receive {
    fn made() -> Self {
        let actions = new_session_actions(
            Arc::new(LifecycleRecordingDriver::default()),
            fixture_session_init_params(),
            SetClock::new(),
        )
        .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        Self {
            actions,
            engine,
            reader: DatagramReader::new(),
        }
    }

    /// Of a session established with [`PEER`] by its machine's events alone.
    fn established() -> Self {
        let mut receive = Self::made();
        receive
            .actions
            .fact_remote_peer_zid(|slot| *slot = Some(PEER.into()));
        drive_to_established(&mut receive.engine);
        receive
    }

    /// Of a session that dialled and has written its InitSyn.
    fn dialling() -> Self {
        let mut receive = Self::made();
        receive.engine.process_event(E::OutboundStart);
        receive.engine.process_event(E::LinkOpened);
        receive
    }

    /// `unit` read into `chains`, each event of it told to `sink`.
    fn read<const SLOTS: usize, const BYTES: usize, St, P>(
        &mut self,
        unit: &[u8],
        chains: &mut ReassemblyDispatcher<SLOTS, BYTES, St, P>,
        sink: &mut impl EventSink,
    ) where
        St: ChainStaging<SLOTS, BYTES>,
        P: ChainPeers,
    {
        dispatch_datagram_reassembling(
            unit,
            ReadFor::new(&self.actions, self.actions.kernel_peer()),
            &mut self.engine,
            &mut self.reader,
            chains,
            0,
            sink,
        );
    }

    /// `unit` read by a receive that holds no Router.
    fn read_alone(&mut self, unit: &[u8], sink: &mut impl EventSink) -> DatagramPath {
        dispatch_datagram(
            unit,
            ReadFor::new(&self.actions, self.actions.kernel_peer()),
            &mut self.engine,
            &mut self.reader,
            0,
            sink,
        )
    }
}

fn config() -> ReassemblyConfig {
    ReassemblyConfig::new(2, 5_000)
}

/// A Frame or a Fragment the sequence-number gate drops ends no chain of its channel, and each
/// drop is told once. Turned red by a receive that ends the chain of a dropped head
/// (`drive::fragment_in_place`, `drive::dispatch_unit`).
#[test]
fn a_unit_its_gate_drops_leaves_the_chain_under_way() {
    let mut receive = Receive::established();
    let mut chains: ReassemblyDispatcher<4, 4096> = ReassemblyDispatcher::new(config());
    let mut rejected = 0usize;
    for unit in [
        more(10, &[1]),
        empty_frame(9),
        more(11, &[1]),
        more(9, &[1]),
    ] {
        receive.read(&unit, &mut chains, &mut |event: IterationEvent<'_, '_>| {
            rejected += usize::from(matches!(
                event,
                IterationEvent::Poll(DriverLoopOutcome::RxSnRejected { .. })
            ));
        });
        assert_eq!(chains.active_chains(), 1, "behind {unit:02x?}");
    }
    assert_eq!(rejected, 2, "the frame and the last fragment");
}

/// Under oldest-wins a Router of one slot gives the slot of its chain to the next chain begun, and
/// the sink is told of the ended one once, as evicted. Turned red by a staging that drops what the
/// Router displaced (`driver_loop::rejoin_fragment`).
#[test]
fn a_chain_displaced_by_a_new_one_is_told_as_evicted() {
    let mut receive = Receive::established();
    let mut chains: ReassemblyDispatcher<1, 4096> =
        ReassemblyDispatcher::new(config().with_pool_overflow(PoolOverflow::OldestWins));
    let mut dropped = Vec::new();
    // The second is best-effort (`0x06 | M`), a chain of its own.
    for unit in [more(30, &[1]), vec![0x46, 30, 1]] {
        receive.read(&unit, &mut chains, &mut |event: IterationEvent<'_, '_>| {
            if let IterationEvent::ReassemblyDropped(reason) = event {
                dropped.push(reason);
            }
        });
    }
    assert_eq!(dropped, [ReassemblyDropReason::Evicted]);
    assert_eq!(chains.active_chains(), 1, "the new chain holds the slot");
}

/// A receive with no Router passes a Fragment through the gates a staged one passes and then drops
/// it: it is told as a step with nothing to hand on, and a Frame numbered behind it is stale.
/// Turned red by a receive that drops it ahead of its gates (`drive::fragment_without_router`).
#[test]
fn a_fragment_with_no_router_passes_its_gates_and_is_dropped() {
    let mut receive = Receive::established();
    let mut handed_nothing = 0usize;
    // A Fragment with none to come (`0x06 | R`).
    let path = receive.read_alone(&[0x26, 10, 1], &mut |event: IterationEvent<'_, '_>| {
        handed_nothing += usize::from(matches!(
            event,
            IterationEvent::Poll(DriverLoopOutcome::SideEffectOnly)
        ));
    });
    assert_eq!(path, DatagramPath::FragmentUnstaged);
    assert_eq!(handed_nothing, 1, "told once, with nothing handed on");
    let mut rejected = 0usize;
    receive.read_alone(&empty_frame(9), &mut |event: IterationEvent<'_, '_>| {
        rejected += usize::from(matches!(
            event,
            IterationEvent::Poll(DriverLoopOutcome::RxSnRejected { .. })
        ));
    });
    assert_eq!(rejected, 1, "the fragment's number moved the gate");
}

/// A Router whose chains are each one link's (`FacePeers`) keys them by no peer, and one the links
/// of several peers share (`ManyPeers`) by the peer's zid. Turned red by a staging that keys by the
/// zid where the Router's `ChainPeers::LINK_KEYED` is false (`drive::fragment_in_place`).
#[test]
fn a_chain_is_keyed_by_its_peer_only_in_a_router_of_many() {
    let mut receive = Receive::established();
    let mut face: ReassemblyDispatcher<4, 4096, HeapStaging<4, 4096>, FacePeers> =
        ReassemblyDispatcher::new(config());
    let mut shared: ReassemblyDispatcher<4, 4096, HeapStaging<4, 4096>, ManyPeers> =
        ReassemblyDispatcher::new(config());
    let mut unheard = |_: IterationEvent<'_, '_>| {};
    receive.read(&more(10, &[1]), &mut face, &mut unheard);
    receive.read(&more(11, &[1]), &mut shared, &mut unheard);
    assert_eq!(
        (face.active_chains(), shared.active_chains()),
        (1, 1),
        "CONTROL: each Router staged its chain"
    );
    assert_eq!((face.abort_peer(&PEER), face.abort_peer(&[])), (0, 1));
    assert_eq!((shared.abort_peer(&[]), shared.abort_peer(&PEER)), (0, 1));
}

/// A link this node dialled keys its chains by the zid its InitAck carried, the handshake read
/// whole through the same receive. Turned red by an admission that records the zid where the
/// chains do not read it (`SessionLinkActions::record_init`, `drive::chain_peer`).
#[test]
fn a_dialled_links_chain_is_keyed_by_the_zid_of_its_init_ack() {
    let mut receive = Receive::dialling();
    let mut shared: ReassemblyDispatcher<4, 4096, HeapStaging<4, 4096>, ManyPeers> =
        ReassemblyDispatcher::new(config());
    for unit in [
        craft_initack_wire(&[0x11; 8]),
        craft_openack_wire(5),
        more(5, &[1]),
    ] {
        receive.read(&unit, &mut shared, &mut |_: IterationEvent<'_, '_>| {});
    }
    assert_eq!(shared.active_chains(), 1, "CONTROL: the chain was staged");
    assert_eq!(
        (
            shared.abort_peer(&[]),
            shared.abort_peer(&FIXTURE_LISTENER_ZID)
        ),
        (0, 1)
    );
}

/// A sink that answers the fragment's door itself.
#[derive(Default)]
struct Door {
    told: Vec<(u64, Vec<u8>)>,
    events: usize,
}

impl EventSink for Door {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        self.events += usize::from(matches!(event, IterationEvent::InPlaceFragment(_)));
    }

    fn fragment(&mut self, fragment: InPlaceFragment<'_>) {
        self.told.push((fragment.sn(), fragment.payload().to_vec()));
    }

    fn takes_units(&mut self, _begun: bool) {}
}

/// A Fragment staged is told once, through the sink's fragment door: a sink that answers the door
/// is handed no event of it, and one that keeps the door's default is handed exactly one. Turned
/// red by a staging that tells it as an event (`drive::fragment_in_place`), or a default that
/// tells nothing.
#[test]
fn a_fragment_staged_is_told_once_through_the_sinks_door() {
    let mut receive = Receive::established();
    let mut chains: ReassemblyDispatcher<4, 4096> = ReassemblyDispatcher::new(config());
    let mut door = Door::default();
    receive.read(&more(10, &[0xAB, 0xCD]), &mut chains, &mut door);
    assert_eq!(door.told, [(10, vec![0xAB, 0xCD])]);
    assert_eq!(door.events, 0, "and not as an event");
    let mut events = 0usize;
    receive.read(
        &more(11, &[0xEF]),
        &mut chains,
        &mut |event: IterationEvent<'_, '_>| {
            events += usize::from(matches!(event, IterationEvent::InPlaceFragment(_)));
        },
    );
    assert_eq!(events, 1, "the door's default tells it as its event");
    assert_eq!(chains.active_chains(), 1, "CONTROL: both were staged");
}

/// A Fragment is staged under the marker rule its session's Open settled and not the one the facts
/// say now: a peer whose InitAck carried no patch level marks no chain, so a start without a marker
/// is staged even where the facts were moved to a level with markers after the Open and the Router
/// was built to ask for them. Turned red by a staging that reads the facts again
/// (`drive::fragment_in_place`).
#[test]
fn a_fragment_is_staged_under_the_rule_its_open_settled() {
    let mut receive = Receive::dialling();
    for unit in [craft_initack_wire(&[0x11; 8]), craft_openack_wire(5)] {
        receive.read_alone(&unit, &mut |_: IterationEvent<'_, '_>| {});
    }
    assert_eq!(receive.engine.get_current_state(), S::Established);
    assert!(
        !receive.actions.fragmentation_markers_negotiated(),
        "CONTROL: no patch level, no markers"
    );
    receive
        .actions
        .fact_negotiated_patch(|slot| *slot = Some(wz_session_core::extpatch::CURRENT_PATCH));
    assert!(
        receive.actions.fragmentation_markers_negotiated(),
        "CONTROL: the facts now say markers"
    );
    let mut chains: ReassemblyDispatcher<4, 4096> =
        ReassemblyDispatcher::new(config().with_fragmentation_markers(true));
    receive.read(&more(5, &[0xAB]), &mut chains, &mut |_: IterationEvent<
        '_,
        '_,
    >| {});
    assert!(
        !chains.fragmentation_markers(),
        "the Open's rule is written"
    );
    assert_eq!(chains.active_chains(), 1);
}
