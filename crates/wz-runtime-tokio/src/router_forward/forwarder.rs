// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router the tokio engine runs, as the crates above this one hold it.
//!
//! The engine crate that names the face and the locks owns the instantiation of the router: the
//! router core's methods are generic, a generic function is compiled into each crate that calls it
//! at concrete types, and a release build carries each crate's copy, so a router an image crate
//! called directly was carried once for this crate and once more for that one. The other crates
//! hold a [`RouterForwarder`] and call only its concrete entry points, which are compiled here
//! once; what they drop is dropped here too ([`ManuallyDrop`] fields under a `Drop` of this crate),
//! since a drop is compiled where it is written. An engine that puts the router of another
//! engine's face and locks in a library follows the same rule in that engine's crate.
//!
//! An entry point is a direct call of the router's method of the same name and takes what it
//! takes: the publish and route paths gain no indirect call. Only what another crate calls is an
//! entry point; [`TokioRouter`] is the whole router, for tools, the demo and tests.

use std::mem::ManuallyDrop;
use std::sync::{Arc, Weak};
use std::time::Duration;

use wz_node_time::node_clock::{NodeHlc, TimestampingEnabled};
use wz_router_core::interceptor::{InterceptorConfig, InterceptorSink};
use wz_session_core::face::{FaceEventSink, FaceLinkRow, FaceSnapshot, LinkTexts};
use wz_session_core::limits::{RuntimeLimits, SessionLimits};
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::region_partition::SouthPartition;
use wz_session_core::sink::SampleRef;
use wz_session_core::wire::RequestOwned;
use wz_session_core::wire_id::EntityId;

use super::{FaceRouter, HeldRouterQuery, LocalFaceSink, MatchPlane, TokioFace};
use crate::accept_loop::{DialIntentSender, FaceForwarder};
use crate::routing_policy::{AutoConnect, WhatAmI, Zid};
use crate::sync::PlainLocks;

/// The router this engine runs, as the router core declares it over this engine's face and locks.
///
/// A crate that names it, or calls a method of it, compiles the router again into itself: an image
/// crate that did would carry a second router. Tools, the demo and tests only; an image crate holds
/// a [`RouterForwarder`].
pub type TokioRouter = FaceRouter<TokioFace, PlainLocks>;

