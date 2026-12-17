// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A router node: a node that listens, accepts the sessions of others and forwards between them
//! on the router data plane, as a session a program holds.
//!
//! The other roles of this crate are one session with N peers and no forwarding between them
//! ([`SharedSession`]); a router is the forwarder of the runtime
//! ([`RouterForwarder`]) run by its face loop ([`peer_loop_shared`]), which is what the demo's
//! `--router-hat` runs. This module is that composition without the demo's operator surface, and
//! it is a child of the drive module for the parts it shares with it (the bind of the listeners,
//! the scouting responder, the parameters of the handshake), which are private there.
//!
//! What it carries is the node itself: it binds, answers scouts, accepts and forwards. What a
//! program does *through* it (declaring, publishing, asking) is not here yet, and the shell that
//! holds a [`RouterState`] answers each of those by name (see `docs/zenoh-api-on-the-engine.md`,
//! the router session). A configuration that asks for what this node does not carry is refused
//! at the open, by what it asked for, and not opened as a node without it.

use wz_runtime_tokio::accept_loop::{peer_loop_shared, FaceSources, RoutingFaceDrive};
use wz_runtime_tokio::router_forward::{HeldQuery, RouterForwarder, WeakRouterForwarder};
use wz_runtime_tokio::routing_policy::Zid;
use wz_runtime_tokio::session::QueryOptions;
use wz_runtime_tokio::session_open::DialConfig;

use super::*;

mod engine;
mod local_face;
pub use engine::PeriodicJob;
use local_face::QueryHold;
pub use local_face::{
    FinalHandler, KeyHandler, LivelinessHandler, LocalLiveliness, MatchHandler, ReplyHandler,
    ReplyIngress,
};
use wz_runtime_tokio::router_forward::MatchPlane;
use wz_session_core::locality::Locality;
use wz_session_core::wire_id::EntityId;

/// What a forwarding node announces itself as, which the open plan chooses for every engine that
/// runs one.
pub use wz_open_plan::node_role::NodeRole;

/// A running router node. Dropping it does not stop it; [`RouterState::close`] does, and joins the
/// thread the node runs on.
pub struct RouterState {
    zid: SessionZid,
    forwarder: RouterForwarder,
    listen_locators: Vec<String>,
    /// The node's own face, for liveliness: what the program is told of the tokens of the other
    /// faces, and where its own tokens are counted.
    ///
    /// Counted, so that what ends a query of the node (the cancellation the port's `get`
    /// records) can hold the face on its own.
    liveliness: Arc<LocalLiveliness>,
    /// What the node keeps to be the port's engine (`SessionApi`): its clock, its ids, the
    /// subscriptions and the periodic jobs it holds for the program.
    engine: engine::EngineState,
    /// The request ids the node's own face gives its queries, so that the replies the router
    /// tells the face find the query they answer.
    next_request: std::sync::atomic::AtomicU32,
    shutdown: Arc<Notify>,
    stop: Arc<AtomicBool>,
    driver: StdMutex<Option<JoinHandle<()>>>,
    /// State of the ABI that holds the node, which the core cannot name (zenoh-c's shared-memory
    /// provider is one): the one place the shim attaches it, as it does on a
    /// [`SessionState`](super::SessionState). Set once, right after the open.
    abi_extension: wz_platform::os::OnceLock<Box<dyn std::any::Any + Send + Sync>>,
    /// What the node's own session applies itself above its faces, as the open was told
    /// ([`OpenStance::session_defaults`]).
    session_defaults: crate::session_defaults::SessionDefaults,
    /// The policies the node runs under, as the open resolved them
    /// ([`OpenStance::session_policy`]).
    session_policy: SessionPolicy,
    /// The limits the node's own session runs under, as the open resolved them
    /// ([`OpenStance::session_limits`]).
    session_limits: wz_session_core::limits::SessionLimits,
}

impl RouterState {
    /// What the node's own session applies itself above its faces, which every ABI that
    /// publishes through the node reads here, as it does on a [`SessionState`](super::SessionState).
    pub fn session_defaults(&self) -> &crate::session_defaults::SessionDefaults {
        &self.session_defaults
    }

    /// The policies the node runs under, which an ABI admits what a program states on the node
    /// by, as it does on a registry by
    /// [`SharedSession::session_policy`](crate::faces::SharedSession::session_policy).
    pub fn session_policy(&self) -> &SessionPolicy {
        &self.session_policy
    }

    /// The limits the node's own session runs under, which an entity the program declares on the
    /// node takes its own limits from, as it does on a registry by
    /// [`SharedSession::session_limits`](crate::faces::SharedSession::session_limits).
    pub fn session_limits(&self) -> &wz_session_core::limits::SessionLimits {
        &self.session_limits
    }

    /// Attach this ABI's per-node state. Once: a second call is refused and returns the value it
    /// was handed, so a shim cannot silently replace state a live handle already reads.
    pub fn set_abi_extension<E: std::any::Any + Send + Sync>(&self, ext: E) -> Result<(), E> {
        self.abi_extension.set_with(ext, |ext| Box::new(ext))
    }

    /// This ABI's per-node state, if the shim attached one of type `E`.
    pub fn abi_extension<E: std::any::Any>(&self) -> Option<&E> {
        self.abi_extension.get()?.downcast_ref::<E>()
    }

    /// The identity the node announces, as its wire form.
    pub fn zid(&self) -> &SessionZid {
        &self.zid
    }

    /// The router data plane the node runs: its entry points take `&self`, so the program that
    /// holds the node declares and publishes through it while the node's thread serves the faces.
    pub fn forwarder(&self) -> &RouterForwarder {
        &self.forwarder
    }

    /// This node's clock itself, as [`SharedSession::node_hlc`](crate::faces::SharedSession::node_hlc)
    /// is a session's: the one the router stamps with, by the role and the timestamping the
    /// configuration states, shared and never copied.
    pub fn node_hlc(&self) -> wz_runtime_tokio::node_clock::NodeHlc {
        self.forwarder.node_hlc()
    }

    /// The data plane [`Self::forwarder`] is, counted: what a declaration made on the node holds
    /// so that it can be withdrawn after the session that made it has been let go of.
    pub fn shared_forwarder(&self) -> RouterForwarder {
        self.forwarder.clone()
    }

