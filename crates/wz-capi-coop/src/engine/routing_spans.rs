// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The spans of upstream's routing round what a session that is no node registers of what its
//! links declare: the router core's (`wz_router_core::routing_spans`), which every engine opens.
//!
//! A node's router opens them round what it registers. A session that is no node registers its
//! peers' declarations in the remote tables of its application's half, which hand each one to the
//! observers installed on them: the observer here opens the registration in the north hat there,
//! inside the `demux` the dispatch of the Declare opens round it ([`demux`]), as upstream's client
//! and peer hats register inside the `demux` of each message
//! (`zenoh/src/net/primitives/demux.rs` @ `tracing::debug_span!(`).

use wz_capi_port::EngineCallbacks;
use wz_router_core::routing_spans::{self, Held};
use wz_session_core::decl_sink::{DeclSink, DeclView};
use wz_session_core::session_zid::SessionZid;

use super::registry::App;
use super::{ClockSource, CoopLinks, Session};

/// An observer of what the peers declare of one plane: another observer (`O`, the declaration
/// watch's in a build with it), or the spans of the registration of a subscriber or of a queryable,
/// which need nothing of their own to be held.
pub(super) enum Spans<O> {
    Other(O),
    Subscribers,
    #[cfg(any(feature = "query", feature = "queryable"))]
    Queryables,
}

// The arena's plan lays the observer lists out for the heap profile's boxed observers
// (`crate::arena`): the two kinds of spans take the room of the watch's observer and no more.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
const _: () = assert!(
    core::mem::size_of::<Spans<super::decl_watch::WatchObserver<core::convert::Infallible>>>()
        <= core::mem::size_of::<wz_session_core::decl_sink::BoxedDeclSink>()
        && core::mem::align_of::<Spans<super::decl_watch::WatchObserver<core::convert::Infallible>>>(
        ) <= core::mem::align_of::<wz_session_core::decl_sink::BoxedDeclSink>()
);

impl<O: DeclSink> DeclSink for Spans<O> {
    fn on_declared(&mut self, decl: &dyn DeclView) {
        match self {
            Self::Other(other) => other.on_declared(decl),
            Self::Subscribers => routing_spans::registered_north(false, decl.keyexpr()),
            #[cfg(any(feature = "query", feature = "queryable"))]
            Self::Queryables => routing_spans::registered_north(true, decl.keyexpr()),
        }
    }
}

impl<O> From<O> for Spans<O> {
    fn from(other: O) -> Self {
        Self::Other(other)
    }
}

/// The zid of a session as upstream prints a node's, read only where a span is opened.
struct ZidText<'a>(&'a SessionZid);

impl core::fmt::Display for ZidText<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        wz_routing_graph::Zid::from_slice(self.0.as_slice()).fmt(f)
    }
}

/// The `demux` of the session of zid `zid` round one Declare of a link of it: of no face of a
/// router, as the session has no face table, so of `src` 0, as the tokio engine's session opens it.
pub(super) fn demux(zid: &SessionZid) -> Held {
    routing_spans::demux(ZidText(zid), wz_router_core::face::FaceId(0))
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Install the observers that open the spans of what the links of a session that is no node
    /// declare, once, at its open. A node installs none: its router opens the spans round what it
    /// registers. A list with no room for one (`MAX_DECL_OBSERVERS`) leaves the session open
    /// without that plane's spans, and says so.
    pub(super) fn open_routing_spans(&self) {
        let Some(mut core) = self.live() else {
            return;
        };
        if core.0.engine.config.node.is_some() {
            return;
        }
        open_on(&mut core.0.app);
    }
}

/// Install in `app` the observer of each plane that opens the spans of what is registered there.
fn open_on<Abi: EngineCallbacks>(app: &mut App<Abi>) {
    if let Err(refusal) = app
        .remote_subscribers
        .on_subscriber_declared_sink(Spans::Subscribers)
    {
        wz_session_core::diag_warn!("the subscriber routing spans are not opened: {refusal}");
    }
    #[cfg(any(feature = "query", feature = "queryable"))]
    if let Err(refusal) = app
        .remote_queryables
        .on_queryable_declared_sink(Spans::Queryables)
    {
        wz_session_core::diag_warn!("the queryable routing spans are not opened: {refusal}");
    }
}
