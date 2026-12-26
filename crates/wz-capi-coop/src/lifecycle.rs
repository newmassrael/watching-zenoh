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
//! The session dials its endpoints again after a loss whatever ended the link, so a close ends the
//! links a peer has and holds no peer away: the node has no intent, no machine and no opener to
//! state (`NoIntent`, `NoMachines`, `NoOpener`), and serves no open query.
//!
//! The host declares a queryable on each of [`SessionLifecycle::patterns`], complete as it answers
//! every key it matches ([`COMPLETE`]), and hands each of their queries to
//! [`SessionLifecycle::answer`].

use alloc::string::String;
use alloc::vec::Vec;

use wz_capi_port::{EngineCallbacks, QueryRow};
use wz_session_core::lifecycle_query::{
    Answered, CloseOrder, HeapGrants, LifecycleQueries, MapSeed, SealHost, SessionDirectory,
    SessionLinks,
};
use wz_session_core::query_sink::QueryRef;
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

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

/// The lifecycle queries of one session, shared by the queryables its host declares for them. It
/// holds the session by no count, so a queryable of the session may keep it.
pub struct SessionLifecycle<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    session: EngineHandle<Session<L, C, Abi>>,
    /// Held while a query is judged and not while its reply is sent.
    queries: wz_host_sync::Mutex<LifecycleQueries<HeapGrants, Links<L, C, Abi>>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    SessionLifecycle<L, C, Abi>
{
    /// The lifecycle queries of `session`, opened as `whatami`, for the commanders `grants` names.
    /// `reset_seed` keys the table of the resets taken (`LifecycleQueries::new`). Every sealed
    /// command is refused until [`Self::with_seal`] says what verifies one.
    pub fn new(
        session: &EngineHold<Session<L, C, Abi>>,
        whatami: WhatAmI,
        grants: HeapGrants,
        reset_seed: MapSeed,
    ) -> Self {
        let handle = EngineHold::downgrade(session);
        let queries = LifecycleQueries::new(
            &zid_to_zenoh_hex(session.session_zid().as_slice()),
            whatami.to_str(),
            grants,
            Links(handle),
            reset_seed,
        );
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
        self.queries.lock().patterns()
    }

    /// Answer `query`, the call on the row `row` of a queryable of [`Self::patterns`], with its one
    /// reply: what was done with it, or `None` where the session is closed and nothing was.
    pub fn answer(&self, query: &QueryRef<'_>, row: QueryRow) -> Option<Answered> {
        let session = self.session.upgrade()?;
        let (answered, reply) = self.queries.lock().judge(query);
        if let Some(reply) = reply {
            // A reply the session refused is counted there; what was asked was done all the same.
            let _ = wz_capi_port::answer_query(&*session, row, query.keyexpr, &mut |out| {
                let _ = reply.send(out);
            });
        }
        Some(answered)
    }
}