    /// Declare a liveliness token of the node on `keyexpr` under `id`, the entity id its declarer
    /// took: the nodes that asked are told, and so are the subscribers of the node itself. The same
    /// id retracts it ([`undeclare_token`](Self::undeclare_token)).
    pub fn declare_token(&self, id: EntityId, keyexpr: &str) {
        self.forwarder.host_token(id, keyexpr);
        self.liveliness.own_up(u64::from(id), keyexpr);
    }

    /// Retract the token `id` the node declared. Retracting one that is gone does nothing.
    pub fn undeclare_token(&self, id: EntityId) {
        if self.forwarder.unhost_token(id) {
            self.liveliness.own_down(u64::from(id));
        }
    }

    /// Whether anything of `plane` matches `key` among the declarations `origin` admits: the
    /// session's own (the hosted ones) and the remote ones (every other face's).
    pub fn matching_status(&self, plane: MatchPlane, key: &str, origin: Locality) -> bool {
        self.forwarder.matching(plane, key, origin)
    }

    /// Be told whether anything of `plane` matches `key` among the declarations `origin` admits:
    /// `handler` is called with `true` at once if it does, and with the verdict each time it
    /// moves, on the face's thread and outside every lock. The id answered ends the watch
    /// ([`Self::unwatch_matching`]).
    pub fn watch_matching(
        &self,
        plane: MatchPlane,
        key: &str,
        origin: Locality,
        handler: MatchHandler,
    ) -> u64 {
        // Counted before the face first looks, so that no write is missed between its look and
        // the first one it is told of.
        self.forwarder.watch_matching();
        self.liveliness.watch(plane, key, origin, handler)
    }

    /// End the watch `id`, its handler let go of by the face's thread in its turn.
    pub fn unwatch_matching(&self, id: u64) {
        self.unwatch_matching_then(id, false);
    }

    /// End the watch `id`; with `wait`, return once its handler is let go of, which the face's
    /// thread does after any call of it running there has returned.
    pub(crate) fn unwatch_matching_then(&self, id: u64, wait: bool) {
        self.liveliness.unwatch(id, wait);
        self.forwarder.unwatch_matching();
    }

    /// What the queries of a queryable the node hosts are kept through: a handler asks it to keep
    /// the query it is handed and answers it after it has returned. It holds the node weakly, as
    /// the node holds the handler.
    pub fn node_query_holder(&self) -> RouterQueryHolder {
        RouterQueryHolder {
            forwarder: self.forwarder.downgrade(),
            closed: self.stop.clone(),
            kept: self.engine.kept_queries(),
        }
    }

    /// The node's own face, for liveliness: subscribers, and the keys alive.
    pub fn liveliness(&self) -> &LocalLiveliness {
        &self.liveliness
    }

    /// Ask a query as the node's own face. The router routes it to the queryables of every face
    /// that holds one on `keyexpr`, and each reply is handed to `on_reply` on the face's thread,
    /// then `on_final` is called once, whether the queryables ended, the query timed out or none
    /// was asked. `options` carry what the query asks (its parameters, target, timeout, value and
    /// attachment), as for a get over a link. `ingress`, when given, is run on each reply as the
    /// router hands it to the face, before the face's thread reads it.
    pub fn get(
        &self,
        keyexpr: &str,
        options: &QueryOptions,
        ingress: Option<ReplyIngress>,
        on_reply: ReplyHandler,
        on_final: FinalHandler,
    ) -> Result<(), String> {
        self.get_numbered(keyexpr, options, ingress, on_reply, on_final)
            .map(|_| ())
    }

    /// End the query [`Self::get_numbered`] answered `id` for, now: its handlers are let go and
    /// it is told its end, without the replies that have not come. A query that has already
    /// ended is not found, and nothing happens.
    pub fn cancel_get(&self, id: wz_session_core::wire_id::RequestId) {
        self.liveliness.cancel_query(id);
    }

    /// [`Self::get`], answering the id the query was asked under, which [`Self::cancel_get`]
    /// names it by.
    pub fn get_numbered(
        &self,
        keyexpr: &str,
        options: &QueryOptions,
        ingress: Option<ReplyIngress>,
        on_reply: ReplyHandler,
        on_final: FinalHandler,
    ) -> Result<wz_session_core::wire_id::RequestId, String> {
        let (rid, request) = self.hold_query(keyexpr, options, ingress, on_reply, on_final)?;
        self.forwarder.local_get(&request);
        Ok(rid)
    }

    /// [`Self::get_numbered`] for a query whose value is a chunk of shared memory its owner holds:
    /// a face that negotiated shared memory is sent the chunk's descriptor, any other face its
    /// bytes, and a queryable of the node's own session the chunk as the node's reader reads it.
    /// The value is `value` under the encoding `options` name, and not `options`' payload, which
    /// is not sent.
    #[cfg(feature = "transport-shm")]
    pub fn get_numbered_shm(
        &self,
        keyexpr: &str,
        options: &QueryOptions,
        value: wz_session_core::extshm::ShmSendHandle,
        ingress: Option<ReplyIngress>,
        on_reply: ReplyHandler,
        on_final: FinalHandler,
    ) -> Result<wz_session_core::wire_id::RequestId, String> {
        // The value rides beside the query: a query built with a value of its own would carry
        // two, which the chain refuses.
        let mut options = options.clone();
        options.payload = None;
        let encoding = options
            .encoding
            .take()
            .map(wz_session_core::sample::CarriedEncoding::into_hint)
            .unwrap_or_default();
        let (rid, request) = self.hold_query(keyexpr, &options, ingress, on_reply, on_final)?;
        if let Err(error) = self.forwarder.local_get_shm(&request, value, &encoding) {
            // Nothing was asked, so nothing will end the query held for it.
            self.cancel_get(rid);
            return Err(format!("the query could not be built: {error:?}"));
        }
        Ok(rid)
    }