/// What a queryable the router hosts is handed for each query, with the id it is hosted under.
type QueryHandler = Box<dyn FnMut(&QueryRef<'_>, &mut dyn ReplyOut, EntityId) + Send>;

/// What a subscriber the router hosts is handed for each sample.
type SampleHandler = Box<dyn FnMut(&SampleRef<'_>) + Send>;

/// A router being built, before it is shared: what its open sets on it by value, in order.
pub struct RouterBuild {
    router: ManuallyDrop<TokioRouter>,
}

impl RouterBuild {
    fn into_router(self) -> TokioRouter {
        let mut this = ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so the router taken out of it has one owner, the caller.
        unsafe { ManuallyDrop::take(&mut this.router) }
    }

    fn map(self, step: impl FnOnce(TokioRouter) -> TokioRouter) -> Self {
        Self {
            router: ManuallyDrop::new(step(self.into_router())),
        }
    }

    /// The router's `with_limits`.
    pub fn with_limits(self, limits: &SessionLimits) -> Self {
        self.map(|router| router.with_limits(limits))
    }

    /// The router's `with_local_namespace`.
    #[cfg(feature = "routing-namespace")]
    pub fn with_local_namespace(self, namespace: wz_session_core::namespace::Namespace) -> Self {
        self.map(|router| router.with_local_namespace(namespace))
    }

    /// The router's `with_south_partition`.
    pub fn with_south_partition(self, partition: SouthPartition) -> Self {
        self.map(|router| router.with_south_partition(partition))
    }

    /// The router's `node_hlc`.
    pub fn node_hlc(&self) -> NodeHlc {
        self.router.node_hlc()
    }

    /// The router built, shared: what its faces' drives and the program hold.
    pub fn share(self) -> RouterForwarder {
        RouterForwarder {
            router: ManuallyDrop::new(Arc::new(self.into_router())),
        }
    }
}

impl Drop for RouterBuild {
    fn drop(&mut self) {
        // SAFETY: this is the value's drop, and the field is not used after it.
        unsafe { ManuallyDrop::drop(&mut self.router) }
    }
}

/// The router this engine runs, shared: a clone is another hold of the same router.
pub struct RouterForwarder {
    router: ManuallyDrop<Arc<TokioRouter>>,
}

impl RouterForwarder {
    /// The router of a node of `node_mode`, to be built further and then shared
    /// ([`RouterBuild::share`]).
    pub fn for_node(
        node_mode: WhatAmI,
        self_zid: Zid,
        timestamping: TimestampingEnabled,
        policy: &SessionPolicy,
        limits: &RuntimeLimits,
    ) -> RouterBuild {
        RouterBuild {
            router: ManuallyDrop::new(TokioRouter::for_node_with_clock(
                node_mode,
                self_zid,
                super::router_clock(),
                timestamping,
                policy,
                limits,
            )),
        }
    }

    /// A hold of the router that does not keep it.
    pub fn downgrade(&self) -> WeakRouterForwarder {
        WeakRouterForwarder {
            router: Arc::downgrade(&*self.router),
        }
    }

    /// The router as the accept loop drives it.
    pub fn face_forwarder(&self) -> Arc<dyn FaceForwarder + Send + Sync> {
        Arc::clone(&*self.router) as Arc<dyn FaceForwarder + Send + Sync>
    }

    /// The router's `hold_current_query`.
    pub fn hold_current_query(&self) -> Option<HeldQuery> {
        self.router.hold_current_query().map(|held| HeldQuery {
            held: ManuallyDrop::new(held),
        })
    }

    /// What the router has read of its messages, by kind.
    #[cfg(feature = "resource-snapshot")]
    pub fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.router.messages_view().reading()
    }

    /// The router's `sessions_view`.
    #[cfg(feature = "adminspace-core")]
    pub fn sessions_view(&self) -> RouterSessions {
        RouterSessions {
            view: ManuallyDrop::new(self.router.sessions_view()),
        }
    }

    /// The router's `declarations_view`.
    #[cfg(feature = "adminspace-introspection-handlers")]
    pub fn declarations_view(&self) -> RouterDeclarations {
        RouterDeclarations {
            view: ManuallyDrop::new(self.router.declarations_view()),
        }
    }

    /// The router's `table_limits_view`.
    #[cfg(feature = "adminspace-router-linkstate")]
    pub fn table_limits_view(&self) -> RouterTableLimits {
        RouterTableLimits {
            view: ManuallyDrop::new(self.router.table_limits_view()),
        }
    }

    /// The router's `admin_views`.
    #[cfg(all(
        feature = "adminspace-introspection-handlers",
        feature = "adminspace-router-linkstate"
    ))]
    pub fn admin_views(&self) -> RouterAdmin {
        RouterAdmin {
            views: ManuallyDrop::new(self.router.admin_views()),
        }
    }
}

