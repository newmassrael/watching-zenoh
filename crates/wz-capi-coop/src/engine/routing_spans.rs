// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The spans of upstream's routing round what a session that is no node registers of what its
//! links declare: the router core's (`wz_router_core::routing_spans`), which every engine opens.
//!
//! A node's router opens them round what it registers. A session that is no node registers its
//! peers' declarations in the remote tables of its application's half, whose holder's own observer
//! ([`Registered`]) opens the registration in the north hat there, inside the `demux` the dispatch
//! of the Declare opens round it ([`demux`]), as upstream's client and peer hats register inside
//! the `demux` of each message
//! (`zenoh/src/net/primitives/demux.rs` @ `tracing::debug_span!(`).

use wz_capi_port::EngineCallbacks;
use wz_router_core::routing_spans::{self, Held};
use wz_session_core::decl_sink::{DeclSink, DeclView, OwnDeclSink};
use wz_session_core::session_zid::SessionZid;

use super::{ClockSource, CoopLinks, Session};

/// The program's observer of what the peers declare (`O`), in tables whose holder's own observer
/// is the spans'.
pub(super) struct Spans<O>(O);

impl<O: DeclSink> DeclSink for Spans<O> {
    const OBSERVES: bool = O::OBSERVES;

    type Own = Registered;

    fn on_declared(&mut self, decl: &dyn DeclView) {
        self.0.on_declared(decl);
    }

    fn on_refused(&mut self, keyexpr: Option<&str>) {
        self.0.on_refused(keyexpr);
    }
}

impl<O> From<O> for Spans<O> {
    fn from(other: O) -> Self {
        Self(other)
    }
}

/// What opens the spans of the registrations of one table: none until the session's open says it
/// is no node ([`Session::open_routing_spans`]).
#[derive(Default)]
pub(super) struct Registered {
    opens: bool,
    /// Whether the table is of the queryables, and not of the subscribers.
    queryable: bool,
}

wz_session_core::zero_empty!(Registered { opens, queryable });

impl OwnDeclSink for Registered {
    const TOLD: bool = true;

    fn on_declared(&mut self, decl: &dyn DeclView) {
        if self.opens {
            routing_spans::registered_north(self.queryable, decl.keyexpr());
        }
    }
}

/// The `demux` of the session of zid `zid` round one Declare of a link of it: of no face of a
/// router, as the session has no face table, so of `src` 0, as the tokio engine's session opens it.
pub(super) fn demux(zid: &SessionZid) -> Held {
    routing_spans::demux(
        wz_routing_graph::Zid::from_slice(zid.as_slice()),
        wz_router_core::face::FaceId(0),
    )
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Open the spans of what the links of a session that is no node declare, from its open on. A
    /// node opens none here: its router opens them round what it registers.
    pub(super) fn open_routing_spans(&self) {
        let Some(mut core) = self.live() else {
            return;
        };
        if core.0.engine.config.node.is_some() {
            return;
        }
        let app = &mut core.0.app;
        *app.remote_subscribers.own_observer_mut() = Registered {
            opens: true,
            queryable: false,
        };
        #[cfg(any(feature = "query", feature = "queryable"))]
        {
            *app.remote_queryables.own_observer_mut() = Registered {
                opens: true,
                queryable: true,
            };
        }
    }
}