    /// Build the query `options` describe on `keyexpr` and hold it on the node's own face, which
    /// is told its replies and its end: the id it was held under and the Request to route.
    fn hold_query(
        &self,
        keyexpr: &str,
        options: &QueryOptions,
        ingress: Option<ReplyIngress>,
        on_reply: ReplyHandler,
        on_final: FinalHandler,
    ) -> Result<
        (
            wz_session_core::wire_id::RequestId,
            wz_session_core::wire::RequestOwned,
        ),
        String,
    > {
        use wz_session_core::request_build::{build_request_query, build_request_query_with_meta};

        let rid = self.next_request.fetch_add(1, Ordering::Relaxed);
        let meta = options.query_metadata();
        let key = wz_session_core::wire_key::WireKey::literal(keyexpr)
            .ok_or_else(|| String::from("the query names no key"))?;
        let request = if meta.is_empty() {
            build_request_query(rid, key)
        } else {
            build_request_query_with_meta(
                rid,
                key,
                &meta,
                wz_session_core::policy::QueryForm::of(&self.session_policy),
            )
        }
        .map_err(|error| format!("the query could not be built: {error:?}"))?;
        // Held before the router is asked: the face's thread reads its commands in the order they
        // were sent, and the router tells the face its replies through the same queue.
        self.liveliness.hold_query(QueryHold {
            rid,
            keyexpr: keyexpr.to_owned(),
            accept: options.effective_accept_replies(),
            timeout_ms: options.effective_timeout_ms(),
            consolidation: options.resolved_consolidation(),
            told: options.deadline_told(),
            ingress,
            on_reply,
            on_final,
        });
        Ok((rid, request))
    }

    /// Publish a chunk of shared memory as the node's own session: see
    /// [`RouterForwarder::publish_shm_with`].
    #[cfg(feature = "transport-shm")]
    pub fn publish_shm(
        &self,
        keyexpr: &str,
        payload: wz_session_core::extshm::ShmSendHandle,
        options: &wz_session_core::publish_options::PublishOptions,
    ) -> Result<(), String> {
        self.forwarder
            .publish_shm_with(keyexpr, payload, options)
            .map_err(|error| format!("{error:?}"))
    }

    /// Whether some face of the node negotiated shared memory: see
    /// [`RouterForwarder::has_shm_peer`].
    #[cfg(feature = "transport-shm")]
    pub fn has_shm_peer(&self) -> bool {
        self.forwarder.has_shm_peer()
    }

    /// Where the node listens, as the listeners got their addresses.
    pub fn listen_locators(&self) -> &[String] {
        &self.listen_locators
    }

    /// Whether [`RouterState::close`] has run.
    pub fn is_closed(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Stop the node and wait for its thread. Closing a closed node is no error.
    pub fn close(&self) {
        self.stop.store(true, Ordering::Release);
        self.shutdown.notify_one();
        self.liveliness.stop();
        let handle = self
            .driver
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            // Joined with no limit, as before; but a node thread that has not ended after 5 s
            // is named every 5 s, since a close that waits for ever is otherwise silent.
            let asked = std::time::Instant::now();
            let mut next_note = std::time::Duration::from_secs(5);
            while !handle.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                if asked.elapsed() >= next_note {
                    self.forwarder.note_stop_pending(asked.elapsed());
                    next_note += std::time::Duration::from_secs(5);
                }
            }
            let _ = handle.join();
        }
    }
}

/// The queries of the queryables a router node hosts, kept through the node's forwarder. A query
/// kept by its id is kept in the node's slab, held weakly: the slab is the node's engine's.
#[derive(Clone)]
pub struct RouterQueryHolder {
    forwarder: WeakRouterForwarder,
    closed: Arc<AtomicBool>,
    kept: std::sync::Weak<wz_session_core::held_slab::HeldSlab<RouterKept>>,
}

/// What a node keeps of a query a program keeps past its handler by id: the forwarder's hold of
/// it, which answers on the query's own route and owes its final until dropped. The program's copy
/// keeps the query's key and parameters itself.
pub(crate) struct RouterKept {
    held: HeldQuery,
}

impl RouterQueryHolder {
    /// Keep the query the handler this thread is inside of was handed. Outside a handler, or for
    /// a node that has gone, there is nothing to keep and the query is answered with nothing.
    pub fn hold_current(&self) -> RouterHeld {
        RouterHeld {
            held: self
                .forwarder
                .upgrade()
                .and_then(|forwarder| forwarder.hold_current_query()),
        }
    }

    /// Whether the node has been closed.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Keep the query `view` describes, which the handler this thread is inside of was handed,
    /// in the node's slab: the row the keep answers. `Ok(None)` outside a handler, where there is
    /// no query to keep; refused with [`wz_capi_port::Refusal::Closed`] once the node is closed
    /// or gone.
    pub fn keep_query(
        &self,
        view: &wz_session_core::query_sink::QueryRef<'_>,
    ) -> Result<Option<wz_capi_port::QueryRow>, wz_capi_port::Refusal> {
        if self.is_closed() {
            return Err(wz_capi_port::Refusal::Closed);
        }
        let (Some(kept), Some(forwarder)) = (self.kept.upgrade(), self.forwarder.upgrade()) else {
            return Err(wz_capi_port::Refusal::Closed);
        };
        // Only the query of the handler this thread is inside of can be kept.
        let Some(held) = forwarder.hold_current_query() else {
            return Ok(None);
        };
        kept.keep(view.rid, RouterKept { held })
            .map(Some)
            .map_err(|_full| wz_capi_port::Refusal::TableFull)
    }
}

/// A query kept through the forwarder of a router node.
pub struct RouterHeld {
    held: Option<HeldQuery>,
}

impl RouterHeld {
    /// Answer the query now with what `answer` writes into a responder built as the handler's
    /// was. A query of a node that has gone is answered with nothing.
    pub fn reply(&self, answer: &mut dyn FnMut(&mut dyn wz_session_core::query_sink::ReplyOut)) {
        if let Some(held) = &self.held {
            held.reply(answer);
        }
    }
}

