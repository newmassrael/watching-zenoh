// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session lifecycle queries a session of this engine answers
//! (`docs/session-lifecycle-intent.md`): a commander the node's declaration grants asks, under
//! `@/<zid>/<whatami>/session/`, that the links the node holds with a peer be closed or reset, and
//! reads what the node holds for it. The answers and the rules of who may ask are
//! `wz_session_core::lifecycle_query`'s; what is here is the engine's part of them, the links of
//! its faces.
//!
//! A query is asked by the zid the key of the link it came in on proved, and by nobody where that
//! link proved none: a plain link's peer only claims its zid, and a query of the session's own is
//! asked over no link. The commander of a sealed command is the one whose key signed it.
//!
//! A close takes the peer out of what the node holds before it ends its links: an endpoint the
//! session dials that reached the peer is dialled no more, and a status names it as a machine of the
//! peer's, with where its link stands. A node that routes also holds a peer by its zid: an `open`
//! asks it to dial the peer at the locators its graphs hold, or to wait for the peer's own session,
//! and to do so again after each loss until a close (`peers`). Another node is told of no locator by
//! a graph it keeps, and serves no open query.
//!
//! The host declares a queryable on each of [`SessionLifecycle::patterns`], complete as it answers
//! every key it matches ([`COMPLETE`]), and hands each of their queries to
//! [`SessionLifecycle::answer`].

#[cfg(feature = "router")]
pub(crate) mod peers;

use alloc::string::String;
#[cfg(feature = "router")]
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_capi_port::{EngineCallbacks, QueryRow};
use wz_session_core::credential_identity::zid_from_wire;
use wz_session_core::lifecycle_query::{
    Answered, CloseOrder, HeapGrants, LifecycleQueries, MachineReport, MapSeed, NoOpener,
    PeerIntent, PeerMachines, SealHost, SessionDirectory, SessionLinks,
};
use wz_session_core::peer_connection::PeerConnectionState;
use wz_session_core::query_sink::QueryRef;
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

#[cfg(feature = "router")]
use self::peers::{Opener, Peers};
use crate::{ClockSource, CoopLinks, EngineHandle, EngineHold, Session};

/// Whether the queryables of the lifecycle queries are declared complete.
pub const COMPLETE: bool = true;

/// The links of a session as the lifecycle queries read and order them, reached while the session
/// is open.
struct Links<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    EngineHandle<Session<L, C, Abi>>,
);

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    SessionDirectory for Links<L, C, Abi>
{
    fn order_close(&self, peer_zid: &[u8]) -> CloseOrder {
        self.0
            .upgrade()
            .map(|session| session.order_closed(peer_zid))
            .unwrap_or_default()
    }

    fn links(&self, peer_zid: &[u8]) -> SessionLinks {
        self.0
            .upgrade()
            .map(|session| session.links_with(peer_zid))
            .unwrap_or_default()
    }
}