/// The router's methods another crate calls, each the router's own method of the same name.
macro_rules! entry_points {
    ($($(#[$attr:meta])* fn $name:ident(&self $(, $arg:ident: $ty:ty)* $(,)?) $(-> $ret:ty)?;)*) => {
        impl RouterForwarder {
            $(
                $(#[$attr])*
                #[doc = concat!("The router's `", stringify!($name), "`.")]
                pub fn $name(&self $(, $arg: $ty)*) $(-> $ret)? {
                    self.router.$name($($arg),*)
                }
            )*
        }
    };
}

entry_points! {
    fn node_hlc(&self) -> NodeHlc;
    fn publish_with(
        &self,
        keyexpr: &str,
        payload: &[u8],
        options: &PublishOptions<'_>,
    ) -> Result<(), PublishError>;
    fn local_get(&self, request: &RequestOwned);
    fn watch_faces(&self, sink: FaceEventSink) -> u64;
    fn unwatch_faces(&self, id: u64) -> bool;
    fn face_snapshots(&self) -> Vec<FaceSnapshot>;
    fn face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)>;
    fn watch_matching(&self);
    fn unwatch_matching(&self);
    fn tables_looked_at(&self);
    fn matching(&self, plane: MatchPlane, keyexpr: &str, locality: Locality) -> bool;
    fn note_stop_pending(&self, waited: Duration);
    fn declare_local_interest(&self, id: u64, keyexpr: &str, queryables: bool);
    fn undeclare_local_interest(&self, id: u64, queryables: bool);
    fn set_gossip_multihop(&self, enabled: bool);
    fn register_local_queryable(
        &self,
        id: EntityId,
        keyexpr: &str,
        complete: bool,
        handler: QueryHandler,
    );
    fn host_subscriber_from(
        &self,
        id: EntityId,
        keyexpr: &str,
        origin: Locality,
        handler: SampleHandler,
    );
    fn host_queryable_from(
        &self,
        id: EntityId,
        keyexpr: &str,
        complete: bool,
        origin: Locality,
        handler: QueryHandler,
    );
    fn unhost_subscriber(&self, id: EntityId) -> bool;
    fn unhost_queryable(&self, id: EntityId) -> bool;
    fn attach_local_face(&self, sink: LocalFaceSink);
    fn set_self_locators(&self, locators: Vec<String>);
    fn enable_autoconnect_into(&self, policy: AutoConnect, tx: DialIntentSender);
    fn ingested(&self) -> usize;
    fn initial_declares_pending(&self) -> usize;
    fn autoconnects_pending(&self) -> usize;
    #[cfg(feature = "routing-token-tables")]
    fn host_token(&self, id: EntityId, keyexpr: &str);
    #[cfg(feature = "routing-token-tables")]
    fn unhost_token(&self, id: EntityId) -> bool;
    #[cfg(feature = "routing-token-tables")]
    fn local_tokens_alive(&self, keyexpr: &str) -> Vec<String>;
    #[cfg(feature = "routing-token-tables")]
    fn ask_local_tokens(&self, interest_id: u64, keyexpr: &str, current: bool, history: bool);
    #[cfg(feature = "routing-token-tables")]
    fn ask_routers_current_tokens(&self, interest_id: u64, keyexpr: &str) -> usize;
    #[cfg(feature = "routing-token-tables")]
    fn forget_local_tokens(&self, interest_id: u64) -> bool;
    #[cfg(feature = "transport-shm")]
    fn local_get_shm(
        &self,
        request: &RequestOwned,
        value: wz_session_core::extshm::ShmSendHandle,
        encoding: &wz_session_core::sample::EncodingHint,
    ) -> Result<(), sce_forge_runtime::codec::CodecError>;
    #[cfg(feature = "transport-shm")]
    fn publish_shm_with(
        &self,
        keyexpr: &str,
        payload: wz_session_core::extshm::ShmSendHandle,
        options: &PublishOptions<'_>,
    ) -> Result<(), sce_forge_runtime::codec::CodecError>;
    #[cfg(feature = "transport-shm")]
    fn has_shm_peer(&self) -> bool;
    #[cfg(feature = "transport-shm")]
    fn set_host_shm_resolver(
        &self,
        resolver: Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync>,
    );
    #[cfg(feature = "session-extauth")]
    fn set_session_auth(&self, auth: crate::accept_loop::SessionAuth);
    #[cfg(feature = "router-multicast-faces")]
    fn attach_mcast_group(&self, tx: crate::multicast_pipeline::MulticastTxProducer, reads_shm: bool);
    #[cfg(all(feature = "router-multicast-faces", feature = "access-acl-multicast"))]
    fn set_mcast_group_link(&self, subject: wz_session_core::link::LinkSubject);
    #[cfg(feature = "pubsub-ts-stack")]
    fn set_interception_source(&self, source: super::InterceptionSource) -> bool;
    #[cfg(feature = "transport-fragmentation")]
    fn set_max_reassembly_bytes(&self, bytes: usize);
    #[cfg(feature = "adminspace-router-linkstate")]
    fn linkstate_regions_text(&self) -> Vec<(String, String)>;
    #[cfg(feature = "adminspace-router-linkstate")]
    fn routers_net_view(&self) -> super::LinkstateNetView;
}

impl Clone for RouterForwarder {
    fn clone(&self) -> Self {
        Self {
            router: ManuallyDrop::new(Arc::clone(&*self.router)),
        }
    }
}

impl Drop for RouterForwarder {
    fn drop(&mut self) {
        // SAFETY: this is the value's drop, and the field is not used after it.
        unsafe { ManuallyDrop::drop(&mut self.router) }
    }
}

/// The traffic policy of a configuration, installed on the router.
impl InterceptorSink for RouterForwarder {
    fn set_interceptors(&self, config: InterceptorConfig) {
        InterceptorSink::set_interceptors(&**self.router, config);
    }
}

/// A hold of the router that does not keep it; none at all when made by `default`.
#[derive(Clone, Default)]
pub struct WeakRouterForwarder {
    router: Weak<TokioRouter>,
}

impl WeakRouterForwarder {
    /// The router, while anything keeps it.
    pub fn upgrade(&self) -> Option<RouterForwarder> {
        self.router.upgrade().map(|router| RouterForwarder {
            router: ManuallyDrop::new(router),
        })
    }
}

/// A query a hosted queryable kept past its handler, answered by [`HeldQuery::reply`] and let go
/// when it is dropped.
pub struct HeldQuery {
    held: ManuallyDrop<HeldRouterQuery<TokioFace, PlainLocks>>,
}

impl HeldQuery {
    /// The held query's `reply`.
    pub fn reply(&self, answer: &mut dyn FnMut(&mut dyn ReplyOut)) {
        self.held.reply(answer);
    }
}

impl Drop for HeldQuery {
    fn drop(&mut self) {
        // SAFETY: this is the value's drop, and the field is not used after it.
        unsafe { ManuallyDrop::drop(&mut self.held) }
    }
}

/// What a node's admin space answers from the router's tables, read when asked.
#[cfg(all(
    feature = "adminspace-introspection-handlers",
    feature = "adminspace-router-linkstate"
))]
pub struct RouterAdmin {
    views: ManuallyDrop<super::RouterAdminViews<TokioFace, PlainLocks>>,
}