/// What a router node is not opened with, by what the configuration asked for: each is a
/// capability the node does not carry yet, and a node opened without it would be the silent
/// fallback the refusals of the open exist against.
pub(crate) fn refused_ask(stance: &OpenStance) -> Option<&'static str> {
    // A namespace is the node's own session's: its face carries it (see
    // `RouterBuild::with_local_namespace`). A build without the decorator never gets one: the
    // plan refuses the document that states it.
    // The node joins one group: its forwarder holds one multicast face to forward into, as the
    // router host of the demo does.
    if stance.groups.len() > 1 {
        return Some("more than one multicast group");
    }
    // The node's own subscribers and publishers are entries of its tables, each under its own
    // key, and not declarations of a session that `aggregation/*` could name an aggregate for.
    if !stance.session_defaults.aggregation.is_empty() {
        return Some("`aggregation/subscribers` or `aggregation/publishers`");
    }
    // The node binds and dials on the system's sockets; the program's transport is a session's.
    #[cfg(feature = "app-transport")]
    if stance.app_transport.is_some() {
        return Some("a transport the program supplies");
    }
    // The node's faces name keys as upstream's do and read no id of a dictionary: the key ids
    // every node shares are the registry of faces' (`faces::KeyIdPlan`).
    if stance.session_policy.key_wire_form() != wz_session_core::policy::KeyWireForm::Declared {
        return Some("a `key-wire-form` other than `declared`");
    }
    // Its faces' interests ask for key expressions: `omit` needs a dictionary they do not read.
    if !stance
        .session_policy
        .liveliness_interest_keyexprs()
        .admitted(false)
    {
        return Some("`liveliness-interest-keyexprs` = `omit`");
    }
    #[cfg(feature = "shared-key-ids")]
    if stance.session_defaults.key_ids != wz_session_core::shared_key_ids::KeyIdsAtOpen::default() {
        return Some(concat!(
            "the key ids every node shares (`",
            wz_session_core::ext_member!("key-ids"),
            "`)"
        ));
    }
    // The node's timers run on the system's clock: a time base the program supplies is a
    // session's, and a node opened on it would keep the wall clock's time unasked.
    #[cfg(feature = "time-base")]
    if stance.time_base.is_some() {
        return Some("a time base the program supplies");
    }
    None
}

/// The group a router node joined: the locator it reports for it and the face that serves it.
struct JoinedGroup {
    /// `udp/<group>:<port>` with the socket keys of the endpoint, the port being the one the
    /// group is on, which an endpoint that named port 0 did not state.
    locator: String,
    face: wz_runtime_tokio::multicast_glue::RouterMcastGroup,
    /// Whether the group is a shared-memory one for the node (`GroupJoin::is_shm`): the node
    /// sends a buffer to it as a descriptor and maps the descriptors its members send.
    reads_shm: bool,
    /// The link the group runs over, which the node's rules judge a governed group by.
    #[cfg(feature = "access-acl-multicast")]
    link: wz_session_core::link::LinkSubject,
}

/// The link of a group joined with `opts`, as the rules read it: the NIC its `#iface=` names,
/// the one its socket is bound with.
#[cfg(feature = "access-acl-multicast")]
fn joined_group_link(
    opts: &wz_runtime_tokio::McastGroupOptions,
) -> wz_session_core::link::LinkSubject {
    wz_runtime_tokio::link_interfaces::multicast_link_subject(opts.as_socket_config().iface)
}

/// Hand `forwarder` the group the node joined, a face it forwards into, and the link the group
/// runs over (`link`), which it judges a governed group by.
fn hand_group(
    forwarder: &RouterForwarder,
    outbound: wz_runtime_tokio::multicast_glue::MulticastTxProducer,
    reads_shm: bool,
    #[cfg(feature = "access-acl-multicast")] link: wz_session_core::link::LinkSubject,
) {
    #[cfg(feature = "access-acl-multicast")]
    forwarder.set_mcast_group_link(link);
    forwarder.attach_mcast_group(outbound, reads_shm);
}

/// Join the group `join` names, as a router joins its group locator: either family, with the
/// socket keys of its metadata, on one socket the node's forwarder sends into and reads the
/// members from. The port is settled before the face binds (a group named with port 0 is given
/// one by the system), so that the locator the node reports is the group every join of the face
/// is on.
async fn join_group(
    join: &GroupJoin,
    zid: SessionZid,
    link_conf: LinkConf,
) -> Result<JoinedGroup, OpenError> {
    let Some(ResolvedGroup {
        link: GroupLinkSpec::Udp { group, port, opts },
        ..
    }) = ResolvedGroup::resolve(
        join,
        zid,
        WhatAmI::Router,
        link_conf.tx.queue,
        link_conf.rx,
        &link_conf.policy,
        &link_conf.limits,
    )
    else {
        log_open_failure(
            &format!("group {}", join.endpoint),
            &"a router node joins a udp multicast group",
        );
        return Err(OpenError::DriveFailed);
    };
    let port =
        wz_runtime_tokio::UdpDriver::multicast_link_port(group, port, opts.as_socket_config())
            .await
            .map_err(|error| {
                log_open_failure(&format!("group {}", join.endpoint), &error);
                OpenError::DriveFailed
            })?;
    let tail = join
        .endpoint
        .find('#')
        .map_or("", |at| &join.endpoint[at..]);
    let locator = format!("udp/{}{tail}", std::net::SocketAddr::new(group, port));
    #[cfg(feature = "access-acl-multicast")]
    let link = joined_group_link(&opts);
    let face = wz_runtime_tokio::multicast_glue::spawn_router_mcast_group(
        group,
        port,
        wz_runtime_tokio::multicast_glue::RouterGroupProfile {
            zid,
            qos: join.profile.is_qos,
            compression: join.profile.compression,
            tx_queue: link_conf.tx.queue,
            link_rx: link_conf.rx,
            // The beacon the configuration states, as a session that is not a node states it on
            // its group: a member ignores a beacon whose resolutions or batch size differ from
            // its own.
            beacon: wz_runtime_tokio::multicast_glue::GroupBeacon {
                lease_ms: join.profile.lease_ms,
                join_interval_ms: join.profile.join_interval_ms,
                seq_num_res: join.profile.seq_num_res.wire_code(),
                req_id_res: join.profile.req_id_res,
                batch_size: join.profile.batch_size,
            },
            // The rule of the preset that opened the node.
            join_rule: join.profile.join_rule,
            max_sessions: join.profile.max_sessions,
            policy: link_conf.policy,
            limits: link_conf.limits,
        },
        *opts,
        None,
    );
    Ok(JoinedGroup {
        locator,
        face,
        reads_shm: join.is_shm,
        #[cfg(feature = "access-acl-multicast")]
        link,
    })
}