/// What the node holds a peer by: the endpoints its session dials, and with `router` the peers it
/// was asked to hold by their zid.
struct Held<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    session: EngineHandle<Session<L, C, Abi>>,
    #[cfg(feature = "router")]
    peers: Arc<Peers<L, C, Abi>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Clone
    for Held<L, C, Abi>
{
    fn clone(&self) -> Self {
        Self {
            session: self.session,
            #[cfg(feature = "router")]
            peers: Arc::clone(&self.peers),
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> PeerIntent
    for Held<L, C, Abi>
{
    fn withdraw(&self, peer_zid: &[u8]) {
        let (Some(node), Some(session)) = (zid_from_wire(peer_zid), self.session.upgrade()) else {
            return;
        };
        #[cfg(feature = "router")]
        let dialled = self.peers.withdraw(&session, node);
        #[cfg(not(feature = "router"))]
        let dialled = Vec::new();
        session.withdraw_node(&node, &dialled);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> PeerMachines
    for Held<L, C, Abi>
{
    fn each_machine(&self, peer_zid: &[u8], each: &mut dyn FnMut(&MachineReport<'_>)) {
        let (Some(node), Some(session)) = (zid_from_wire(peer_zid), self.session.upgrade()) else {
            return;
        };
        let mut report = |endpoint: Option<&str>, state: PeerConnectionState| {
            let words = state.words();
            each(&MachineReport {
                endpoint,
                state: words.state,
                cause: words.cause,
                in_intent: state.in_intent(),
            });
        };
        for (endpoint, state) in session.endpoints_of(&node) {
            report(Some(&endpoint), state);
        }
        #[cfg(feature = "router")]
        if let Some(state) = self.peers.state(&session, &node) {
            report(None, state);
        }
    }
}

/// The queries of a node, served by an opener `O` where it has one.
type QueriesOf<L, C, Abi, O> =
    LifecycleQueries<HeapGrants, Links<L, C, Abi>, Held<L, C, Abi>, Held<L, C, Abi>, O>;

/// The queries of one session, by whether its node opens sessions by a zid.
// One of them stands for each session that hosts its queries, behind the lock that holds it.
#[cfg_attr(feature = "router", allow(clippy::large_enum_variant))]
enum Queries<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    /// A node that opens none.
    Closing(QueriesOf<L, C, Abi, NoOpener>),
    /// A node that routes.
    #[cfg(feature = "router")]
    Opening(QueriesOf<L, C, Abi, Opener<L, C, Abi>>),
}

/// `$body` with `$queries` the queries `$of` holds, whichever they are.
macro_rules! with_queries {
    ($of:expr, $queries:ident => $body:expr) => {
        match $of {
            Queries::Closing($queries) => $body,
            #[cfg(feature = "router")]
            Queries::Opening($queries) => $body,
        }
    };
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Queries<L, C, Abi>
{
    /// These queries with `seal` verifying the sealed commands and sealing the replies to them.
    fn with_seal(self, seal: impl SealHost + Send + 'static) -> Self {
        match self {
            Self::Closing(queries) => Self::Closing(queries.with_seal(seal)),
            #[cfg(feature = "router")]
            Self::Opening(queries) => Self::Opening(queries.with_seal(seal)),
        }
    }
}

/// The lifecycle queries of one session, shared by the queryables its host declares for them. It
/// holds the session by no count, so a queryable of the session may keep it.
pub struct SessionLifecycle<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    session: EngineHandle<Session<L, C, Abi>>,
    /// Held while a query is judged and not while its reply is sent.
    queries: wz_host_sync::Mutex<Queries<L, C, Abi>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    SessionLifecycle<L, C, Abi>
{
    /// The lifecycle queries of `session`, opened as `whatami`, for the commanders `grants` names.
    /// `reset_seed` keys the table of the resets taken (`LifecycleQueries::new`). Every sealed
    /// command is refused until [`Self::with_seal`] says what verifies one. A session that is a
    /// router's serves the `open` query too.
    pub fn new(
        session: &EngineHold<Session<L, C, Abi>>,
        whatami: WhatAmI,
        grants: HeapGrants,
        reset_seed: MapSeed,
    ) -> Self {
        let handle = EngineHold::downgrade(session);
        let held = Held {
            session: handle,
            #[cfg(feature = "router")]
            peers: Arc::new(Peers::new(handle, session.session_zid().as_slice())),
        };
        let queries = LifecycleQueries::new(
            &zid_to_zenoh_hex(session.session_zid().as_slice()),
            whatami.to_str(),
            grants,
            Links(handle),
            reset_seed,
        )
        .with_intent(held.clone())
        .with_machines(held.clone());
        #[cfg(feature = "router")]
        let queries = if whatami == WhatAmI::Router {
            Queries::Opening(queries.with_opener(Opener(held.peers)))
        } else {
            Queries::Closing(queries)
        };
        #[cfg(not(feature = "router"))]
        let queries = Queries::Closing(queries);
        Self {
            session: handle,
            queries: wz_host_sync::Mutex::new(queries),
        }
    }

    /// These queries with `seal` verifying the sealed commands and sealing the replies to them.
    pub fn with_seal(self, seal: impl SealHost + Send + 'static) -> Self {
        Self {
            session: self.session,
            queries: wz_host_sync::Mutex::new(self.queries.into_inner().with_seal(seal)),
        }
    }

    /// The key expressions a queryable is declared on for these queries.
    pub fn patterns(&self) -> Vec<String> {
        with_queries!(&*self.queries.lock(), queries => queries.patterns())
    }

    /// Answer `query`, the call on the row `row` of a queryable of [`Self::patterns`], with its one
    /// reply: what was done with it, or `None` where the session is closed and nothing was.
    pub fn answer(&self, query: &QueryRef<'_>, row: QueryRow) -> Option<Answered> {
        let session = self.session.upgrade()?;
        let (answered, reply) =
            with_queries!(&*self.queries.lock(), queries => queries.judge(query));
        if let Some(reply) = reply {
            // A reply the session refused is counted there; what was asked was done all the same.
            let _ = wz_capi_port::answer_query(&*session, row, query.keyexpr, &mut |out| {
                let _ = reply.send(out);
            });
        }
        Some(answered)
    }
}