#[cfg(all(
    feature = "adminspace-introspection-handlers",
    feature = "adminspace-router-linkstate"
))]
impl RouterAdmin {
    /// The views' `facts`.
    pub fn facts(&self, is_router: bool) -> super::RouterAdminFacts {
        self.views.facts(is_router)
    }
}

#[cfg(all(
    feature = "adminspace-introspection-handlers",
    feature = "adminspace-router-linkstate"
))]
impl Drop for RouterAdmin {
    fn drop(&mut self) {
        // SAFETY: this is the value's drop, and the field is not used after it.
        unsafe { ManuallyDrop::drop(&mut self.views) }
    }
}

/// Each plane of the router's tables, its limit, its rows and its refusals, read when asked.
#[cfg(feature = "adminspace-router-linkstate")]
pub struct RouterTableLimits {
    view: ManuallyDrop<super::RouterTableLimitsView<TokioFace, PlainLocks>>,
}

#[cfg(feature = "adminspace-router-linkstate")]
impl RouterTableLimits {
    /// The view's `planes`.
    pub fn planes(&self) -> Vec<wz_admin::adminspace::AdminTableLimit> {
        self.view.planes()
    }
}

#[cfg(feature = "adminspace-router-linkstate")]
impl Drop for RouterTableLimits {
    fn drop(&mut self) {
        // SAFETY: this is the value's drop, and the field is not used after it.
        unsafe { ManuallyDrop::drop(&mut self.view) }
    }
}

/// The sessions the router holds, read when asked.
#[cfg(feature = "adminspace-core")]
pub struct RouterSessions {
    view: ManuallyDrop<super::RouterSessionsView<TokioFace, PlainLocks>>,
}

#[cfg(feature = "adminspace-core")]
impl RouterSessions {
    /// The view's `admin_sessions`.
    pub fn admin_sessions(&self) -> Vec<wz_admin::adminspace::AdminSession> {
        self.view.admin_sessions()
    }
}

