// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The peers a router was asked to hold by their zid (`docs/session-lifecycle-intent.md`, D5, D10
//! and D15): the session core's (`wz_session_core::held_peers`), held by this node's session. A peer
//! is dialled at the locators the router's graphs hold for it. The pass that moves the machines runs
//! before each query is answered, so a status says what stands now, and from a periodic job of the
//! session's while there is work for it.
//!
//! Lock order: the queries', these peers', the session's.

use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_capi_port::{EngineCallbacks, Refusal, Tick};
use wz_session_core::credential_identity::zid_from_wire;
use wz_session_core::held_peers::HeldPeers;
use wz_session_core::lifecycle_query::{OpenMode, OpenOutcome, PeerOpener};
use wz_session_core::locator_directory::DirectoryZid;
use wz_session_core::peer_connection::PeerConnectionState;

use crate::{ClockSource, CoopLinks, EngineHandle, Session};

/// How often the session's periodic job looks at the peers, in milliseconds: a tenth of the wait
/// zenoh dials a lost endpoint again after
/// (`commons/zenoh-config/src/defaults.rs` @ `period_init_ms: Some(ModeDependentValue::Unique(1000)),`).
const LOOK_MS: u64 = 100;

struct State {
    held: HeldPeers,
    /// Whether the session's periodic job looks at them.
    looked_at: bool,
}

/// The peers a router holds by their zid.
pub(crate) struct Peers<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    session: EngineHandle<Session<L, C, Abi>>,
    state: wz_host_sync::Mutex<State>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Peers<L, C, Abi>
{
    /// No peer held by the node `session` is, whose zid is `own`.
    pub(crate) fn new(session: EngineHandle<Session<L, C, Abi>>, own: &[u8]) -> Self {
        Self {
            session,
            state: wz_host_sync::Mutex::new(State {
                held: HeldPeers::new(zid_from_wire(own).unwrap_or_default()),
                looked_at: false,
            }),
        }
    }

    /// Hold `peer` no more. The faces whose dials for it are under way, which their owner lets go
    /// of.
    pub(super) fn withdraw(&self, session: &Session<L, C, Abi>, peer: DirectoryZid) -> Vec<u64> {
        self.state.lock().held.withdraw(session, peer)
    }

    /// Where the machine of `peer` stands; `None` for one the node was never asked to hold.
    pub(super) fn state(
        &self,
        session: &Session<L, C, Abi>,
        peer: &DirectoryZid,
    ) -> Option<PeerConnectionState> {
        let mut state = self.state.lock();
        state.held.settle(session);
        state.held.state(peer)
    }

    /// Hold `peer` from now on: dial it, or in the passive mode wait for its own session.
    fn open(self: &Arc<Self>, peer: DirectoryZid, mode: OpenMode) -> OpenOutcome {
        let Some(session) = self.session.upgrade() else {
            return OpenOutcome::OpenerGone;
        };
        let mut state = self.state.lock();
        if !state.looked_at {
            let peers = Arc::downgrade(self);
            let look = Tick::shared(move || peers.upgrade().is_some_and(|peers| peers.look()));
            match session.start_ticker(LOOK_MS, look) {
                Ok(_) => state.looked_at = true,
                Err(Refusal::Closed) => return OpenOutcome::OpenerGone,
                Err(_) => return OpenOutcome::NoRoom,
            }
        }
        let held = match mode {
            OpenMode::Dial => state.held.open(&*session, peer),
            OpenMode::Passive => state.held.open_passive(&*session, peer),
        };
        match held {
            Ok(()) => OpenOutcome::Accepted,
            Err(_) => OpenOutcome::NoRoom,
        }
    }

    /// The periodic job: whether it is to run again.
    fn look(&self) -> bool {
        let Some(session) = self.session.upgrade() else {
            return false;
        };
        let mut state = self.state.lock();
        state.held.settle(&*session);
        state.looked_at = state.held.is_at_work();
        state.looked_at
    }
}

/// The opener of a router's lifecycle queries: its peers, held by a zid.
pub(crate) struct Opener<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(pub(crate) Arc<Peers<L, C, Abi>>);

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> PeerOpener
    for Opener<L, C, Abi>
{
    fn open(&self, peer_zid: &[u8], mode: OpenMode) -> OpenOutcome {
        match zid_from_wire(peer_zid) {
            Some(peer) => self.0.open(peer, mode),
            None => OpenOutcome::NotAZid,
        }
    }
}