/// Open a router node on `listen`: bind the endpoints, answer the scouts that name it and serve
/// the sessions that arrive, on a thread of its own, and return once the listeners are bound.
///
/// `stance` is the rest of the open, as [`open_blocking`] takes it. A node that is asked for what
/// it does not carry (see [`refused_ask`]) is not opened.
pub(crate) fn open_router_blocking(
    role: NodeRole,
    connect: Vec<String>,
    listen: Vec<String>,
    tls: CapiTlsConfig,
    dial: DialPhase,
    stance: OpenStance,
) -> Result<RouterState, OpenError> {
    if let Some(ask) = refused_ask(&stance) {
        log_open_failure(
            "router node",
            &format_args!("the node does not carry {ask} yet"),
        );
        return Err(OpenError::DriveFailed);
    }
    let OpenStance {
        tx_queue,
        batch_size,
        lease_ms,
        keep_alive,
        sn_resolution,
        link_rx,
        accept,
        offer,
        zid,
        timestamping,
        #[cfg(feature = "node-scouting")]
        scouting,
        listen_phase,
        policy,
        auth,
        gossip,
        #[cfg(feature = "transport-shm")]
        shm_clients,
        #[cfg(feature = "routing-namespace")]
        namespace,
        gateway_south,
        groups,
        session_defaults,
        session_policy,
        session_limits,
        runtime_limits,
        key_gate,
        link_defaults,
        ..
    } = stance;
    // The prefix as the forwarder takes it. The plan validated the text, so one that does not
    // convert came from a caller that built its stance by hand, and the open fails with it. Its
    // keys are drawn here, of the source the node's sessions draw of; a source that gives none
    // fails the open.
    #[cfg(feature = "routing-namespace")]
    let namespace = match namespace
        .as_deref()
        .map(wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr::new)
    {
        None => None,
        Some(Ok(prefix)) => match wz_session_core::namespace::Namespace::draw(
            prefix,
            &mut wz_runtime_tokio::session_glue::OsEntropy,
        ) {
            Ok(namespace) => Some(namespace),
            Err(error) => {
                log_open_failure("namespace", &error);
                return Err(OpenError::DriveFailed);
            }
        },
        Some(Err(error)) => {
            log_open_failure("namespace", &error);
            return Err(OpenError::DriveFailed);
        }
    };
    let link_conf = LinkConf {
        tx: LinkTx {
            queue: tx_queue,
            batch_size,
            lease_ms,
            keep_alive,
            sn_resolution,
        },
        rx: link_rx,
        accept,
        policy: session_policy,
        limits: session_limits,
        key_gate,
    };
    // The node's id is chosen as a session's is: stated, drawn, or derived under
    // `zid-derivation = address-ports` from its stated address and its listeners.
    let (_, wire_zid) = open_zids(
        zid,
        &session_policy,
        &listen,
        session_defaults.owned_address,
    )?;
    // Built here and shared, so that the program holding the node can reach the forwarder's
    // entry points (they take `&self`) while the node's thread runs the face loop over it.
    let own_zid = Zid::from_slice(&wire_zid);
    // The role picks the node's hats. A client node's north is the pin's client hat: its one face
    // is the router it dialled, which tells a client only what the client asked for, so the hat
    // sends that face every interest and every declaration of its south and every message whose
    // source is south (`zenoh/src/net/routing/hat/client/pubsub.rs` @ `fn compute_data_route`).
    // The node's machines read the snapshots the open resolved, as its links do: the clock the
    // forwarder builds is bound by the node's runtime limits.
    let forwarder = RouterForwarder::for_node(
        role.whatami(),
        own_zid,
        timestamping,
        &session_policy,
        &runtime_limits,
    )
    .with_limits(&session_limits);
    // The forwarder built the node's clock: a stated bound it refused fails the open here, before
    // any listener is bound, as the registry's open does.
    refuse_a_refused_clock(&forwarder.node_hlc())?;
    #[cfg(feature = "routing-namespace")]
    let forwarder = match namespace {
        Some(namespace) => forwarder.with_local_namespace(namespace),
        None => forwarder,
    };
    // How the node keeps its south apart: a remote is placed in the first subregion whose
    // filters match it (its role, its zid, its interfaces, the region name it announced), and a
    // remote in a subregion hears of its own region alone. Before any face registers.
    let forwarder = forwarder.with_south_partition(gateway_south).share();
    // Whether the graphs the router floods carry the nodes past the next hop
    // (`scouting/gossip/multihop`), so that a peer hears of the peers two links away.
    #[cfg(feature = "gossip")]
    if let Some(gossip) = gossip {
        forwarder.set_gossip_multihop(gossip.multihop);
    }
    // The traffic policy the config states, which a build without the interceptors never holds:
    // the plan refuses a document that states one there.
    #[cfg(feature = "interceptors")]
    policy.install_on(&forwarder);
    #[cfg(not(feature = "interceptors"))]
    let _ = policy;
    // How the node's own session reads a descriptor it is handed (a Put its subscribers are
    // told, the value of a Query its queryables are asked): the reader the program opened the
    // node over, read into the buffer the program works with, or the default POSIX reader. Until
    // a node took the default, one opened over a set of clients or over none, as the C ABI opens
    // it, told its own session nothing of a descriptor.
    #[cfg(feature = "transport-shm")]
    forwarder.set_host_shm_resolver(Arc::from(crate::faces::node_shm_resolver(&shm_clients)));
    // A peer dials the nodes its neighbours tell it of, as the policy of its gossip admits
    // (upstream's autoconnect): the forwarder emits an intent for each node it learns of from
    // the topology it is flooded, and the face loop dials it. Without it, a peer reaches only
    // the nodes it was told to connect to, and a node that is not directly linked to another
    // one reaches it only through the node between them.
    //
    // A node that also scouts dials what its scouts find the same way: the accept loop drains ONE
    // receiver, so the two producers share the ends of one channel.
    #[cfg(feature = "node-scouting")]
    let scouts = role == NodeRole::Peer && scouting.as_ref().is_some_and(|plan| plan.scouts());
    #[cfg(not(feature = "node-scouting"))]
    let scouts = false;
    let (dial_intents, scout_intents) = match (role, gossip) {
        (NodeRole::Peer, gossip) if gossip.is_some() || scouts => {
            let (intents_tx, intents_rx) = tokio::sync::mpsc::unbounded_channel();
            #[cfg(feature = "gossip")]
            if let Some(policy) = gossip {
                forwarder.enable_autoconnect_into(
                    wz_runtime_tokio::routing_policy::AutoConnect::with_strategies(
                        own_zid,
                        policy.autoconnect,
                        policy.strategies,
                    ),
                    intents_tx.clone(),
                );
            }
            (Some(intents_rx), scouts.then_some(intents_tx))
        }
        _ => (None, None),
    };
    // The authentication the config states, asked of the sessions the node accepts and offered to
    // the ones it dials, installed before the node is served (the accept loop reads it once).
    #[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
    if let Some(auth) = &auth {
        forwarder.set_session_auth(auth.session_auth());
    }
    #[cfg(not(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey")))]
    let _ = auth;
    // The node's own face, told of the tokens of the others its liveliness subscribers ask for:
    // each subscriber is an interest the router answers (`LocalLiveliness::subscribe`).
    let (liveliness, face_sink) = LocalLiveliness::start(
        forwarder.downgrade(),
        session_policy.held_replies_at_deadline(),
    )
    .map_err(|error| {
        log_open_failure("the face of the router node", &error);
        OpenError::DriveFailed
    })?;
    forwarder.attach_local_face(face_sink);
    let shutdown = Arc::new(Notify::new());
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = handoff::<Result<Vec<String>, OpenError>>();
    let node_zid = wire_zid;
    let node_forwarder = forwarder.clone();
    let node_shutdown = shutdown.clone();
    let node_stop = stop.clone();
    // How many nodes the open waits for: each endpoint it connects to is a node that must have
    // connected and told it what it holds (upstream's `start_conditions` counts one connector
    // for each).
    let dials = connect.len();
    let face_drive = session_policy.routing_face_drive();
    // Taken on the opener's thread: the node's thread runs the whole node inside it.
    let opener = CallerSpan::current();
    static ROUTER: ThreadRole = ThreadRole::new("zext-router");
    static WORKERS: ThreadRole = ThreadRole::new("zext-faces");
    let handle = ROUTER
        .builder()
        .stack_size(DRIVE_THREAD_STACK_BYTES)
        .spawn(move || {
            // Under the `routing-face-drive` policy's upstream value each face is a task of its
            // own on this runtime's workers, so the node routes on as many threads as it has:
            // two unless `WZ_CAPI_WORKER_THREADS` says otherwise, as upstream's receive runtime
            // has (`commons/zenoh-runtime/src/lib.rs` @
            // `/// Renamed to rx. Default param: worker_threads = 2.`). The workers carry the
            // drive thread's stack, because they poll the same futures. Under `one-task` every
            // face is driven on this thread, and a runtime of this thread alone is all it needs.
            let built = match face_drive {
                RoutingFaceDrive::TaskPerFace => tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(drive_workers())
                    .thread_stack_size(DRIVE_THREAD_STACK_BYTES)
                    .enable_all()
                    .thread_name_fn(|| WORKERS.next_name())
                    .build(),
                RoutingFaceDrive::OneTask => tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build(),
            };
            let rt = match built {
                Ok(rt) => rt,
                Err(_) => {
                    let _ = tx.send(Err(OpenError::DriveFailed));
                    return;
                }
            };
            rt.block_on(opener.carry(run_router(
                role,
                node_zid,
                connect,
                dial,
                listen,
                listen_phase,
                SessionLinks {
                    tls: SessionTls::from(tls),
                    layer: link_defaults,
                    keepalive: link_conf.policy.tcp_keepalive(),
                },
                link_conf,
                offer,
                node_forwarder,
                face_drive,
                groups,
                dial_intents,
                scout_intents,
                #[cfg(feature = "node-scouting")]
                scouting,
                runtime_limits,
                node_shutdown,
                node_stop,
                tx,
            )));
        })
        .map_err(|_| OpenError::DriveFailed)?;
    // A router's open is held for `scouting/delay` in full, as the other roles' is (R3125): the
    // nodes it dials have told it what they hold by the time the program can declare anything,
    // so that a subscriber declared right after the open is told of what comes alive after it
    // and not of what was already there.
    //
    // A peer's open is not held for the delay but for the endpoints it connects to, up to the
    // window the configuration gives it: it returns once one is connected (upstream's start
    // conditions), and at once when it connects to none.
    let hold = dial.router_hold;
    let window = dial.start_window.unwrap_or_default();
    let declares = dial.wait_declares;
    match rx.recv() {
        Ok(Ok(listen_locators)) => {
            match role {
                NodeRole::Router => std::thread::sleep(hold),
                // The start condition of a peer is met when the node it dialled is connected and
                // has told it what it holds: upstream releases the open when the gossip of a
                // remote that is not a peer arrives, which a router sends after the declarations
                // it replays on the new link (`zenoh/src/net/protocol/gossip.rs` @
                // `terminate_peer_connector_zid(src)`). A subscriber declared right after the open
                // is then told of what comes alive after it and not of what was already there.
                //
                // Of a remote that is a peer upstream waits for more than that when
                // `open/return_conditions/declares` is set, which it is by default: the start
                // condition is met by the `DeclareFinal` that ends the remote's initial
                // declarations, which the remote sends after the ones it holds
                // (`zenoh/src/net/routing/hat/peer/interests.rs` @ `Terminating peer connector`),
                // and not by its gossip, which a peer sends before them. A subscriber declared
                // right after the open would otherwise be told of a token the remote held when the
                // link came up, which reaches it after the open has returned. The peers this
                // node's gossip made it dial are connectors of the open as well, and so are
                // waited for until their face is up and has ended its declarations.
                //
                // A client node is told no gossip by the router it dialled, which holds it for a
                // client, and no face of its client hat ends initial declarations, so its start
                // condition is the connection.
                NodeRole::Peer | NodeRole::Client if dials > 0 => {
                    let deadline = std::time::Instant::now() + window;
                    while (forwarder.face_snapshots().len() < dials
                        || (role == NodeRole::Peer && forwarder.ingested() < dials)
                        || (declares
                            && (forwarder.initial_declares_pending() > 0
                                || forwarder.autoconnects_pending() > 0)))
                        && std::time::Instant::now() < deadline
                    {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                NodeRole::Peer | NodeRole::Client => {}
            }
            // Upstream makes the subsystem at the end of an open that succeeded, whatever the
            // mode of the runtime.
            crate::session_defaults::init_shared_memory(session_defaults.shm_init);
            Ok(RouterState {
                zid: wire_zid,
                forwarder,
                listen_locators,
                liveliness: Arc::new(liveliness),
                engine: engine::EngineState::new(),
                next_request: std::sync::atomic::AtomicU32::new(1),
                shutdown,
                stop,
                driver: StdMutex::new(Some(handle)),
                abi_extension: wz_platform::os::OnceLock::new(),
                session_defaults,
                session_policy,
                session_limits,
            })
        }
        Ok(Err(cause)) => {
            let _ = handle.join();
            Err(cause)
        }
        Err(_) => {
            let _ = handle.join();
            Err(OpenError::DriveFailed)
        }
    }
}

/// The node's own task: bind, answer scouts, serve faces until told to stop.
#[allow(clippy::too_many_arguments)]
async fn run_router(
    role: NodeRole,
    zid: SessionZid,
    connect: Vec<String>,
    dial: DialPhase,
    listen: Vec<String>,
    listen_phase: ListenPhase,
    links: SessionLinks,
    link_conf: LinkConf,
    offer: SessionOffer,
    forwarder: RouterForwarder,
    face_drive: RoutingFaceDrive,
    groups: Vec<GroupJoin>,
    dial_intents: Option<wz_runtime_tokio::accept_loop::DialIntentReceiver>,
    scout_intents: Option<wz_runtime_tokio::accept_loop::DialIntentSender>,
    #[cfg(feature = "node-scouting")] scouting: Option<ScoutingPlan>,
    runtime_limits: wz_session_core::limits::RuntimeLimits,
    shutdown: Arc<Notify>,
    stop: Arc<AtomicBool>,
    tx: Reporter<Result<Vec<String>, OpenError>>,
) {
    let clock = TokioTime::new();
    let BoundListeners { legs, late } = match bind_listeners(
        &listen,
        listen_phase,
        &links,
        // `refused_ask` has refused a node asked to bind over the program's transport.
        &NO_APP,
        zid,
        link_conf,
        offer,
        clock,
        role.whatami(),
    )
    .await
    {
        Ok(bound) => bound,
        Err(cause) => {
            let _ = tx.send(Err(cause));
            return;
        }
    };
    // A listener that binds later (`listen/exit_on_failure` false) would be served by the other
    // roles from the moment it binds. This node serves the ones bound at the open, and a node
    // that was told to wait for another is not opened as one that does not.
    if !late.pending.is_empty() {
        log_open_failure(
            "router node",
            &"a listener that binds after the open is not carried yet",
        );
        let _ = tx.send(Err(OpenError::DriveFailed));
        return;
    }
    let listeners: Vec<&BoundListener> = legs.iter().map(|leg| &leg.listening.listener).collect();
    let advertised = Advertised::of_all(&listeners);
    let mut locators = advertised.remote.clone();
    // What a neighbour is told to dial this node by, in its link-state, before the first face
    // registers so that the first flood already carries it. The unicast locators only: a group
    // is not an address a neighbour dials.
    forwarder.set_self_locators(locators.clone());
    // The group the node joins, bound before the open answers, as a listener is: a group that
    // cannot be joined fails the open. Its locator is among the node's own, as the manager of
    // upstream lists its multicast listener beside the unicast ones.
    let group = match groups.first() {
        Some(join) => match join_group(join, zid, link_conf).await {
            Ok(group) => Some(group),
            Err(cause) => {
                let _ = tx.send(Err(cause));
                return;
            }
        },
        None => None,
    };
    if let Some(group) = &group {
        locators.push(group.locator.clone());
    }
    #[cfg(feature = "node-scouting")]
    let responder = match bound_responder(
        scouting.as_ref(),
        role.whatami(),
        &zid,
        &listeners,
        late.locators(),
        &link_conf.policy,
    )
    .await
    {
        Ok(responder) => responder,
        Err(()) => {
            let _ = tx.send(Err(OpenError::DriveFailed));
            return;
        }
    };
    // Findable from the moment the listeners are bound, as a router answers (upstream starts the
    // responder after its bind, before it connects to anything).
    #[cfg(feature = "node-scouting")]
    let _findable = responder.map(Responder::start);
    // A node that scouts joins the group before it serves, so that a group it cannot join fails
    // the open (upstream's `start_scout` binds with a `?`), and asks it for the nodes it should
    // dial once it serves.
    #[cfg(feature = "node-scouting")]
    let scout = match (
        scouting.as_ref().filter(|plan| plan.scouts()),
        scout_intents,
    ) {
        (Some(plan), Some(intents)) => match ScoutLink::bind(plan, &link_conf.policy).await {
            Ok(link) => Some((plan, link, intents)),
            Err(error) => {
                log_open_failure("the scouting of the node", &error);
                let _ = tx.send(Err(OpenError::DriveFailed));
                return;
            }
        },
        _ => None,
    };
    #[cfg(not(feature = "node-scouting"))]
    let _ = scout_intents;
    // The nodes this router dials (router to router federation), resolved here so the loop never
    // waits on a resolver. A target that is not an address of a node is a refusal of the open by
    // what it was, not a dial that is silently skipped.
    let mut dial_targets = Vec::with_capacity(connect.len());
    for endpoint in &connect {
        match wz_runtime_tokio::session_open::resolve_mesh_dial_target(endpoint).await {
            Ok(target) => dial_targets.push(target),
            Err(error) => {
                log_open_failure(&format!("connect endpoint {endpoint}"), &error);
                let _ = tx.send(Err(OpenError::of_endpoint(
                    endpoint,
                    &std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a dial target"),
                )));
                return;
            }
        }
    }
    let dial_config = match connect.first().map(|endpoint| links.dial_config(endpoint)) {
        // A locator the node learns is dialled with its stream sockets kept alive as a configured
        // one's are.
        None => DialConfig::default().with_tcp_keepalive(links.keepalive),
        Some(Ok(config)) => config,
        Some(Err(error)) => {
            log_open_failure("dial configuration of the router node", &error);
            let _ = tx.send(Err(OpenError::DriveFailed));
            return;
        }
    };
    // The node's runtime limits, which the face loop holds its directory of locators to.
    let dial_config = dial_config.with_runtime_limits(runtime_limits);
    let params = match init_params(role.whatami(), zid, link_conf) {
        Ok(params) => params,
        Err(error) => {
            log_open_failure("session parameters of the router node", &error);
            let _ = tx.send(Err(OpenError::DriveFailed));
            return;
        }
    };
    // What the group's members send the router rides the face loop; what the router forwards
    // into the group goes out through the forwarder, which holds the group's producer.
    let (mcast_ingress, mcast_members, mcast_group_subs, group_stop) = match group {
        Some(JoinedGroup {
            face,
            reads_shm,
            #[cfg(feature = "access-acl-multicast")]
            link,
            ..
        }) => {
            hand_group(
                &forwarder,
                face.outbound,
                reads_shm,
                #[cfg(feature = "access-acl-multicast")]
                link,
            );
            (
                Some(face.ingress),
                Some(face.members),
                Some(face.group_subs),
                Some(face.stop),
            )
        }
        None => (None, None, None, None),
    };
    let sources = FaceSources {
        listeners: legs.into_iter().map(|leg| leg.listening.listener).collect(),
        dial_targets,
        dial_config: Arc::new(dial_config),
        dial_intents,
        mcast_ingress,
        mcast_members,
        mcast_group_subs,
        reconcile: None,
        #[cfg(feature = "transport-multilink")]
        max_links: 1,
        max_sessions: wz_runtime_tokio::config::DEFAULT_MAX_SESSIONS,
        accept: link_conf.accept,
        ceiling: None,
        peer_board: None,
        offer,
        retry: dial.schedule,
        stats: None,
    };
    // The open is over once the node is ready to be dialled: the listeners are bound and
    // answering.
    let _ = tx.send(Ok(locators));
    let until_stopped = async move {
        if !stop.load(Ordering::Acquire) {
            shutdown.notified().await;
        }
    };
    let serve = peer_loop_shared(
        sources,
        params,
        clock,
        DEFAULT_OPEN_TICK_MS,
        until_stopped,
        |_event| {},
        forwarder.face_forwarder(),
        face_drive,
    );
    // The scouting has no end of its own: it runs beside the faces until they are served no more.
    #[cfg(feature = "node-scouting")]
    let _summary = match scout {
        Some((plan, link, intents)) => {
            tokio::pin!(serve);
            let scouting_on = async {
                link.autoconnect(plan, &zid, &intents).await;
                std::future::pending().await
            };
            tokio::select! {
                summary = &mut serve => summary,
                never = scouting_on => never,
            }
        }
        None => serve.await,
    };
    #[cfg(not(feature = "node-scouting"))]
    let _summary = serve.await;
    // The node leaves its group as it ends, which announces the departure to the members, where
    // a face dropped with the node would leave it silently and they would hold the router until
    // its lease ran out.
    if let Some(group_stop) = group_stop {
        let _ = group_stop.stop().await;
    }
}

#[cfg(all(test, feature = "access-acl-multicast"))]
mod tests {
    use super::*;
    use wz_runtime_tokio::interceptor::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig,
        InterceptorSink as _, Permission, SubjectSelector,
    };
    use wz_runtime_tokio::multicast_glue::MulticastTxTap;
    use wz_session_core::limits::SessionLimits;

    /// A group's parameters whose sends never wait long enough to fail a test.
    fn patient_group() -> wz_session_core::multicast_params::MulticastParams {
        use wz_session_core::session_init_params::TxQueueConf;
        const AN_HOUR_US: u64 = 3_600_000_000;
        let policy = SessionPolicy::defaults();
        wz_session_core::multicast_params::MulticastParams {
            whatami: WhatAmI::Router,
            zid: [0x21; 16].into(),
            lease_ms: 10_000,
            join_interval_ms: 100,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf {
                wait_before_drop_us: AN_HOUR_US,
                wait_before_close_us: AN_HOUR_US,
                ..TxQueueConf::of_snapshot(&policy, &SessionLimits::BUILD)
            },
            link_rx: Default::default(),
            join_rule: wz_session_core::multicast_params::GroupJoinRule::Zenoh,
            max_sessions: None,
            policy,
            limits: SessionLimits::BUILD,
        }
    }

    /// Whether a node that governs its group, joined on `lan7`, sends the group its own put on
    /// `demo/x` under a rule of the egress flow that denies `demo/**` on the NIC `iface` alone.
    fn sends_its_group_under_a_rule_on(iface: &str) -> bool {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
            .expect("a build carrying access-acl-multicast admits it on");
        let forwarder = RouterForwarder::for_node(
            WhatAmI::Router,
            Zid::from_slice(&[0x01; 16]),
            wz_runtime_tokio::node_clock::TimestampingEnabled::default(),
            &policy,
            &wz_session_core::limits::RuntimeLimits::BUILD,
        )
        .share();
        forwarder.set_interceptors(InterceptorConfig::default().with_acl(AclPolicy::new(
            AclConfig {
                default_permission: Permission::Allow,
                rules: vec![AclRule {
                    subject: SubjectSelector::Any,
                    key_exprs: vec!["demo/**".to_owned()],
                    messages: vec![AclMessage::Put],
                    flow: AclFlow::Egress,
                    permission: Permission::Deny,
                    link_protocols: Vec::new(),
                    interfaces: vec![iface.to_owned()],
                    usernames: Vec::new(),
                    cert_common_names: Vec::new(),
                }],
            },
        )));
        let Some(GroupLinkSpec::Udp { opts, .. }) =
            ResolvedGroup::link_of("udp/239.7.7.1:7451#iface=lan7", &policy)
        else {
            panic!("a udp multicast endpoint names a UDP group");
        };
        let (producer, mut tap) = MulticastTxTap::attach(&patient_group());
        hand_group(&forwarder, producer, false, joined_group_link(&opts));
        forwarder
            .publish_with(
                "demo/x",
                b"x",
                &wz_session_core::publish_options::PublishOptions::put(),
            )
            .expect("the node publishes");
        tap.try_next().is_some()
    }

    /// A node that governs its group judges what it sends the group by the NIC the group is joined
    /// on: a rule narrowed to that NIC denies, and one narrowed to another NIC leaves the group
    /// alone. Turned red by a node that hands its forwarder no link of its group (`hand_group`),
    /// which then holds every narrowed rule as one that may judge the group.
    #[test]
    fn a_node_judges_its_governed_group_by_the_nic_the_group_is_on() {
        assert!(
            sends_its_group_under_a_rule_on("eth9"),
            "a rule of another NIC leaves the group alone"
        );
        assert!(
            !sends_its_group_under_a_rule_on("lan7"),
            "a rule of the group's NIC denies"
        );
    }
}