#[cfg(feature = "adminspace-core")]
impl Drop for RouterSessions {
    fn drop(&mut self) {
        // SAFETY: this is the value's drop, and the field is not used after it.
        unsafe { ManuallyDrop::drop(&mut self.view) }
    }
}

/// What the router's faces declared, by kind, read when asked.
#[cfg(feature = "adminspace-introspection-handlers")]
pub struct RouterDeclarations {
    view: ManuallyDrop<super::RouterDeclarationsView<TokioFace, PlainLocks>>,
}

/// The declarations of one kind: each key with the sources that declared it.
#[cfg(feature = "adminspace-introspection-handlers")]
type Declared = Vec<(String, wz_admin::adminspace::AdminSources)>;

#[cfg(feature = "adminspace-introspection-handlers")]
impl RouterDeclarations {
    /// The view's `subscribers`.
    pub fn subscribers(&self) -> Declared {
        self.view.subscribers()
    }

    /// The view's `publishers`.
    pub fn publishers(&self) -> Declared {
        self.view.publishers()
    }

    /// The view's `queryables`.
    pub fn queryables(&self) -> Declared {
        self.view.queryables()
    }

    /// The view's `queriers`.
    pub fn queriers(&self) -> Declared {
        self.view.queriers()
    }

    /// The view's `tokens`.
    #[cfg(feature = "routing-token-tables")]
    pub fn tokens(&self) -> Declared {
        self.view.tokens()
    }
}

#[cfg(feature = "adminspace-introspection-handlers")]
impl Drop for RouterDeclarations {
    fn drop(&mut self) {
        // SAFETY: this is the value's drop, and the field is not used after it.
        unsafe { ManuallyDrop::drop(&mut self.view) }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// What names the generic router or a type that holds it at this engine's face and locks.
    const GENERIC_NAMES: [&str; 6] = [
        "TokioRouter",
        "FaceRouter<",
        "HeldRouterQuery<",
        "RouterSessionsView<",
        "RouterDeclarationsView<",
        "RouterMessagesView<",
    ];

    /// Whether `line` names the generic router outside a comment.
    fn names_the_generic_router(line: &str) -> bool {
        !line.trim_start().starts_with("//") && GENERIC_NAMES.iter().any(|name| line.contains(name))
    }

    fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("a source directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                sources(&path, into);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                into.push(path);
            }
        }
    }

    /// An image crate that named the generic router would compile it again into itself, which is
    /// what [`super::RouterForwarder`] exists to keep out of it. A comment may name it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the workspace's source files, which the interpreter keeps \
                  from its run"
    )]
    fn image_crates_name_no_generic_router() {
        // The image crates this engine's router is linked into, which must reach it through
        // `RouterForwarder` alone.
        let image_sources = [
            wz_codegen_build::data_dir("crates/wz-capi-core/src"),
            wz_codegen_build::data_dir("crates/wz-capi-c/src"),
            wz_codegen_build::data_dir("crates/wz-zenoh/src"),
        ];
        let mut files = Vec::new();
        for dir in &image_sources {
            sources(dir, &mut files);
        }
        let mut named = Vec::new();
        for path in &files {
            let text = std::fs::read_to_string(path).expect("a readable source");
            for (at, line) in text.lines().enumerate() {
                if names_the_generic_router(line) {
                    named.push(format!("{}:{}: {}", path.display(), at + 1, line.trim()));
                }
            }
        }
        assert!(
            files.len() > image_sources.len(),
            "the image crates' sources were read"
        );
        assert!(named.is_empty(), "the generic router is named: {named:#?}");
    }

    /// The scan finds a name where a line holds one and passes over a comment.
    #[test]
    fn a_line_naming_the_generic_router_is_found() {
        assert!(names_the_generic_router(
            "    held: HeldRouterQuery<TokioFace, PlainLocks>,"
        ));
        assert!(names_the_generic_router("let r = TokioRouter::new(zid);"));
        assert!(!names_the_generic_router(
            "    // a TokioRouter is the whole router"
        ));
        assert!(!names_the_generic_router(
            "let r = RouterForwarder::for_node(role, zid, ts, &p, &l);"
        ));
    }
}
